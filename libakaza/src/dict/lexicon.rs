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
//! magic          [8]  "AKZLEXI\x01" (末尾の 1 バイトがバージョン)
//! num_rows       u32  読みの数
//! surface_bits   u8   表記 ID のビット幅
//! word_id_bits   u8   単語 ID のビット幅
//! cost_bits      u8   コスト番号のビット幅
//! reserved       u8
//! section_lens   u32 × 6  以下の各セクションのバイト数
//! source_key     作成元を表す文字列。現在の辞書や設定と一致しなければ作り直す
//! costs          f32 の並び。コスト番号 → コスト
//! row_offsets    u32 の並び。ROWS_PER_BLOCK 行ごとの、rows 内の位置 (ビット)
//! rows           読みの ID 順に、行を隙間なく並べたもの
//! yomi_trie      marisa-trie。キー ID が読みの ID になる
//! surface_trie   marisa-trie。キー ID が表記 ID になる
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
use std::collections::HashMap;
use std::fs::File;
use std::ops::Range;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use memmap2::Mmap;
use rsmarisa::grimoire::io::Writer;
use rsmarisa::{Agent, Keyset, Trie};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::kana_kanji::base::{KanaKanjiDict, ScoredSurface};
use crate::kana_trie::base::KanaTrie;
use crate::katakana::to_katakana;
use crate::lm::base::SystemUnigramLM;
use crate::lm::ngram_table::{Bytes, read_bits};
use crate::lm::word_lookup::find_word;

const MAGIC: [u8; 8] = *b"AKZLEXI\x01";
const NUM_SECTIONS: usize = 6;
const HEADER_LEN: usize = 16 + 4 * NUM_SECTIONS;
/// 行の位置を記録する間隔。目的の行までは、直前に記録した位置から順に読み飛ばす。
const ROWS_PER_BLOCK: usize = 32;

const KIND_YOMI: u32 = 0;
const KIND_KATAKANA: u32 = 1;
const KIND_SURFACE: u32 = 2;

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
        ] = sections;

        let load_trie = |range: Range<usize>| -> Result<Trie> {
            // SAFETY: bytes は Data の中で trie と一緒に保持し、trie より後に破棄する。中身は
            // ヒープか mmap の領域にあるので、bytes をムーブしてもアドレスは変わらない。
            let data: &'static [u8] =
                unsafe { std::slice::from_raw_parts(bytes[range.clone()].as_ptr(), range.len()) };
            let mut trie = Trie::new();
            trie.map(data)?;
            Ok(trie)
        };
        let yomi_trie = load_trie(yomi_trie)?;
        let surface_trie = load_trie(surface_trie)?;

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
        Ok(Self::new(Arc::new(Data {
            yomi_trie,
            surface_trie,
            num_rows,
            widths,
            source_key,
            costs,
            row_offsets,
            rows,
            bytes,
        })))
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
            let word = entry
                .word
                .map(|(word_id, cost)| (word_id as i32, self.data.cost(cost)));
            f(surface, word);
            if is_last {
                return;
            }
        }
    }
}

impl Data {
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
        // 壊れたデータでも止まるように、末尾に達したら行の終わりとみなす
        let is_last = flags & 1 == 1 || *pos >= rows.len() * 8;
        (entry, is_last)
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
}

impl KanaTrie for Lexicon {
    fn common_prefix_search(&self, query: &str) -> Vec<String> {
        let mut agent = self.agent.borrow_mut();
        agent.set_query_str(query);
        let mut found = Vec::new();
        while self.data.yomi_trie.common_prefix_search(&mut agent) {
            found.push(query[..agent.key().length()].to_string());
        }
        found
    }
}

/// 辞書と言語モデルから、索引のファイルの中身を作る。
pub(crate) fn build(
    dict: HashMap<String, Vec<String>>,
    lm: &dyn SystemUnigramLM,
    source_key: &str,
) -> Result<Vec<u8>> {
    let katakanas: HashMap<&str, String> = dict
        .keys()
        .map(|yomi| (yomi.as_str(), to_katakana(yomi)))
        .collect();
    let mut dict: Vec<(&str, &Vec<String>)> = dict
        .iter()
        .map(|(yomi, surfaces)| (yomi.as_str(), surfaces))
        .filter(|(yomi, surfaces)| !yomi.is_empty() && !surfaces.is_empty())
        .collect();

    let mut surfaces: FxHashSet<&str> = FxHashSet::default();
    for (yomi, candidates) in &dict {
        surfaces.extend(
            candidates
                .iter()
                .filter(|surface| surface != yomi && **surface != katakanas[yomi])
                .map(String::as_str),
        );
    }
    let (surface_trie, surface_ids) = build_trie(surfaces.into_iter())?;
    let (yomi_trie, yomi_ids) = build_trie(dict.iter().map(|(yomi, _)| *yomi))?;
    dict.sort_by_cached_key(|(yomi, _)| yomi_ids[yomi]);

    let mut costs: Vec<f32> = Vec::new();
    let mut cost_indexes: FxHashMap<u32, u32> = FxHashMap::default();
    let mut max_word_id = 0;
    let mut rows: Vec<Vec<Entry>> = Vec::with_capacity(dict.len());
    for (yomi, surfaces) in &dict {
        let katakana = &katakanas[yomi];
        let row = surfaces.iter().map(|surface| {
            let (kind, surface_id) = if surface == yomi {
                (KIND_YOMI, 0)
            } else if surface == katakana {
                (KIND_KATAKANA, 0)
            } else {
                (KIND_SURFACE, surface_ids[surface.as_str()])
            };
            let word = find_word(lm, surface, yomi).map(|(word_id, cost)| {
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
        });
        rows.push(row.collect());
    }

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
    for (i, row) in rows.iter().enumerate() {
        if i % ROWS_PER_BLOCK == 0 {
            row_offsets.extend(u32::try_from(writer.len)?.to_le_bytes());
        }
        for (j, entry) in row.iter().enumerate() {
            let is_last = j + 1 == row.len();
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
    ];
    let mut out = MAGIC.to_vec();
    out.extend(u32::try_from(rows.len())?.to_le_bytes());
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

/// trie を作り、キーと ID の対応も返す。
fn build_trie<'a>(keys: impl Iterator<Item = &'a str>) -> Result<(Trie, FxHashMap<&'a str, u32>)> {
    let keys: Vec<&str> = keys.collect();
    let mut keyset = Keyset::new();
    for key in &keys {
        keyset.push_back_str(key)?;
    }
    let mut trie = Trie::new();
    trie.build(&mut keyset, 0);
    let ids = (0..keys.len()).map(|i| (keys[i], keyset.get(i).id() as u32));
    Ok((trie, ids.collect()))
}

fn trie_bytes(trie: &Trie) -> Result<Vec<u8>> {
    let mut writer = Writer::from_vec(Vec::with_capacity(trie.io_size()));
    trie.write(&mut writer)?;
    Ok(writer.into_inner()?)
}

fn bit_width(max: u32) -> usize {
    (u32::BITS - max.leading_zeros()) as usize
}

fn u32_at(bytes: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap())
}

/// [`read_bits`] で読める形で、下位ビットから詰めて書く
#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    len: usize,
}

impl BitWriter {
    fn push(&mut self, value: u32, width: usize) {
        for i in 0..width {
            if self.len.is_multiple_of(8) {
                self.bytes.push(0);
            }
            *self.bytes.last_mut().unwrap() |= ((value >> i & 1) as u8) << (self.len % 8);
            self.len += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

    fn lexicon(dict: HashMap<String, Vec<String>>, lm: &dyn SystemUnigramLM) -> Lexicon {
        Lexicon::from_bytes(build(dict, lm, "key").unwrap()).unwrap()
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
        let lm = lm(&[
            ("蛸/たこ", 1.5),
            ("たこ/たこ", 2.5),
            ("<NUM>回/<NUM>かい", 3.25),
        ]);
        let dict = HashMap::from([
            ("たこ".to_string(), strings(&["凧", "タコ", "蛸", "たこ"])),
            ("かい".to_string(), strings(&["貝", "回"])),
        ]);
        let lexicon = lexicon(dict, &lm);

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

    /// 行の位置は一定間隔でしか記録しないので、その前後を含めてすべて引けることを確かめる
    #[test]
    fn finds_all_rows() {
        let words: Vec<String> = (0..1000).map(|i| format!("よみ{i}")).collect();
        let dict = words.iter().enumerate().map(|(i, yomi)| {
            let surfaces = (0..i % 4 + 1).map(|j| format!("表記{i}-{j}")).collect();
            (yomi.clone(), surfaces)
        });
        let dict: HashMap<String, Vec<String>> = dict.collect();
        let lexicon = lexicon(dict.clone(), &lm(&[]));
        for (yomi, surfaces) in dict {
            assert_eq!(lexicon.get(&yomi), Some(surfaces));
        }
    }

    #[test]
    fn searches_common_prefix() {
        let dict = ["わ", "わた", "わたし", "わし"].map(|yomi| (yomi.into(), strings(&["x"])));
        let lexicon = lexicon(HashMap::from(dict), &lm(&[]));
        assert_eq!(
            lexicon.common_prefix_search("わたしの"),
            vec!["わ", "わた", "わたし"]
        );
        assert!(lexicon.common_prefix_search("たし").is_empty());
    }

    #[test]
    fn empty_dict() {
        let lexicon = lexicon(HashMap::new(), &lm(&[]));
        assert_eq!(lexicon.get("あ"), Some(vec![]));
        assert!(lexicon.common_prefix_search("あ").is_empty());
    }

    #[test]
    fn rejects_broken_file() {
        let dict = HashMap::from([("たこ".to_string(), strings(&["凧"]))]);
        let bytes = build(dict, &lm(&[]), "key").unwrap();
        for len in 0..bytes.len() {
            assert!(Lexicon::from_bytes(bytes[..len].to_vec()).is_err());
        }
        let mut other_version = bytes;
        other_version[7] += 1;
        assert!(Lexicon::from_bytes(other_version).is_err());
    }
}
