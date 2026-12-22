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
//! magic          [8]  "AKZNGRM\x01" (末尾の 1 バイトがバージョン)
//! num_words      u32  単語 ID の上限 + 1
//! num_entries    u32  ペアの数
//! default_cost   f32  表にないペアのコスト
//! min_cost       f32  スコア 0 のコスト
//! cost_step      f32  スコア 1 あたりのコスト
//! metadata_len   u32
//! metadata       [metadata_len]  "キー\t値\n" の繰り返し
//! ranks          u24 × num_words        単語 ID → 内部 ID
//! row_offsets    u32 × (num_words + 1)  内部 ID → rows 内の行の範囲
//! rows           行の並び
//! ```
//!
//! 内部 ID は後続語として現れる種類数の多い順に振る。よく使う語の ID が小さくなり、差分が縮む。
//!
//! 行は、後続語の内部 ID を昇順に並べて [`BLOCK_LEN`] 件ずつのブロックに分けたもの。
//!
//! ```text
//! len            u24                    後続語の数。後続語がない行は 0 バイト
//! first_ids      u24 × ブロック数        各ブロックの先頭の内部 ID
//! block_offsets  u24 × (ブロック数 - 1)  2 番目以降のブロックの位置 (先頭ブロック基準)
//! blocks:
//!   width        u8                     差分のビット幅
//!   deltas       width bit × (件数 - 1)  直前の ID との差 - 1。バイト境界まで 0 で埋める
//!   scores       u8 × 件数               コスト = min_cost + cost_step × スコア
//! ```

use std::fs::File;
use std::ops::{Deref, Range};

use anyhow::{Context, Result, bail, ensure};
use memmap2::Mmap;

use crate::lm::model_metadata::{AKAZA_DATA_VERSION_KEY, BUILD_TIMESTAMP_KEY, ModelMetadata};

const MAGIC: [u8; 8] = *b"AKZNGRM\x01";
const HEADER_LEN: usize = 32;
const BLOCK_LEN: usize = 64;
const U24_MAX: usize = 0xff_ffff;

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
    min_cost: f32,
    cost_step: f32,
    metadata: Range<usize>,
    ranks: Range<usize>,
    row_offsets: Range<usize>,
    rows: Range<usize>,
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
        let min_cost = f32::from_bits(u32_at(20));
        let cost_step = f32::from_bits(u32_at(24));
        ensure!(num_words <= U24_MAX + 1, "too many words: {num_words}");

        let metadata = HEADER_LEN..HEADER_LEN + u32_at(28) as usize;
        let ranks = metadata.end..metadata.end + 3 * num_words;
        let row_offsets = ranks.end..ranks.end + 4 * (num_words + 1);
        ensure!(row_offsets.end <= bytes.len(), "file is truncated");
        let rows = row_offsets.end..bytes.len();
        ensure!(
            u32_at(row_offsets.end - 4) as usize == rows.len(),
            "file is truncated"
        );

        Ok(NgramTable {
            bytes,
            num_words,
            num_entries,
            default_cost,
            min_cost,
            cost_step,
            metadata,
            ranks,
            row_offsets,
            rows,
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
        Some(self.cost(*block.scores.get(index)?))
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
                    entries.extend(block.ids().zip(block.scores).filter_map(|(rank, &score)| {
                        let word_id2 = *word_ids.get(rank as usize)?;
                        Some((word_ids[next_rank], word_id2, self.cost(score)))
                    }));
                }
                next_rank += 1;
            }
            entries.pop()
        })
    }

    #[inline]
    fn cost(&self, score: u8) -> f32 {
        self.min_cost + self.cost_step * score as f32
    }

    #[inline]
    fn rank(&self, word_id: i32) -> Option<u32> {
        let word_id = usize::try_from(word_id).ok()?;
        if word_id >= self.num_words {
            return None;
        }
        read_u24(&self.bytes[self.ranks.clone()], 3 * word_id)
    }

    #[inline]
    fn row(&self, rank: u32) -> Option<Row<'_>> {
        let offsets = &self.bytes[self.row_offsets.clone()];
        let pos = 4 * rank as usize;
        let start = u32::from_le_bytes(offsets.get(pos..pos + 4)?.try_into().ok()?) as usize;
        let end = u32::from_le_bytes(offsets.get(pos + 4..pos + 8)?.try_into().ok()?) as usize;
        let bytes = self.bytes[self.rows.clone()].get(start..end)?;
        // 後続語がない行は 0 バイトなので、ここで None になる
        let len = read_u24(bytes, 0)? as usize;
        Some(Row { bytes, len })
    }
}

/// 1 つの前単語に対する後続語の並び
struct Row<'a> {
    bytes: &'a [u8],
    len: usize,
}

impl<'a> Row<'a> {
    #[inline]
    fn num_blocks(&self) -> usize {
        self.len.div_ceil(BLOCK_LEN)
    }

    #[inline]
    fn first_id(&self, block_index: usize) -> Option<u32> {
        read_u24(self.bytes, 3 + 3 * block_index)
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
        let offsets = 3 + 3 * num_blocks;
        let blocks = offsets + 3 * (num_blocks - 1);
        let start = match block_index {
            0 => 0,
            _ => read_u24(self.bytes, offsets + 3 * (block_index - 1))? as usize,
        };
        let len = (self.len - block_index * BLOCK_LEN).min(BLOCK_LEN);

        let (&width, bytes) = self.bytes.get(blocks + start..)?.split_first()?;
        let deltas_len = ((len - 1) * width as usize).div_ceil(8);
        Some(Block {
            first_id: self.first_id(block_index)?,
            width: width as usize,
            len,
            deltas: bytes,
            scores: bytes.get(deltas_len..deltas_len + len)?,
        })
    }
}

struct Block<'a> {
    first_id: u32,
    width: usize,
    len: usize,
    /// 差分の先頭から行末まで。1 回で 8 バイト読むため、あえて差分の終わりで切らない
    deltas: &'a [u8],
    scores: &'a [u8],
}

impl Block<'_> {
    #[inline]
    fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        let mut id = self.first_id;
        (0..self.len).map(move |index| {
            if index > 0 {
                id = id
                    .wrapping_add(read_bits(self.deltas, (index - 1) * self.width, self.width))
                    .wrapping_add(1);
            }
            id
        })
    }

    #[inline]
    fn position(&self, target: u32) -> Option<usize> {
        self.ids()
            .enumerate()
            .find(|&(_, id)| id >= target)
            .filter(|&(_, id)| id == target)
            .map(|(index, _)| index)
    }
}

#[inline]
fn read_u24(bytes: &[u8], pos: usize) -> Option<u32> {
    let b = bytes.get(pos..pos + 3)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], 0]))
}

/// bit_pos から width (24 以下) ビットを読む。範囲外は 0 とみなす。
#[inline]
pub(crate) fn read_bits(bytes: &[u8], bit_pos: usize, width: usize) -> u32 {
    let rest = bytes.get(bit_pos / 8..).unwrap_or(&[]);
    let word = match rest.first_chunk::<8>() {
        Some(chunk) => u64::from_le_bytes(*chunk),
        None => {
            let mut chunk = [0; 8];
            chunk[..rest.len()].copy_from_slice(rest);
            u64::from_le_bytes(chunk)
        }
    };
    ((word >> (bit_pos % 8)) & ((1 << (width & 31)) - 1)) as u32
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

        let mut rows = Vec::new();
        let mut row_offsets = vec![0u32];
        let mut rest = &entries[..];
        for rank in 0..num_words as u32 {
            let (row, next) = rest.split_at(rest.partition_point(|e| e.0 == rank));
            rest = next;
            write_row(&mut rows, row, to_score)?;
            row_offsets.push(u32::try_from(rows.len()).context("n-gram table is too large")?);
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
        out.extend(min_cost.to_le_bytes());
        out.extend(cost_step.to_le_bytes());
        out.extend(u32::try_from(metadata_text.len())?.to_le_bytes());
        debug_assert_eq!(out.len(), HEADER_LEN);
        out.extend(metadata_text.as_bytes());
        for rank in ranks {
            push_u24(&mut out, rank as usize)?;
        }
        out.extend(row_offsets.iter().flat_map(|offset| offset.to_le_bytes()));
        out.extend(rows);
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
        let deltas: Vec<u32> = block.windows(2).map(|w| w[1].1 - w[0].1 - 1).collect();
        let max_delta = deltas.iter().copied().max().unwrap_or(0);
        let width = (u32::BITS - max_delta.leading_zeros()) as usize;
        blocks.push(width as u8);
        push_bits(&mut blocks, &deltas, width);
        blocks.extend(block.iter().map(|&(_, _, cost)| to_score(cost)));
    }
    push_u24(out, row.len())?;
    out.extend(first_ids);
    out.extend(offsets);
    out.extend(blocks);
    Ok(())
}

fn push_u24(out: &mut Vec<u8>, value: usize) -> Result<()> {
    if value > U24_MAX {
        bail!("value does not fit in 24 bits: {value}");
    }
    out.extend(&(value as u32).to_le_bytes()[..3]);
    Ok(())
}

fn push_bits(out: &mut Vec<u8>, values: &[u32], width: usize) {
    let mut buffer = 0u64;
    let mut filled = 0;
    for &value in values {
        buffer |= (value as u64) << filled;
        filled += width;
        while filled >= 8 {
            out.push(buffer as u8);
            buffer >>= 8;
            filled -= 8;
        }
    }
    if filled > 0 {
        out.push(buffer as u8);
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
        bytes[7] = 2;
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
}
