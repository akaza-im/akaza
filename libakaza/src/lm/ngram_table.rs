//! 単語ペア (bigram / skip-bigram) のコスト表。
//!
//! 前の単語ごとに後続語をまとめて並べる。ビタビは同じ前単語に対して多数の後続語を引くので、
//! 参照するデータが近くに固まり、mmap したときに触れるページも少なくなる。
//!
//! # ファイルフォーマット
//!
//! 整数はすべてリトルエンディアン。u24 は 3 バイト。
//!
//! ```text
//! magic          [8]  "AKZNGRM\x02" (末尾の 1 バイトがバージョン)
//! num_words      u32  単語 ID の上限 + 1
//! num_entries    u32  ペアの数
//! default_cost   f32  表にないペアのコスト
//! metadata_len   u32
//! costs          f32 × 256  スコア → コスト
//! metadata       [metadata_len]  "キー\t値\n" の繰り返し
//! ranks          単語 ID → 内部 ID。num_words - 1 を表せるビット幅で詰める
//! group_offsets  u32 × (グループ数 + 1)  groups 内の各グループの範囲
//! groups         グループの並び
//! ```
//!
//! 内部 ID は後続語として現れる種類数の多い順に振る。よく使う語の ID が小さくなり、差分が縮む。
//!
//! グループは、内部 ID の順に [`ROWS_PER_GROUP`] 行ずつまとめたもの。
//!
//! ```text
//! width          u8                         row_ends のビット幅
//! row_ends       width bit × ROWS_PER_GROUP  各行の終わりの位置 (先頭の行基準)
//! rows           行の並び
//! ```
//!
//! 行は、後続語の内部 ID を昇順に並べて [`BLOCK_LEN`] 件ずつのブロックに分けたもの。
//!
//! ```text
//! len            LEB128                 後続語の数。後続語がない行は 0 バイト
//! first_ids      u24 × ブロック数        各ブロックの先頭の内部 ID
//! block_offsets  u24 × (ブロック数 - 1)  2 番目以降のブロックの位置 (先頭ブロック基準)
//! blocks:
//!   widths       u8                     下位 5 bit: low_width、上位 3 bit: score_width (7 は 8 bit)
//!   min_score    u8                     ブロック内のスコアの最小値
//!   scores       score_width bit × 件数        スコア - min_score
//!   lows         low_width bit × (件数 - 1)    gap の下位ビット
//!   highs        gap の上位ビット。値 0, 1, 2, … ごとに、件数だけ 1 を並べて 0 で区切る
//! ```
//!
//! gap は「後続語の内部 ID - ブロックの先頭の内部 ID - 1」で、2 件目以降について記録する
//! (Elias-Fano 符号)。上位ビットの値が同じものだけを比べればよいので、先頭から順に復号しなくても
//! 目的の ID を探せる。ビット列は下位ビットから隙間なく詰め、ブロックの終わりだけバイト境界に揃える。

use std::fs::File;
use std::ops::{Deref, Range};

use anyhow::{Context, Result, bail, ensure};
use memmap2::Mmap;

use crate::lm::model_metadata::{AKAZA_DATA_VERSION_KEY, BUILD_TIMESTAMP_KEY, ModelMetadata};

const MAGIC: [u8; 8] = *b"AKZNGRM\x02";
const HEADER_LEN: usize = 24;
const NUM_SCORES: usize = 256;
const BLOCK_LEN: usize = 64;
const ROWS_PER_GROUP: usize = 16;
const U24_MAX: usize = 0xff_ffff;
/// 行の len のバイト数の上限。内部 ID は 24 bit なので 4 バイトに収まる
const MAX_LEN_BYTES: usize = 4;

/// ファイルの中身。メモリ上に作ったものか、mmap したもの
pub(crate) enum Bytes {
    Owned(Vec<u8>),
    Mapped(Mmap),
}

impl Deref for Bytes {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        match self {
            Bytes::Owned(bytes) => bytes,
            Bytes::Mapped(mmap) => mmap,
        }
    }
}

/// 単語ペアのコスト表。
pub struct NgramTable {
    bytes: Bytes,
    num_words: usize,
    num_entries: usize,
    default_cost: f32,
    costs: Box<[f32; NUM_SCORES]>,
    metadata: Range<usize>,
    rank_width: usize,
    ranks: Range<usize>,
    group_offsets: Range<usize>,
    groups: Range<usize>,
}

impl NgramTable {
    /// ファイルがこの形式かどうかを、先頭のマジックで判定する。バージョンは見ない。
    pub fn is_ngram_table(path: &str) -> Result<bool> {
        use std::io::Read as _;

        let mut head = Vec::new();
        File::open(path)
            .with_context(|| format!("Cannot open {path}"))?
            .take(MAGIC.len() as u64)
            .read_to_end(&mut head)?;
        Ok(head.len() == MAGIC.len() && head[..7] == MAGIC[..7])
    }

    /// ファイルを mmap して開く。
    pub fn open(path: &str) -> Result<NgramTable> {
        let file = File::open(path).with_context(|| format!("Cannot open {path}"))?;
        // SAFETY: 読み取り専用で map する。使用中のファイルを上書き・切り詰めしないことが前提で、
        // モデルの更新は別ファイルへの差し替え (unlink + create や rename) で行われる。
        let mmap = unsafe { Mmap::map(&file) }.with_context(|| format!("Cannot mmap {path}"))?;
        Self::parse(Bytes::Mapped(mmap)).with_context(|| format!("Cannot load {path}"))
    }

    pub(crate) fn from_bytes(bytes: Vec<u8>) -> Result<NgramTable> {
        Self::parse(Bytes::Owned(bytes))
    }

    fn parse(bytes: Bytes) -> Result<NgramTable> {
        ensure!(bytes.len() >= HEADER_LEN, "file is too short");
        ensure!(bytes[..7] == MAGIC[..7], "not an n-gram table");
        ensure!(
            bytes[7] == MAGIC[7],
            "unsupported n-gram table version: {}",
            bytes[7]
        );
        let u32_at = |pos: usize| u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap());
        let num_words = u32_at(8) as usize;
        let num_entries = u32_at(12) as usize;
        let default_cost = f32::from_bits(u32_at(16));
        ensure!(num_words <= U24_MAX + 1, "too many words: {num_words}");

        let costs_range = HEADER_LEN..HEADER_LEN + 4 * NUM_SCORES;
        ensure!(costs_range.end <= bytes.len(), "file is truncated");
        let costs = Box::new(std::array::from_fn(|score| {
            f32::from_bits(u32_at(costs_range.start + 4 * score))
        }));
        let metadata = costs_range.end..costs_range.end + u32_at(20) as usize;
        let rank_width = rank_width(num_words);
        let ranks = metadata.end..metadata.end + (rank_width * num_words).div_ceil(8);
        let num_groups = num_words.div_ceil(ROWS_PER_GROUP);
        let group_offsets = ranks.end..ranks.end + 4 * (num_groups + 1);
        ensure!(group_offsets.end <= bytes.len(), "file is truncated");
        let groups = group_offsets.end..bytes.len();
        ensure!(
            u32_at(group_offsets.end - 4) as usize == groups.len(),
            "file is truncated"
        );

        Ok(NgramTable {
            bytes,
            num_words,
            num_entries,
            default_cost,
            costs,
            metadata,
            rank_width,
            ranks,
            group_offsets,
            groups,
        })
    }

    pub fn len(&self) -> usize {
        self.num_entries
    }

    pub fn is_empty(&self) -> bool {
        self.num_entries == 0
    }

    pub fn default_cost(&self) -> f32 {
        self.default_cost
    }

    /// 表にあるコストの下限
    pub fn min_cost(&self) -> f32 {
        self.costs.iter().copied().fold(f32::INFINITY, f32::min)
    }

    pub fn metadata(&self) -> ModelMetadata {
        let mut metadata = ModelMetadata::default();
        let text = String::from_utf8_lossy(&self.bytes[self.metadata.clone()]);
        for (key, value) in text.lines().filter_map(|line| line.split_once('\t')) {
            match key {
                BUILD_TIMESTAMP_KEY => metadata.build_timestamp = Some(value.to_string()),
                AKAZA_DATA_VERSION_KEY => metadata.akaza_data_version = Some(value.to_string()),
                _ => {}
            }
        }
        metadata
    }

    /// (word_id1, word_id2) のコスト。表になければ None。
    pub fn get(&self, word_id1: i32, word_id2: i32) -> Option<f32> {
        let target = self.rank(word_id2)?;
        let row = self.row(self.rank(word_id1)?)?;
        let block = row.find_block(target)?;
        let index = block.position(target)?;
        Some(self.costs[block.score(index) as usize])
    }

    /// 全ペアを (word_id1, word_id2, cost) で列挙する。順序は不定。
    pub fn iter(&self) -> impl Iterator<Item = (i32, i32, f32)> + '_ {
        let mut word_ids = vec![0i32; self.num_words];
        for word_id in 0..self.num_words as i32 {
            if let Some(slot) = self
                .rank(word_id)
                .and_then(|rank| word_ids.get_mut(rank as usize))
            {
                *slot = word_id;
            }
        }
        let mut entries = Vec::new();
        let mut next_rank = 0;
        std::iter::from_fn(move || {
            while entries.is_empty() && next_rank < self.num_words {
                let row = self.row(next_rank as u32);
                for block in row.iter().flat_map(|row| {
                    (0..row.num_blocks()).filter_map(|block_index| row.block(block_index))
                }) {
                    entries.extend(block.ids().enumerate().filter_map(|(index, rank)| {
                        let word_id2 = *word_ids.get(rank as usize)?;
                        let cost = self.costs[block.score(index) as usize];
                        Some((word_ids[next_rank], word_id2, cost))
                    }));
                }
                next_rank += 1;
            }
            entries.pop()
        })
    }

    #[inline]
    fn rank(&self, word_id: i32) -> Option<u32> {
        let word_id = usize::try_from(word_id).ok()?;
        if word_id >= self.num_words {
            return None;
        }
        let ranks = &self.bytes[self.ranks.clone()];
        Some(read_bits(ranks, self.rank_width * word_id, self.rank_width))
    }

    #[inline]
    fn row(&self, rank: u32) -> Option<Row<'_>> {
        let rank = rank as usize;
        let offsets = &self.bytes[self.group_offsets.clone()];
        let offset = offsets.get(4 * (rank / ROWS_PER_GROUP)..)?.first_chunk()?;
        let group = self.bytes[self.groups.clone()].get(u32::from_le_bytes(*offset) as usize..)?;

        let (&width, group) = group.split_first()?;
        let width = width as usize;
        let row_end = |index: usize| read_bits(group, width * index, width) as usize;
        let index = rank % ROWS_PER_GROUP;
        let start = if index == 0 { 0 } else { row_end(index - 1) };
        if start == row_end(index) {
            return None;
        }
        let row = Row::parse(group.get(row_ends_len(width) + start..)?)?;
        // 後続語は重複しないので、単語の数より多ければ壊れている。そのまま列挙すると大量のメモリを使う
        (row.len <= self.num_words).then_some(row)
    }
}

/// 内部 ID を格納するビット幅
fn rank_width(num_words: usize) -> usize {
    bit_width(num_words.saturating_sub(1) as u32)
}

/// グループの row_ends のバイト数
#[inline]
fn row_ends_len(width: usize) -> usize {
    (width * ROWS_PER_GROUP).div_ceil(8)
}

/// 1 つの前単語に対する後続語の並び
struct Row<'a> {
    /// 行の len の直後からファイルの末尾まで。まとめて 8 バイト読むため、あえて行の終わりで切らない
    bytes: &'a [u8],
    len: usize,
}

impl<'a> Row<'a> {
    /// `bytes` は行の先頭からファイルの末尾まで。
    #[inline]
    fn parse(bytes: &'a [u8]) -> Option<Row<'a>> {
        let mut len = 0;
        for (index, &byte) in bytes.iter().take(MAX_LEN_BYTES).enumerate() {
            len |= ((byte & 0x7f) as usize) << (7 * index);
            if byte < 0x80 {
                let bytes = &bytes[index + 1..];
                return (len > 0).then_some(Row { bytes, len });
            }
        }
        None
    }

    #[inline]
    fn num_blocks(&self) -> usize {
        self.len.div_ceil(BLOCK_LEN)
    }

    #[inline]
    fn first_id(&self, block_index: usize) -> Option<u32> {
        read_u24(self.bytes, 3 * block_index)
    }

    /// target を含みうるブロックを探す
    #[inline]
    fn find_block(&self, target: u32) -> Option<Block<'a>> {
        // 先頭 ID が target 以下の最後のブロック
        let mut low = 0;
        let mut high = self.num_blocks();
        while low < high {
            let mid = (low + high) / 2;
            if self.first_id(mid)? <= target {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        self.block(low.checked_sub(1)?)
    }

    #[inline]
    fn block(&self, block_index: usize) -> Option<Block<'a>> {
        let num_blocks = self.num_blocks();
        let offsets = 3 * num_blocks;
        let blocks = offsets + 3 * (num_blocks - 1);
        let start = match block_index {
            0 => 0,
            _ => read_u24(self.bytes, offsets + 3 * (block_index - 1))? as usize,
        };
        let len = (self.len - block_index * BLOCK_LEN).min(BLOCK_LEN);

        let (&[widths, min_score], bits) = self.bytes.get(blocks + start..)?.split_first_chunk()?;
        let score_width = match widths >> 5 {
            7 => 8,
            width => width as usize,
        };
        let low_width = (widths & 31) as usize;
        let lows = score_width * len;
        Some(Block {
            first_id: self.first_id(block_index)?,
            len,
            min_score,
            score_width,
            low_width,
            bits,
            lows,
            highs: lows + low_width * (len - 1),
        })
    }
}

struct Block<'a> {
    first_id: u32,
    len: usize,
    min_score: u8,
    score_width: usize,
    low_width: usize,
    /// scores, lows, highs を並べたビット列の先頭からファイルの末尾まで
    bits: &'a [u8],
    /// bits 内の lows の位置 (ビット)
    lows: usize,
    /// bits 内の highs の位置 (ビット)
    highs: usize,
}

impl Block<'_> {
    #[inline]
    fn score(&self, index: usize) -> u8 {
        let score = read_bits(self.bits, self.score_width * index, self.score_width);
        self.min_score.wrapping_add(score as u8)
    }

    /// `index` 番目の gap の下位ビット
    #[inline]
    fn low(&self, index: usize) -> u32 {
        read_bits(
            self.bits,
            self.lows + self.low_width * index,
            self.low_width,
        )
    }

    /// 全ブロックの ID を昇順に列挙する。
    fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        let mut pos = self.highs;
        let gaps = (0..self.len - 1).map(move |index| {
            while pos < self.bits.len() * 8 && read_bits(self.bits, pos, 1) == 0 {
                pos += 1;
            }
            // ここまでの 0 の数が上位ビットの値になる
            let high = (pos - self.highs - index) as u32;
            pos += 1;
            high.wrapping_shl(self.low_width as u32) | self.low(index)
        });
        std::iter::once(self.first_id)
            .chain(gaps.map(|gap| self.first_id.wrapping_add(gap).wrapping_add(1)))
    }

    /// 上位ビットが `high` 以上の最初の gap について、(highs での位置, 番号) を返す。
    ///
    /// highs の中で、`high` 個目の 0 の直後を探す。それより前にある 1 の数が番号になる。
    #[inline]
    fn find_high(&self, high: usize) -> Option<(usize, usize)> {
        let num_gaps = self.len - 1;
        let mut pos = self.highs;
        let mut index = 0;
        let mut rest = high;
        // 最後の gap を過ぎた後は別のデータなので、そこまでに見つからなければ打ち切る
        while index < num_gaps {
            if rest == 0 {
                return Some((pos, index));
            }
            let word = !read_word(self.bits, pos) & ((1 << WORD_BITS) - 1);
            let zeros = word.count_ones() as usize;
            let skipped = if zeros < rest {
                rest -= zeros;
                index += WORD_BITS - zeros;
                WORD_BITS
            } else {
                let last_zero = (1..rest).fold(word, |word, _| word & (word - 1));
                let skipped = last_zero.trailing_zeros() as usize + 1;
                index += skipped - rest;
                rest = 0;
                skipped
            };
            pos += skipped;
        }
        None
    }

    /// `target` が何番目にあるかを探す。`target` は先頭の ID 以上であること。
    #[inline]
    fn position(&self, target: u32) -> Option<usize> {
        let Some(gap) = (target - self.first_id).checked_sub(1) else {
            return Some(0);
        };
        let high = (gap >> self.low_width) as usize;
        let low = gap & ((1 << self.low_width) - 1);

        let (mut pos, mut index) = self.find_high(high)?;
        while index < self.len - 1 && read_bits(self.bits, pos, 1) == 1 {
            let found = self.low(index);
            if found >= low {
                return (found == low).then_some(index + 1);
            }
            pos += 1;
            index += 1;
        }
        None
    }
}

#[inline]
fn read_u24(bytes: &[u8], pos: usize) -> Option<u32> {
    let b = bytes.get(pos..pos + 3)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], 0]))
}

/// [`read_word`] で必ず読めるビット数
const WORD_BITS: usize = 56;

/// bit_pos から [`WORD_BITS`] ビット以上を読む。範囲外は 0 とみなす。
#[inline]
fn read_word(bytes: &[u8], bit_pos: usize) -> u64 {
    let rest = bytes.get(bit_pos / 8..).unwrap_or(&[]);
    let word = match rest.first_chunk::<8>() {
        Some(chunk) => u64::from_le_bytes(*chunk),
        None => {
            let mut chunk = [0; 8];
            chunk[..rest.len()].copy_from_slice(rest);
            u64::from_le_bytes(chunk)
        }
    };
    word >> (bit_pos % 8)
}

/// bit_pos から width (31 以下) ビットを読む。範囲外は 0 とみなす。
#[inline]
pub(crate) fn read_bits(bytes: &[u8], bit_pos: usize, width: usize) -> u32 {
    (read_word(bytes, bit_pos) & ((1 << (width & 31)) - 1)) as u32
}

/// [`NgramTable`] のバイト列を組み立てる。
#[derive(Default)]
pub(crate) struct NgramTableBuilder {
    entries: Vec<(u32, u32, f32)>,
}

impl NgramTableBuilder {
    /// 同じペアを複数回追加した場合は、最後のものが有効になる。
    pub(crate) fn add(&mut self, word_id1: i32, word_id2: i32, cost: f32) {
        let to_u24 = |word_id: i32| {
            u32::try_from(word_id)
                .ok()
                .filter(|&id| id as usize <= U24_MAX)
                .unwrap_or_else(|| panic!("word_id is out of 24bit range: {word_id}"))
        };
        assert!(cost.is_finite(), "cost must be finite: {cost}");
        self.entries
            .push((to_u24(word_id1), to_u24(word_id2), cost));
    }

    pub(crate) fn build(&self, default_cost: f32, metadata: &ModelMetadata) -> Result<Vec<u8>> {
        let num_words = self
            .entries
            .iter()
            .map(|&(id1, id2, _)| id1.max(id2) as usize + 1)
            .max()
            .unwrap_or(0);
        let ranks = self.ranks(num_words);

        let mut entries: Vec<(u32, u32, f32)> = self
            .entries
            .iter()
            .map(|&(id1, id2, cost)| (ranks[id1 as usize], ranks[id2 as usize], cost))
            .collect();
        entries.sort_by_key(|&(rank1, rank2, _)| (rank1, rank2));
        entries.dedup_by(|next, prev| {
            let same = (next.0, next.1) == (prev.0, prev.1);
            if same {
                prev.2 = next.2;
            }
            same
        });

        let min_cost = entries.iter().map(|e| e.2).reduce(f32::min).unwrap_or(0.0);
        let max_cost = entries.iter().map(|e| e.2).reduce(f32::max).unwrap_or(0.0);
        let cost_step = (max_cost - min_cost) / u8::MAX as f32;
        let to_score = |cost: f32| match cost_step {
            0.0 => 0,
            _ => ((cost - min_cost) / cost_step).round() as u8,
        };

        let mut groups = Vec::new();
        let mut group_offsets = vec![0u32];
        let mut rest = &entries[..];
        for first_rank in (0..num_words as u32).step_by(ROWS_PER_GROUP) {
            let mut rows = Vec::new();
            let mut row_ends = Vec::new();
            for rank in first_rank..first_rank + ROWS_PER_GROUP as u32 {
                let (row, next) = rest.split_at(rest.partition_point(|e| e.0 == rank));
                rest = next;
                write_row(&mut rows, row, to_score)?;
                row_ends.push(u32::try_from(rows.len())?);
            }
            let width = bit_width(rows.len() as u32);
            // read_bits が一度に読める幅
            ensure!(width <= 31, "n-gram table is too large");
            let mut writer = BitWriter::default();
            row_ends.iter().for_each(|&end| writer.push(end, width));
            groups.push(width as u8);
            groups.extend(writer.bytes);
            groups.extend(rows);
            group_offsets.push(u32::try_from(groups.len()).context("n-gram table is too large")?);
        }

        let mut metadata_text = String::new();
        for (key, value) in [
            (BUILD_TIMESTAMP_KEY, &metadata.build_timestamp),
            (AKAZA_DATA_VERSION_KEY, &metadata.akaza_data_version),
        ] {
            if let Some(value) = value {
                metadata_text.push_str(&format!("{key}\t{value}\n"));
            }
        }

        let mut out = MAGIC.to_vec();
        out.extend((num_words as u32).to_le_bytes());
        out.extend(u32::try_from(entries.len())?.to_le_bytes());
        out.extend(default_cost.to_le_bytes());
        out.extend(u32::try_from(metadata_text.len())?.to_le_bytes());
        debug_assert_eq!(out.len(), HEADER_LEN);
        for score in 0..NUM_SCORES {
            out.extend((min_cost + cost_step * score as f32).to_le_bytes());
        }
        out.extend(metadata_text.as_bytes());
        let mut writer = BitWriter::default();
        for rank in ranks {
            writer.push(rank, rank_width(num_words));
        }
        out.extend(writer.bytes);
        out.extend(group_offsets.iter().flat_map(|offset| offset.to_le_bytes()));
        out.extend(groups);
        Ok(out)
    }

    /// 単語 ID → 内部 ID。後続語として現れるペアが多い順に振る。
    fn ranks(&self, num_words: usize) -> Vec<u32> {
        let mut counts = vec![0u32; num_words];
        for &(_, id2, _) in &self.entries {
            counts[id2 as usize] += 1;
        }
        let mut order: Vec<u32> = (0..num_words as u32).collect();
        order.sort_by_key(|&id| (std::cmp::Reverse(counts[id as usize]), id));
        let mut ranks = vec![0u32; num_words];
        for (rank, id) in order.into_iter().enumerate() {
            ranks[id as usize] = rank as u32;
        }
        ranks
    }
}

fn write_row(
    out: &mut Vec<u8>,
    row: &[(u32, u32, f32)],
    to_score: impl Fn(f32) -> u8,
) -> Result<()> {
    if row.is_empty() {
        return Ok(());
    }
    let mut first_ids = Vec::new();
    let mut offsets = Vec::new();
    let mut blocks = Vec::new();
    for block in row.chunks(BLOCK_LEN) {
        push_u24(&mut first_ids, block[0].1 as usize)?;
        if !blocks.is_empty() {
            push_u24(&mut offsets, blocks.len())?;
        }
        write_block(&mut blocks, block, &to_score);
    }
    push_len(out, row.len());
    out.extend(first_ids);
    out.extend(offsets);
    out.extend(blocks);
    Ok(())
}

fn write_block(out: &mut Vec<u8>, block: &[(u32, u32, f32)], to_score: impl Fn(f32) -> u8) {
    let scores: Vec<u8> = block.iter().map(|&(_, _, cost)| to_score(cost)).collect();
    let min_score = scores.iter().copied().min().unwrap_or(0);
    let max_score = scores.iter().copied().max().unwrap_or(0);
    // 上位 3 bit に収めるため、7 bit で足りるときも 8 bit にする
    let score_width = match bit_width((max_score - min_score) as u32) {
        7 => 8,
        width => width,
    };

    let first_id = block[0].1;
    let gaps: Vec<u32> = block[1..].iter().map(|e| e.1 - first_id - 1).collect();
    let max_gap = gaps.last().copied().unwrap_or(0);
    // lows と highs の合計が最も短くなる分け方を選ぶ
    let low_width = (0..=bit_width(max_gap))
        .min_by_key(|&width| width * gaps.len() + (max_gap >> width) as usize)
        .unwrap_or(0);

    out.push((score_width.min(7) << 5 | low_width) as u8);
    out.push(min_score);
    let mut writer = BitWriter::default();
    for score in scores {
        writer.push((score - min_score) as u32, score_width);
    }
    for gap in &gaps {
        writer.push(gap & ((1 << low_width) - 1), low_width);
    }
    let mut high = 0;
    for gap in &gaps {
        for _ in high..gap >> low_width {
            writer.push(0, 1);
        }
        writer.push(1, 1);
        high = gap >> low_width;
    }
    out.extend(writer.bytes);
}

/// LEB128 で書く
fn push_len(out: &mut Vec<u8>, mut len: usize) {
    while len >= 0x80 {
        out.push(len as u8 | 0x80);
        len >>= 7;
    }
    out.push(len as u8);
}

/// `max` を表せるビット幅
pub(crate) fn bit_width(max: u32) -> usize {
    (u32::BITS - max.leading_zeros()) as usize
}

fn push_u24(out: &mut Vec<u8>, value: usize) -> Result<()> {
    if value > U24_MAX {
        bail!("value does not fit in 24 bits: {value}");
    }
    out.extend(&(value as u32).to_le_bytes()[..3]);
    Ok(())
}

/// [`read_bits`] で読める形で、下位ビットから詰めて書く
#[derive(Default)]
pub(crate) struct BitWriter {
    pub(crate) bytes: Vec<u8>,
    /// 書いたビット数
    pub(crate) len: usize,
}

impl BitWriter {
    pub(crate) fn push(&mut self, value: u32, width: usize) {
        let shift = self.len % 8;
        let mut value = (value as u64) << shift;
        if shift > 0 && width > 0 {
            *self.bytes.last_mut().unwrap() |= value as u8;
            value >>= 8;
        }
        self.len += width;
        while self.bytes.len() < self.len.div_ceil(8) {
            self.bytes.push(value as u8);
            value >>= 8;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn build(entries: &[(i32, i32, f32)]) -> Vec<u8> {
        let mut builder = NgramTableBuilder::default();
        for &(id1, id2, cost) in entries {
            builder.add(id1, id2, cost);
        }
        builder.build(12.5, &ModelMetadata::default()).unwrap()
    }

    /// 行の長さがブロックの境界をまたぐもの、ID が離れているものを含むデータ
    fn sample() -> Vec<(i32, i32, f32)> {
        let mut entries = Vec::new();
        for (id1, len) in [(0, 1), (3, 63), (4, 64), (5, 65), (900, 128), (901, 1000)] {
            for i in 0..len {
                let id2 = (i * 7919 + id1) % 20011;
                entries.push((id1, id2, (i % 90) as f32 / 10.0 - 0.3));
            }
        }
        entries.push((7, 300_000, 1.0));
        entries.push((7, 0, 2.0));
        entries
    }

    #[test]
    fn lookup_matches_input() {
        let entries = sample();
        let table = NgramTable::from_bytes(build(&entries)).unwrap();
        assert_eq!(table.len(), entries.len());
        assert_eq!(table.default_cost(), 12.5);

        let expected: BTreeMap<(i32, i32), f32> =
            entries.iter().map(|&(a, b, cost)| ((a, b), cost)).collect();
        for (&(id1, id2), &cost) in &expected {
            let got = table.get(id1, id2).unwrap();
            assert!((got - cost).abs() < 0.02, "{id1},{id2}: {got} != {cost}");
        }
        for id1 in [0, 1, 3, 4, 5, 7, 900, 901] {
            for id2 in 0..20100 {
                assert_eq!(
                    table.get(id1, id2).is_some(),
                    expected.contains_key(&(id1, id2)),
                    "{id1},{id2}"
                );
            }
        }
    }

    #[test]
    fn iter_returns_all_entries() {
        let entries = sample();
        let table = NgramTable::from_bytes(build(&entries)).unwrap();
        let mut got: Vec<(i32, i32)> = table.iter().map(|(a, b, _)| (a, b)).collect();
        let mut expected: Vec<(i32, i32)> = entries.iter().map(|&(a, b, _)| (a, b)).collect();
        got.sort();
        expected.sort();
        assert_eq!(got, expected);
        assert!(
            table
                .iter()
                .all(|(a, b, cost)| table.get(a, b) == Some(cost))
        );
    }

    /// 後続語の密度とコストの幅を変えて、ブロックの各ビット幅の組み合わせを通す
    #[test]
    fn lookup_with_various_widths() {
        for stride in [1, 2, 3, 17, 400] {
            for num_costs in [1, 2, 5, 64, 65, 100, 256] {
                let ids: Vec<i32> = (0..150).map(|i| i * stride + i % stride.min(3)).collect();
                let mut entries: Vec<(i32, i32, f32)> = ids
                    .iter()
                    .map(|&id2| (0, id2, (id2 % num_costs) as f32))
                    .collect();
                // どの条件でも 1 段階がちょうど 1.0 になるようにする
                entries.extend([(1, ids[0], 0.0), (1, ids[1], 255.0)]);
                // 内部 ID が詰まらないように、間の単語も別の行の後続語にする
                let others = (0..150 * stride).filter(|id2| ids.binary_search(id2).is_err());
                entries.extend(others.map(|id2| (2, id2, 1.0)));
                let table = NgramTable::from_bytes(build(&entries)).unwrap();

                for &(id1, id2, cost) in &entries {
                    assert_eq!(table.get(id1, id2), Some(cost), "{stride} {num_costs}");
                }
                // 後続語の前後にある、表にない ID は見つからない
                for id2 in ids.iter().flat_map(|id| [id - 1, id + 1, id + stride / 2]) {
                    assert_eq!(table.get(0, id2).is_some(), ids.contains(&id2));
                }
                assert_eq!(table.iter().count(), entries.len());
            }
        }
    }

    #[test]
    fn unknown_word_ids() {
        let table = NgramTable::from_bytes(build(&[(1, 2, 3.0)])).unwrap();
        assert_eq!(table.get(1, 2), Some(3.0));
        for (id1, id2) in [(2, 1), (1, 3), (3, 2), (-1, 2), (1, -1), (i32::MAX, 2)] {
            assert_eq!(table.get(id1, id2), None);
        }
    }

    #[test]
    fn last_duplicate_wins() {
        let table =
            NgramTable::from_bytes(build(&[(1, 2, 3.0), (1, 3, 0.0), (1, 2, 5.0)])).unwrap();
        assert_eq!(table.len(), 2);
        assert_eq!(table.get(1, 2), Some(5.0));
    }

    #[test]
    fn empty_table() {
        let table = NgramTable::from_bytes(build(&[])).unwrap();
        assert!(table.is_empty());
        assert_eq!(table.get(0, 0), None);
        assert_eq!(table.iter().count(), 0);
    }

    #[test]
    fn metadata_roundtrip() {
        let mut builder = NgramTableBuilder::default();
        builder.add(1, 2, 3.0);
        let bytes = builder.build(0.0, &ModelMetadata::now("1.2.3")).unwrap();
        let metadata = NgramTable::from_bytes(bytes).unwrap().metadata();
        assert_eq!(metadata.akaza_data_version.as_deref(), Some("1.2.3"));
        assert!(metadata.build_timestamp.is_some());

        let metadata = NgramTable::from_bytes(build(&[(1, 2, 3.0)]))
            .unwrap()
            .metadata();
        assert!(metadata.akaza_data_version.is_none());
    }

    #[test]
    fn truncated_file_is_error() {
        let bytes = build(&[(1, 2, 3.0), (1, 5, 4.0), (6, 1, 0.5)]);
        for len in 0..bytes.len() {
            assert!(NgramTable::from_bytes(bytes[..len].to_vec()).is_err());
        }
    }

    #[test]
    fn unsupported_version_is_error() {
        let mut bytes = build(&[(1, 2, 3.0)]);
        bytes[7] = 1;
        let err = NgramTable::from_bytes(bytes).err().unwrap();
        assert!(err.to_string().contains("version"), "{err}");
    }

    /// 中身が壊れていても、誤った値や None を返すだけで panic しない
    #[test]
    fn corrupted_body_does_not_panic() {
        let bytes = build(&[(1, 2, 3.0), (1, 5, 4.0), (6, 1, 0.5)]);
        for pos in 0..bytes.len() {
            for value in [0x00, 0x7f, 0xff] {
                let mut broken = bytes.clone();
                broken[pos] = value;
                let Ok(table) = NgramTable::from_bytes(broken) else {
                    continue;
                };
                for id1 in 0..8 {
                    for id2 in 0..8 {
                        table.get(id1, id2);
                    }
                }
                table.iter().take(1000).count();
            }
        }
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

        /// 入れたペアだけが見つかり、コストは量子化の幅 (最大と最小の差の 1/255) より大きくずれない
        #[test]
        fn random_pairs_are_found(
            // 後続語が 1 行に集まるものと、ばらけるものを作る
            entries in prop::collection::btree_map(
                (0..12i32, prop_oneof![10 => 0..40i32, 10 => 0..3000i32, 1 => 0..50_000i32]),
                -3.0..15.0f32,
                0..400,
            ),
            others in prop::collection::vec((0..14i32, 0..3001i32), 0..50),
        ) {
            let list: Vec<_> = entries.iter().map(|(&(a, b), &cost)| (a, b, cost)).collect();
            let table = NgramTable::from_bytes(build(&list)).unwrap();
            prop_assert_eq!(table.len(), list.len());
            for &(a, b, cost) in &list {
                let got = table.get(a, b);
                prop_assert!(got.is_some_and(|it| (it - cost).abs() < 18.0 / 255.0),
                    "{} {}: {:?} {}", a, b, got, cost);
            }
            for (a, b) in others {
                prop_assert_eq!(table.get(a, b).is_some(), entries.contains_key(&(a, b)));
            }
            let mut found: Vec<_> = table.iter().map(|(a, b, _)| (a, b)).collect();
            found.sort();
            prop_assert!(found.iter().eq(entries.keys()));
        }
    }
}
