//! システム辞書の索引。読み、候補、言語モデルの単語 ID とコストをまとめて持つ。
//!
//! 変換では「読みから候補を引く」「候補ごとに `表記/読み` で unigram を引く」「読みの共通接頭辞を
//! 探す」という 3 種類の検索を行う。それぞれに別の trie を使うと、同じ読みと表記を 3 重に持つことに
//! なる。ここでは辞書と unigram を事前に突き合わせて、1 回の検索で済むようにする。
//!
//! 辞書ファイルと unigram モデルから手元で作るキャッシュで、配布はしない。
//!
//! # ファイルフォーマット
//!
//! 整数はすべてリトルエンディアン。各セクションは 8 バイト境界から始める。
//!
//! ```text
//! magic          [8]  "AKZLEXI\x02" (末尾の 1 バイトがバージョン)
//! num_rows       u32  読みの数
//! surface_bits   u8   表記 ID のビット幅
//! word_id_bits   u8   単語 ID のビット幅
//! cost_bits      u8   コスト番号のビット幅
//! reserved       u8
//! section_lens   u32 × 7  以下の各セクションのバイト数
//! source_key     作成元を表す文字列。現在の辞書や設定と一致しなければ作り直す
//! costs          f32 の並び。コスト番号 → コスト
//! row_offsets    u32 の並び。ROWS_PER_BLOCK 行ごとの、rows 内の位置 (ビット)
//! rows           読みの ID 順に、行を隙間なく並べたもの
//! yomi_trie      marisa-trie。キー ID が読みの ID になる
//! surface_trie   marisa-trie。キー ID が表記 ID になる
//! common_words   marisa-trie。変換のたびに引く、辞書の候補ではない語 ([`is_common_word`])。
//!                キーは `表記/読み`、0xff、コスト (f32)、単語 ID (u32) をつなげたもの
//! ```
//!
//! 行は、候補を辞書の順に並べたもの。候補は 1 件以上ある。
//!
//! ```text
//! is_last  1 bit   行の最後の候補か
//! kind     2 bit   0: 読みと同じ、1: 読みをカタカナにしたもの、2: 表記 ID で示す
//! known    1 bit   言語モデルにあるか
//! surface  surface_bits   kind が 2 のときだけ
//! word_id  word_id_bits   known のときだけ
//! cost     cost_bits      known のときだけ
//! ```

use std::cell::RefCell;
use std::fs::File;
use std::ops::Range;
use std::sync::Arc;
use std::thread;

use anyhow::{Context, Result, ensure};
use memmap2::Mmap;
use rsmarisa::grimoire::io::Writer;
use rsmarisa::{Agent, Keyset, Trie};
use rustc_hash::FxHashMap;

use crate::dict::candidates::Candidates;
use crate::graph::word_node::{BOS_TOKEN_KEY, EOS_TOKEN_KEY};
use crate::kana_kanji::base::{KanaKanjiDict, ScoredSurface};
use crate::kana_trie::base::KanaTrie;
use crate::katakana::{is_katakana_of, to_katakana};
use crate::lm::base::SystemUnigramLM;
use crate::lm::ngram_table::{BitWriter, Bytes, bit_width, read_bits};
use crate::lm::word_lookup::find_word;

const MAGIC: [u8; 8] = *b"AKZLEXI\x02";
const NUM_SECTIONS: usize = 7;
const HEADER_LEN: usize = 16 + 4 * NUM_SECTIONS;
/// 行の位置を記録する間隔。目的の行までは、直前に記録した位置から順に読み飛ばす。
const ROWS_PER_BLOCK: usize = 32;

const KIND_YOMI: u32 = 0;
const KIND_KATAKANA: u32 = 1;
const KIND_SURFACE: u32 = 2;

/// 変換のたびに引くので、索引にも入れておく語の始まり。文頭、文末、数字で始まる語 (助数詞の候補)、
/// かぎ括弧。
const COMMON_PREFIXES: [&str; 17] = [
    BOS_TOKEN_KEY,
    EOS_TOKEN_KEY,
    "<NUM>",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "「",
    "」",
    "『",
    "』",
];

/// `key` (`表記/読み`) が、索引に入れておく種類の語か。索引になければ、言語モデルにもない。
pub(crate) fn is_common_word(key: &str) -> bool {
    COMMON_PREFIXES.iter().any(|it| key.starts_with(it))
}

/// システム辞書の索引。複製しても中身は共有する。
pub struct Lexicon {
    data: Arc<Data>,
    /// 検索のたびに確保しないように使い回す
    agent: RefCell<Agent>,
}

struct Data {
    // trie は bytes の中を直接参照している。フィールドは宣言順に破棄されるので、bytes を最後に置く。
    yomi_trie: Trie,
    surface_trie: Trie,
    common_words: Trie,
    num_rows: usize,
    widths: Widths,
    source_key: Range<usize>,
    costs: Range<usize>,
    row_offsets: Range<usize>,
    rows: Range<usize>,
    bytes: Bytes,
}

#[derive(Clone, Copy)]
struct Widths {
    surface: usize,
    word_id: usize,
    cost: usize,
}

/// 行の中の候補 1 件
struct Entry {
    kind: u32,
    surface_id: u32,
    word: Option<(u32, u32)>,
}

impl Clone for Lexicon {
    fn clone(&self) -> Self {
        Self::new(self.data.clone())
    }
}

impl Lexicon {
    fn new(data: Arc<Data>) -> Self {
        Lexicon {
            data,
            agent: RefCell::new(Agent::new()),
        }
    }

    /// ファイルを mmap して開く。
    pub fn open(path: &str) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("Cannot open {path}"))?;
        // SAFETY: 読み取り専用で map する。キャッシュの更新は rename による差し替えで行うので、
        // 使用中のファイルが書き換わったり切り詰められたりすることはない。
        let mmap = unsafe { Mmap::map(&file) }.with_context(|| format!("Cannot mmap {path}"))?;
        Self::parse(Bytes::Mapped(mmap)).with_context(|| format!("Cannot load {path}"))
    }

    pub(crate) fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        Self::parse(Bytes::Owned(bytes))
    }

    /// 壊れていればエラーにする。検索は、ここで確かめたことを前提にする。
    fn parse(bytes: Bytes) -> Result<Self> {
        ensure!(bytes.len() >= HEADER_LEN, "file is too short");
        ensure!(bytes[..8] == MAGIC, "not a lexicon of this version");
        let mut sections: [Range<usize>; NUM_SECTIONS] = Default::default();
        let mut pos = HEADER_LEN;
        for (i, section) in sections.iter_mut().enumerate() {
            *section = pos..pos + u32_at(&bytes, 16 + 4 * i) as usize;
            pos = section.end.next_multiple_of(8);
        }
        ensure!(pos == bytes.len(), "file is truncated");
        let [
            source_key,
            costs,
            row_offsets,
            rows,
            yomi_trie,
            surface_trie,
            common_words,
        ] = sections;

        let load_trie = |range: Range<usize>| -> Result<Trie> {
            // SAFETY: bytes は Data の中で trie と一緒に保持し、trie より後に破棄する。中身は
            // ヒープか mmap の領域にあるので、bytes をムーブしてもアドレスは変わらない。
            let data: &'static [u8] =
                unsafe { std::slice::from_raw_parts(bytes[range.clone()].as_ptr(), range.len()) };
            let mut trie = Trie::new();
            trie.map(data)?;
            trie.validate()?;
            Ok(trie)
        };
        let yomi_trie = load_trie(yomi_trie)?;
        let surface_trie = load_trie(surface_trie)?;
        let common_words = load_trie(common_words)?;

        let num_rows = u32_at(&bytes, 8) as usize;
        ensure!(yomi_trie.num_keys() == num_rows, "broken yomi trie");
        ensure!(
            row_offsets.len() == 4 * num_rows.div_ceil(ROWS_PER_BLOCK),
            "broken row offsets"
        );
        let widths = Widths {
            surface: bytes[12] as usize,
            word_id: bytes[13] as usize,
            cost: bytes[14] as usize,
        };
        let data = Data {
            yomi_trie,
            surface_trie,
            common_words,
            num_rows,
            widths,
            source_key,
            costs,
            row_offsets,
            rows,
            bytes,
        };
        data.validate_rows()?;
        Ok(Self::new(Arc::new(data)))
    }

    pub(crate) fn source_key(&self) -> &[u8] {
        &self.data.bytes[self.data.source_key.clone()]
    }

    /// 読みに対応する行の位置 (rows 内のビット位置)
    fn find_row(&self, yomi: &str) -> Option<usize> {
        let mut agent = self.agent.borrow_mut();
        agent.set_query_str(yomi);
        if yomi.is_empty() || !self.data.yomi_trie.lookup(&mut agent) {
            return None;
        }
        let row = agent.key().id();
        let data = &self.data;
        let offsets = &data.bytes[data.row_offsets.clone()];
        let mut pos = u32_at(offsets, row / ROWS_PER_BLOCK * 4) as usize;
        for _ in 0..row % ROWS_PER_BLOCK {
            while !data.read_entry(&mut pos).1 {}
        }
        Some(pos)
    }

    /// [`is_common_word`] に当てはまる語の、単語 ID とコスト
    pub(crate) fn find_common_word(&self, key: &str) -> Option<(i32, f32)> {
        let query = [key.as_bytes(), &[0xff]].concat();
        let mut agent = self.agent.borrow_mut();
        agent.set_query_bytes(&query);
        if !self.data.common_words.predictive_search(&mut agent) {
            return None;
        }
        let value: &[u8; 8] = agent.key().as_bytes().get(query.len()..)?.first_chunk()?;
        let value = u64::from_le_bytes(*value);
        Some(((value >> 32) as i32, f32::from_bits(value as u32)))
    }

    /// 行の候補を順に渡す
    fn for_each_entry(&self, yomi: &str, mut f: impl FnMut(String, Option<(i32, f32)>)) {
        let Some(mut pos) = self.find_row(yomi) else {
            return;
        };
        let mut agent = self.agent.borrow_mut();
        loop {
            let (entry, is_last) = self.data.read_entry(&mut pos);
            let surface = match entry.kind {
                KIND_YOMI => yomi.to_string(),
                KIND_KATAKANA => to_katakana(yomi),
                _ => {
                    agent.set_query_id(entry.surface_id as usize);
                    self.data.surface_trie.reverse_lookup(&mut agent);
                    String::from_utf8_lossy(agent.key().as_bytes()).into_owned()
                }
            };
            f(surface, self.word(&entry));
            if is_last {
                return;
            }
        }
    }

    /// `yomi` の候補のうち、表記が `surface` のもの
    fn find_entry(&self, yomi: &str, surface: &str) -> Option<Entry> {
        let mut pos = self.find_row(yomi)?;
        let mut agent = self.agent.borrow_mut();
        agent.set_query_str(surface);
        let (kind, surface_id) = if surface == yomi {
            (KIND_YOMI, 0)
        } else if is_katakana_of(surface, yomi) {
            (KIND_KATAKANA, 0)
        } else if self.data.surface_trie.lookup(&mut agent) {
            (KIND_SURFACE, agent.key().id() as u32)
        } else {
            return None;
        };
        loop {
            let (entry, is_last) = self.data.read_entry(&mut pos);
            if (entry.kind, entry.surface_id) == (kind, surface_id) {
                return Some(entry);
            }
            if is_last {
                return None;
            }
        }
    }

    fn word(&self, entry: &Entry) -> Option<(i32, f32)> {
        let (word_id, cost) = entry.word?;
        Some((word_id as i32, self.data.cost(cost)))
    }
}

impl Data {
    /// すべての行を順に読み、行の位置と、候補が指す番号を確かめる。
    fn validate_rows(&self) -> Result<()> {
        let num_bits = self.rows.len() * 8;
        let num_surfaces = self.surface_trie.num_keys();
        let num_costs = self.costs.len() / 4;
        let (offsets, _) = self.bytes[self.row_offsets.clone()].as_chunks();
        let mut offsets = offsets.iter().map(|it| u32::from_le_bytes(*it) as usize);
        let mut pos = 0;
        for row in 0..self.num_rows {
            if row % ROWS_PER_BLOCK == 0 {
                ensure!(offsets.next() == Some(pos), "broken row offset");
            }
            loop {
                ensure!(pos < num_bits, "broken row");
                let (entry, is_last) = self.read_entry(&mut pos);
                ensure!(entry.kind <= KIND_SURFACE, "broken kind");
                ensure!(
                    entry.kind != KIND_SURFACE || (entry.surface_id as usize) < num_surfaces,
                    "broken surface id"
                );
                ensure!(
                    entry
                        .word
                        .is_none_or(|(_, cost)| (cost as usize) < num_costs),
                    "broken cost"
                );
                if is_last {
                    break;
                }
            }
        }
        ensure!(pos.div_ceil(8) * 8 == num_bits, "broken rows");
        Ok(())
    }

    /// `pos` の候補と、それが行の最後かどうかを返す。`pos` は次の候補へ進める。
    fn read_entry(&self, pos: &mut usize) -> (Entry, bool) {
        let rows = &self.bytes[self.rows.clone()];
        let mut read = |width: usize| {
            let value = read_bits(rows, *pos, width);
            *pos += width;
            value
        };
        let flags = read(4);
        let kind = (flags >> 1) & 3;
        let entry = Entry {
            kind,
            surface_id: if kind == KIND_SURFACE {
                read(self.widths.surface)
            } else {
                0
            },
            word: (flags >> 3 == 1).then(|| (read(self.widths.word_id), read(self.widths.cost))),
        };
        (entry, flags & 1 == 1)
    }

    fn cost(&self, index: u32) -> f32 {
        f32::from_bits(u32_at(&self.bytes[self.costs.clone()], index as usize * 4))
    }
}

impl KanaKanjiDict for Lexicon {
    fn get(&self, kana: &str) -> Option<Vec<String>> {
        let mut surfaces = Vec::new();
        self.for_each_entry(kana, |surface, _| surfaces.push(surface));
        Some(surfaces)
    }

    /// 索引を作るときに言語モデルと突き合わせてあるので、`lm` は引かない
    fn get_scored(&self, kana: &str, _lm: &dyn SystemUnigramLM) -> Vec<ScoredSurface> {
        let mut entries = Vec::new();
        self.for_each_entry(kana, |surface, word_id_and_score| {
            entries.push(ScoredSurface {
                surface,
                word_id_and_score,
            })
        });
        entries
    }

    /// 辞書の候補なら、`lm` は引かない
    fn find_score(
        &self,
        kana: &str,
        surface: &str,
        lm: &dyn SystemUnigramLM,
    ) -> Option<(i32, f32)> {
        match self.find_entry(kana, surface) {
            Some(entry) => self.word(&entry),
            None => find_word(lm, surface, kana),
        }
    }
}

impl KanaTrie for Lexicon {
    fn common_prefix_search(&self, query: &str) -> Vec<String> {
        let mut agent = self.agent.borrow_mut();
        agent.set_query_str(query);
        let mut found = Vec::new();
        while self.data.yomi_trie.common_prefix_search(&mut agent) {
            // 読みの文字が化けていると、文字の途中で終わることがある
            if let Some(yomi) = query.get(..agent.key().length()) {
                found.push(yomi.to_string());
            }
        }
        found
    }
}

/// 辞書と言語モデルから、索引のファイルの中身を作る。
///
/// 候補は 100 万件を超えるので、言語モデルは複数のスレッドで引く。言語モデルはスレッド間で共有
/// できないため、スレッドごとに `open_lm` で開く。結果はスレッドの数によらず同じになる。
pub(crate) fn build<L: SystemUnigramLM>(
    dict: &Candidates,
    open_lm: impl Fn() -> Result<L> + Sync,
    source_key: &str,
) -> Result<Vec<u8>> {
    // 候補ごとの種別と、KIND_SURFACE なら表記の番号。候補の通し番号順に並ぶ
    let mut kinds: Vec<(u32, u32)> = Vec::new();
    let mut surfaces: Vec<&str> = Vec::new();
    let mut surface_indexes: FxHashMap<&str, u32> = FxHashMap::default();
    for row in 0..dict.len() {
        let yomi = dict.yomi(row);
        kinds.extend(dict.surfaces(row).iter().map(|surface| {
            if *surface == yomi {
                (KIND_YOMI, 0)
            } else if is_katakana_of(surface, yomi) {
                (KIND_KATAKANA, 0)
            } else {
                let index = *surface_indexes.entry(surface).or_insert_with(|| {
                    surfaces.push(surface);
                    surfaces.len() as u32 - 1
                });
                (KIND_SURFACE, index)
            }
        }));
    }
    drop(surface_indexes);

    let (surface_trie, yomi_trie) = thread::scope(|scope| {
        let yomis = scope.spawn(|| build_trie((0..dict.len()).map(|row| dict.yomi(row))));
        (build_trie(surfaces.iter().copied()), yomis.join().unwrap())
    });
    let (surface_trie, surface_ids) = surface_trie?;
    let (yomi_trie, yomi_ids) = yomi_trie?;
    // 読みの ID 順に並べた、dict の行番号
    let mut order = vec![0; dict.len()];
    for (row, id) in yomi_ids.iter().enumerate() {
        order[*id as usize] = row;
    }

    let common_words = build_common_words(&open_lm()?)?;
    let words = find_words(dict, &order, open_lm)?;

    let mut costs: Vec<f32> = Vec::new();
    let mut cost_indexes: FxHashMap<u32, u32> = FxHashMap::default();
    let mut max_word_id = 0;
    let candidates = order.iter().flat_map(|row| dict.range(*row));
    let entries: Vec<Entry> = candidates
        .zip(words.into_iter().flatten())
        .map(|(candidate, word)| {
            let (kind, surface) = kinds[candidate];
            let surface_id = match kind {
                KIND_SURFACE => surface_ids[surface as usize],
                _ => 0,
            };
            let word = word.map(|(word_id, cost)| {
                let index = *cost_indexes.entry(cost.to_bits()).or_insert_with(|| {
                    costs.push(cost);
                    costs.len() as u32 - 1
                });
                max_word_id = max_word_id.max(word_id as u32);
                (word_id as u32, index)
            });
            Entry {
                kind,
                surface_id,
                word,
            }
        })
        .collect();

    let widths = Widths {
        surface: bit_width(surface_ids.len() as u32),
        word_id: bit_width(max_word_id),
        cost: bit_width(costs.len() as u32),
    };
    // read_bits が一度に読める幅
    ensure!(
        [widths.surface, widths.word_id, widths.cost]
            .iter()
            .all(|width| *width <= 24),
        "dictionary is too large"
    );

    let mut row_offsets = Vec::new();
    let mut writer = BitWriter::default();
    let mut entries = entries.iter();
    for (i, row) in order.iter().enumerate() {
        if i % ROWS_PER_BLOCK == 0 {
            row_offsets.extend(u32::try_from(writer.len)?.to_le_bytes());
        }
        let len = dict.range(*row).len();
        for (j, entry) in entries.by_ref().take(len).enumerate() {
            let is_last = j + 1 == len;
            let flags = is_last as u32 | entry.kind << 1 | (entry.word.is_some() as u32) << 3;
            writer.push(flags, 4);
            if entry.kind == KIND_SURFACE {
                writer.push(entry.surface_id, widths.surface);
            }
            if let Some((word_id, cost)) = entry.word {
                writer.push(word_id, widths.word_id);
                writer.push(cost, widths.cost);
            }
        }
    }

    let costs: Vec<u8> = costs.iter().flat_map(|cost| cost.to_le_bytes()).collect();
    let sections: [&[u8]; NUM_SECTIONS] = [
        source_key.as_bytes(),
        &costs,
        &row_offsets,
        &writer.bytes,
        &trie_bytes(&yomi_trie)?,
        &trie_bytes(&surface_trie)?,
        &trie_bytes(&common_words)?,
    ];
    let mut out = MAGIC.to_vec();
    out.extend(u32::try_from(dict.len())?.to_le_bytes());
    out.extend([
        widths.surface as u8,
        widths.word_id as u8,
        widths.cost as u8,
        0,
    ]);
    for section in sections {
        out.extend(u32::try_from(section.len())?.to_le_bytes());
    }
    debug_assert_eq!(out.len(), HEADER_LEN);
    for section in sections {
        out.extend(section);
        out.resize(out.len().next_multiple_of(8), 0);
    }
    Ok(out)
}

/// 言語モデルで見つかった単語の ID とコスト
type FoundWord = Option<(i32, f32)>;

/// すべての候補を言語モデルで引き、`order` の順に並べて返す。
///
/// 外側の `Vec` はスレッドごとの区切り。
fn find_words<L: SystemUnigramLM>(
    dict: &Candidates,
    order: &[usize],
    open_lm: impl Fn() -> Result<L> + Sync,
) -> Result<Vec<Vec<FoundWord>>> {
    let num_threads = thread::available_parallelism().map_or(1, |it| it.get());
    let chunk_len = order.len().div_ceil(num_threads).max(1);
    let open_lm = &open_lm;
    thread::scope(|scope| {
        let threads: Vec<_> = order
            .chunks(chunk_len)
            .map(|chunk| {
                scope.spawn(move || {
                    let lm = open_lm()?;
                    let words = chunk.iter().flat_map(|row| {
                        let yomi = dict.yomi(*row);
                        let surfaces = dict.surfaces(*row).iter();
                        surfaces.map(move |surface| (surface, yomi))
                    });
                    let words = words.map(|(surface, yomi)| find_word(&lm, surface, yomi));
                    Ok(words.collect())
                })
            })
            .collect();
        threads.into_iter().map(|it| it.join().unwrap()).collect()
    })
}

/// trie を作り、渡した順に並べたキーの ID も返す。
fn build_trie<'a>(keys: impl Iterator<Item = &'a str>) -> Result<(Trie, Vec<u32>)> {
    let mut keyset = Keyset::new();
    for key in keys {
        keyset.push_back_str(key)?;
    }
    let mut trie = Trie::new();
    trie.build(&mut keyset, 0);
    let ids = (0..keyset.num_keys()).map(|i| keyset.get(i).id() as u32);
    Ok((trie, ids.collect()))
}

/// [`is_common_word`] に当てはまる語を、言語モデルからすべて取り出す
fn build_common_words(lm: &impl SystemUnigramLM) -> Result<Trie> {
    let mut keyset = Keyset::new();
    for (word, (word_id, cost)) in COMMON_PREFIXES
        .iter()
        .flat_map(|prefix| lm.find_by_prefix(prefix))
    {
        let value = (word_id as u64) << 32 | cost.to_bits() as u64;
        keyset.push_back_bytes(
            &[word.as_bytes(), &[0xff], &value.to_le_bytes()].concat(),
            1.0,
        )?;
    }
    let mut trie = Trie::new();
    trie.build(&mut keyset, 0);
    Ok(trie)
}

fn trie_bytes(trie: &Trie) -> Result<Vec<u8>> {
    let mut writer = Writer::from_vec(Vec::with_capacity(trie.io_size()));
    trie.write(&mut writer)?;
    Ok(writer.into_inner()?)
}

fn u32_at(bytes: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::dict::candidates::CandidatesBuilder;
    use crate::lm::system_unigram_lm::MarisaSystemUnigramLMBuilder;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|it| it.to_string()).collect()
    }

    fn lm(words: &[(&str, f32)]) -> impl SystemUnigramLM {
        let mut builder = MarisaSystemUnigramLMBuilder::default();
        for (word, cost) in words {
            builder.add(word, *cost);
        }
        builder.set_total_words(10).set_unique_words(10);
        builder.build().unwrap()
    }

    fn lexicon(dict: HashMap<String, Vec<String>>, words: &[(&str, f32)]) -> Lexicon {
        Lexicon::from_bytes(lexicon_bytes(dict, words)).unwrap()
    }

    fn lexicon_bytes(dict: HashMap<String, Vec<String>>, words: &[(&str, f32)]) -> Vec<u8> {
        let mut builder = CandidatesBuilder::default();
        for (yomi, surfaces) in &dict {
            builder.add(yomi, surfaces.iter().map(String::as_str));
        }
        build(&builder.build(), || Ok(lm(words)), "key").unwrap()
    }

    /// 言語モデルを引かない (引いたら失敗する) ことを確かめるためのモデル
    struct Unreachable;

    impl SystemUnigramLM for Unreachable {
        fn get_cost(&self, _: u32) -> f32 {
            unreachable!()
        }
        fn find(&self, _: &str) -> Option<(i32, f32)> {
            unreachable!()
        }
        fn as_hash_map(&self) -> FxHashMap<String, (i32, f32)> {
            unreachable!()
        }
    }

    #[test]
    fn keeps_order_and_scores() {
        let words = [
            ("蛸/たこ", 1.5),
            ("たこ/たこ", 2.5),
            ("<NUM>回/<NUM>かい", 3.25),
        ];
        let lm = lm(&words);
        let dict = HashMap::from([
            ("たこ".to_string(), strings(&["凧", "タコ", "蛸", "たこ"])),
            ("かい".to_string(), strings(&["貝", "回"])),
        ]);
        let lexicon = lexicon(dict, &words);

        let found = lexicon.get_scored("たこ", &Unreachable);
        let got: Vec<_> = found
            .iter()
            .map(|it| (it.surface.as_str(), it.word_id_and_score))
            .collect();
        assert_eq!(
            got,
            vec![
                ("凧", None),
                ("タコ", None),
                ("蛸", lm.find("蛸/たこ")),
                ("たこ", lm.find("たこ/たこ")),
            ]
        );

        // 助数詞の代替キーで見つかるコストも、作成時に解決しておく
        let found = lexicon.get_scored("かい", &Unreachable);
        assert_eq!(found[1].word_id_and_score, lm.find("<NUM>回/<NUM>かい"));

        assert!(lexicon.get_scored("たこや", &Unreachable).is_empty());
        assert!(lexicon.get_scored("", &Unreachable).is_empty());
        assert_eq!(lexicon.source_key(), b"key");
    }

    /// 1 つの候補を引いた結果が、言語モデルを直接引いた結果と同じになることを確かめる
    #[test]
    fn finds_score_of_one_candidate() {
        let words = [
            ("蛸/たこ", 1.5),
            ("たこ/たこ", 2.5),
            ("タコ/たこ", 3.5),
            ("<NUM>回/<NUM>かい", 3.25),
            ("烏賊/いか", 4.5),
        ];
        let lm = lm(&words);
        let dict = HashMap::from([
            ("たこ".to_string(), strings(&["凧", "タコ", "蛸", "たこ"])),
            ("かい".to_string(), strings(&["貝", "回"])),
        ]);
        let lexicon = lexicon(dict, &words);

        // 辞書の候補は、言語モデルを引かずにわかる
        for (yomi, surface) in [
            ("たこ", "凧"),
            ("たこ", "タコ"),
            ("たこ", "蛸"),
            ("たこ", "たこ"),
            ("かい", "貝"),
            ("かい", "回"),
        ] {
            assert_eq!(
                lexicon.find_score(yomi, surface, &Unreachable),
                find_word(&lm, surface, yomi),
                "{surface}/{yomi}"
            );
        }
        // 辞書にない読み、その読みの候補にない表記、どこにもない表記
        for (yomi, surface) in [("いか", "烏賊"), ("たこ", "貝"), ("たこ", "多幸")] {
            assert_eq!(
                lexicon.find_score(yomi, surface, &lm),
                find_word(&lm, surface, yomi),
                "{surface}/{yomi}"
            );
        }
    }

    #[test]
    fn finds_common_words() {
        let words = [
            (BOS_TOKEN_KEY, 1.0),
            (EOS_TOKEN_KEY, 2.0),
            ("<NUM>回/<NUM>かい", 3.25),
            ("1日/1にち", 4.0),
            ("1日目/1にちめ", 5.0),
            ("「/「", 6.0),
            ("』/』", 7.0),
            ("蛸/たこ", 8.0),
        ];
        let lm = lm(&words);
        let lexicon = lexicon(HashMap::new(), &words);
        for (word, _) in words {
            let expected = lm.find(word).filter(|_| is_common_word(word));
            assert_eq!(lexicon.find_common_word(word), expected, "{word}");
        }
        assert!(!is_common_word("蛸/たこ"));
        // 途中までしか一致しない語は見つからない
        assert_eq!(lexicon.find_common_word("1日/1に"), None);
        assert_eq!(lexicon.find_common_word("2日/2にち"), None);
    }

    /// 行の位置は一定間隔でしか記録しないので、その前後を含めてすべて引けることを確かめる
    #[test]
    fn finds_all_rows() {
        let words: Vec<String> = (0..1000).map(|i| format!("よみ{i}")).collect();
        let dict = words.iter().enumerate().map(|(i, yomi)| {
            let surfaces = (0..i % 4 + 1).map(|j| format!("表記{i}-{j}")).collect();
            (yomi.clone(), surfaces)
        });
        let dict: HashMap<String, Vec<String>> = dict.collect();
        let keys: Vec<String> = (0..1000).map(|i| format!("表記{i}-0/よみ{i}")).collect();
        let costs: Vec<(&str, f32)> = keys
            .iter()
            .map(String::as_str)
            .zip((0..).map(|i| i as f32))
            .collect();
        let lm = lm(&costs);
        let lexicon = lexicon(dict.clone(), &costs);
        for (yomi, surfaces) in dict {
            // 言語モデルはスレッドに分けて引くので、ほかの行の結果と入れ替わっていないことも確かめる
            for (surface, scored) in surfaces.iter().zip(lexicon.get_scored(&yomi, &Unreachable)) {
                assert_eq!(
                    scored.word_id_and_score,
                    lm.find(&format!("{surface}/{yomi}"))
                );
            }
            assert_eq!(lexicon.get(&yomi), Some(surfaces));
        }
    }

    #[test]
    fn searches_common_prefix() {
        let dict = ["わ", "わた", "わたし", "わし"].map(|yomi| (yomi.into(), strings(&["x"])));
        let lexicon = lexicon(HashMap::from(dict), &[]);
        assert_eq!(
            lexicon.common_prefix_search("わたしの"),
            vec!["わ", "わた", "わたし"]
        );
        assert!(lexicon.common_prefix_search("たし").is_empty());
    }

    #[test]
    fn empty_dict() {
        let lexicon = lexicon(HashMap::new(), &[]);
        assert_eq!(lexicon.get("あ"), Some(vec![]));
        assert!(lexicon.common_prefix_search("あ").is_empty());
    }

    #[test]
    fn rejects_broken_file() {
        let dict = HashMap::from([("たこ".to_string(), strings(&["凧"]))]);
        let bytes = lexicon_bytes(dict, &[]);
        for len in 0..bytes.len() {
            assert!(Lexicon::from_bytes(bytes[..len].to_vec()).is_err());
        }
        let mut other_version = bytes;
        other_version[7] += 1;
        assert!(Lexicon::from_bytes(other_version).is_err());
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

        /// 索引にしても、候補とその順番、言語モデルのコスト、読みの検索結果が変わらない
        #[test]
        fn random_dict_is_kept_in_lexicon(
            dict in prop::collection::hash_map(
                "[あいかが0-9]{1,4}",
                prop::collection::vec("[あいアイ亜回a1]{1,3}", 1..5),
                0..80,
            ),
            words in prop::collection::btree_map(
                "[あいアイ亜回a1]{1,3}/[あいかが0-9]{1,4}|<NUM>回/<NUM>[あかが]",
                0.0..10.0f32,
                0..40,
            ),
            query in "[あいかが0-9]{0,6}",
        ) {
            let words: Vec<_> = words.iter().map(|(key, cost)| (key.as_str(), *cost)).collect();
            let lm = lm(&words);
            let lexicon = lexicon(dict.clone(), &words);
            for (yomi, surfaces) in &dict {
                let mut expected: Vec<_> = vec![];
                for surface in surfaces {
                    let item = (surface.clone(), find_word(&lm, surface, yomi));
                    if !expected.contains(&item) {
                        expected.push(item);
                    }
                }
                let found = lexicon.get_scored(yomi, &Unreachable).into_iter();
                let found: Vec<_> = found.map(|it| (it.surface, it.word_id_and_score)).collect();
                prop_assert_eq!(found, expected, "{}", yomi);
            }
            for (word, _) in &words {
                let expected = lm.find(word).filter(|_| is_common_word(word));
                prop_assert_eq!(lexicon.find_common_word(word), expected, "{}", word);
            }
            let expected: Vec<_> = (query.char_indices())
                .map(|(i, c)| query[..i + c.len_utf8()].to_string())
                .filter(|it| dict.contains_key(it))
                .collect();
            prop_assert_eq!(lexicon.common_prefix_search(&query), expected);
            if !dict.contains_key(&query) {
                prop_assert!(lexicon.get_scored(&query, &Unreachable).is_empty());
            }
        }
    }
}
