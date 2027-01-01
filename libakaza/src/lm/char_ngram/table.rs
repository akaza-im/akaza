//! 文字 n-gram の表。作成と読み取り
//!
//! n-gram は「最後の文字、その 1 つ前の文字、…」の順にたどる木で持つ。長さ k の段の i 番目の n-gram には、
//! 次の 4 つがある。
//!
//! - **文字**: 親にない一番古い文字。文字の番号ではなく「最後の文字を除いた文脈に続く (さらに古い) 文字の一覧の
//!   中で何番目か」で表す。ある n-gram があれば、最後の文字を除いた短い n-gram も必ずあるので、いつでも
//!   表せる。前の文字を採点したときに求まっている番号なので、採点での余分な検索は要らない。同じ親の中では昇順なので、
//!   差を Rice 符号で詰める。[`BLOCK`] 件ごとに、位置と最初の番号を持つ
//! - **形**: 親ごとに、子の数だけの 0 と、終わりの 1。1 の数の累計を別に持つ
//! - **確率**: 代表値の番号
//! - **backoff**: 0 かどうかの 1 ビットと、0 でないものだけの代表値の番号
//!
//! 数値はすべてリトルエンディアン。各部分は 8 バイト境界から始まる。

use anyhow::{Context, ensure};

use super::arpa::{Arpa, Level, MAX_ORDER};
use super::bits::{BitWriter, read_bits, read_f32, read_u16, read_u32, read_u64, read_unary};
use super::quantize::quantize;

const MAGIC: &[u8; 8] = b"akzclm01";
/// 差で詰める文字の、ひとまとまりの件数
const BLOCK: usize = 64;
const BLOCK_ENTRY: usize = 6;
/// ブロックの位置に使うビット数。残りの 4 ビットは Rice 符号のパラメータ
const POS_BITS: u32 = 28;
/// 1 の数の累計を持つ間隔 (u64 の数)
const RANK_WORDS: usize = 8;
/// 何番目ごとの 1 の場所を持つか
const SELECT_STEP: usize = 1024;

const SECTIONS: usize = 10;
const HEADER: usize = 40;

pub struct Options {
    pub prob_bits: u32,
    pub backoff_bits: u32,
}

/// ARPA から表を作る。同じ入力と設定からは、いつも同じバイト列になる
pub fn build(arpa: &Arpa, options: &Options) -> anyhow::Result<Vec<u8>> {
    for bits in [options.prob_bits, options.backoff_bits] {
        ensure!((1..=8).contains(&bits), "ビット数は 1 から 8 まで: {bits}");
    }
    let special = |w: &str| arpa.id(w).with_context(|| format!("{w} がありません"));
    let special = [special("<s>")?, special("</s>")?, special("<unk>")?];
    let (levels, new_id) = sort_by_frequency(&arpa.levels);

    let mut chars: Vec<(u32, u32)> = Vec::new();
    for (old, w) in arpa.vocab.iter().enumerate() {
        let mut cs = w.chars();
        if let (Some(c), None) = (cs.next(), cs.next()) {
            chars.push((c as u32, new_id[old]));
        }
    }
    chars.sort_unstable();

    let mut out = MAGIC.to_vec();
    for x in [
        levels.len() as u32,
        levels[0].len() as u32,
        new_id[special[0] as usize],
        new_id[special[1] as usize],
        new_id[special[2] as usize],
        chars.len() as u32,
        options.prob_bits,
        options.backoff_bits,
    ] {
        out.extend(x.to_le_bytes());
    }
    out.extend(chars.iter().flat_map(|c| c.0.to_le_bytes()));
    out.extend(chars.iter().flat_map(|c| (c.1 as u16).to_le_bytes()));
    pad(&mut out);
    out.extend(levels[0].probs.iter().flat_map(|p| p.to_le_bytes()));
    out.extend(levels[0].backoffs.iter().flat_map(|b| b.to_le_bytes()));

    // 1 つ上の段の n-gram ごとの、最後の文字を除いた n-gram の場所
    let mut contexts: Vec<u32> = Vec::new();
    for k in 1..levels.len() {
        let (parent, level) = (&levels[k - 1], &levels[k]);
        let (ranks, next_contexts) = context_ranks(&levels, k, &contexts)?;
        contexts = next_contexts;

        let (blocks, chars) = encode_chars(parent, &ranks)?;
        let (rank_index, shape) = encode_shape(parent);
        let (prob_table, probs) = quantize(&level.probs, options.prob_bits);
        let is_last = k + 1 == levels.len();
        let (flag_index, flags, backoff_table, backoffs) = if is_last {
            Default::default()
        } else {
            encode_backoffs(&level.backoffs, options.backoff_bits)
        };
        let sections: [Vec<u8>; SECTIONS] = [
            blocks,
            chars,
            rank_index,
            shape,
            prob_table.iter().flat_map(|x| x.to_le_bytes()).collect(),
            pack(&probs, options.prob_bits),
            flag_index,
            flags,
            backoff_table,
            backoffs,
        ];
        pad(&mut out);
        out.extend((level.len() as u32).to_le_bytes());
        for s in &sections {
            out.extend(u32::try_from(s.len())?.to_le_bytes());
        }
        for s in sections {
            pad(&mut out);
            out.extend(s);
        }
    }
    Ok(out)
}

fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(8), 0);
}

fn pack(codes: &[u8], bits: u32) -> Vec<u8> {
    let mut w = BitWriter::default();
    for &c in codes {
        w.put(c as u64, bits);
    }
    w.into_bytes()
}

/// 2-gram の文脈としてよく出る文字ほど小さい番号にして、木を並べ直す。差が小さくなり、短く詰められる。
/// 戻り値の 2 つ目は、元の番号から新しい番号への対応
fn sort_by_frequency(levels: &[Level]) -> (Vec<Level>, Vec<u32>) {
    let n = levels[0].len();
    let mut freq = vec![0u32; n];
    for &c in &levels[1].chars {
        freq[c as usize] += 1;
    }
    let mut order: Vec<u32> = (0..n as u32).collect();
    order.sort_by_key(|&c| std::cmp::Reverse(freq[c as usize]));
    let mut new_id = vec![0u32; n];
    for (new, &old) in order.iter().enumerate() {
        new_id[old as usize] = new as u32;
    }

    let mut out = Vec::with_capacity(levels.len());
    for (k, level) in levels.iter().enumerate() {
        let next = levels.get(k + 1);
        let mut sorted = Level::default();
        let mut next_order = Vec::with_capacity(next.map_or(0, |l| l.len()));
        for &i in &order {
            let i = i as usize;
            sorted.chars.push(new_id[level.chars[i] as usize]);
            sorted.probs.push(level.probs[i]);
            sorted.backoffs.push(level.backoffs[i]);
            if let Some(next) = next {
                sorted.children.push(next_order.len() as u32);
                let start = next_order.len();
                next_order.extend(level.children[i]..level.children[i + 1]);
                next_order[start..]
                    .sort_unstable_by_key(|&j| new_id[next.chars[j as usize] as usize]);
            }
        }
        if next.is_some() {
            sorted.children.push(next_order.len() as u32);
        }
        out.push(sorted);
        order = next_order;
    }
    (out, new_id)
}

/// 段 `k` の各 n-gram について、一番古い文字が「最後の文字を除いた文脈」の子の何番目かと、
/// 最後の文字を除いた n-gram が段 `k - 1` のどこにあるかを求める
fn context_ranks(
    levels: &[Level],
    k: usize,
    parent_contexts: &[u32],
) -> anyhow::Result<(Vec<u32>, Vec<u32>)> {
    let level = &levels[k];
    if k == 1 {
        return Ok((level.chars.clone(), level.chars.clone()));
    }
    let parents = &levels[k - 1];
    let mut ranks = Vec::with_capacity(level.len());
    let mut contexts = Vec::with_capacity(level.len());
    for (range, &ctx) in parents.children.windows(2).zip(parent_contexts) {
        let siblings = &levels[k - 2].children[ctx as usize..ctx as usize + 2];
        let (from, to) = (siblings[0] as usize, siblings[1] as usize);
        for &c in &level.chars[range[0] as usize..range[1] as usize] {
            let rank = parents.chars[from..to]
                .binary_search(&c)
                .ok()
                .context("最後の文字を除いた n-gram がありません")?;
            ranks.push(rank as u32);
            contexts.push((from + rank) as u32);
        }
    }
    Ok((ranks, contexts))
}

fn encode_chars(parent: &Level, ranks: &[u32]) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
    let mut gaps = Vec::with_capacity(ranks.len());
    for range in parent.children.windows(2) {
        let mut next = 0;
        for &r in &ranks[range[0] as usize..range[1] as usize] {
            gaps.push(r - next);
            next = r + 1;
        }
    }
    let mut index = Vec::new();
    let mut w = BitWriter::default();
    for (block_ranks, block_gaps) in ranks.chunks(BLOCK).zip(gaps.chunks(BLOCK)) {
        // 最初の 1 件は索引に番号そのものを持つ
        let gaps = &block_gaps[1..];
        let size = |r: u32| gaps.iter().map(|g| (g >> r) + 1 + r).sum::<u32>();
        let rice = (0..16).min_by_key(|&r| size(r)).unwrap();
        ensure!(w.len() < 1 << POS_BITS, "n-gram が多すぎます");
        index.extend((w.len() as u32 | rice << POS_BITS).to_le_bytes());
        index.extend((block_ranks[0] as u16).to_le_bytes());
        for &g in gaps {
            w.put_unary(g >> rice);
            w.put(g as u64 & ((1 << rice) - 1), rice);
        }
    }
    Ok((index, w.into_bytes()))
}

fn encode_shape(parent: &Level) -> (Vec<u8>, Vec<u8>) {
    let mut w = BitWriter::default();
    for range in parent.children.windows(2) {
        w.put_unary(range[1] - range[0]);
    }
    // hints[j] は、j * SELECT_STEP 番目の 1 があるまとまり
    let mut hints: Vec<u32> = Vec::new();
    let mut ranks: Vec<u32> = Vec::new();
    let mut ones = 0;
    for (i, word) in w.words().iter().enumerate() {
        if i % RANK_WORDS == 0 {
            ranks.push(ones);
        }
        ones += word.count_ones();
        while hints.len() * SELECT_STEP < ones as usize {
            hints.push((i / RANK_WORDS) as u32);
        }
    }
    hints.resize(hints_len(parent.len()), ranks.len() as u32 - 1);
    let index = hints
        .iter()
        .chain(&ranks)
        .flat_map(|x| x.to_le_bytes())
        .collect();
    (index, w.into_bytes())
}

fn hints_len(parents: usize) -> usize {
    parents / SELECT_STEP + 2
}

fn encode_backoffs(backoffs: &[f32], bits: u32) -> (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>) {
    let nonzero: Vec<f32> = backoffs.iter().copied().filter(|&b| b != 0.0).collect();
    let (table, codes) = quantize(&nonzero, bits);
    let mut index = Vec::new();
    let mut flags = BitWriter::default();
    let mut count = 0u32;
    for (i, &b) in backoffs.iter().enumerate() {
        if i % (RANK_WORDS * 64) == 0 {
            index.extend(count.to_le_bytes());
        }
        flags.put((b != 0.0) as u64, 1);
        count += (b != 0.0) as u32;
    }
    let table = table.iter().flat_map(|x| x.to_le_bytes()).collect();
    (index, flags.into_bytes(), table, pack(&codes, bits))
}

struct LevelView {
    /// 1 つ上の段の n-gram の数
    parents: usize,
    len: usize,
    sections: [usize; SECTIONS],
}

/// 表を読んで採点する
pub struct CharNgram<D> {
    data: D,
    chars_at: usize,
    chars_len: usize,
    probs_at: usize,
    backoffs_at: usize,
    levels: Vec<LevelView>,
    bos: u32,
    eos: u32,
    unk: u32,
    prob_bits: u32,
    backoff_bits: u32,
}

/// 直前までの文字。次の文字の採点に使う
#[derive(Clone, Copy, Default)]
pub struct State {
    /// `ranks[j]` は、直前の j + 1 文字が表の中で「子の何番目か」
    ranks: [u32; MAX_ORDER],
    backoffs: [f32; MAX_ORDER],
    /// 直前の何文字までが表にあるか
    len: usize,
}

impl<D: AsRef<[u8]>> CharNgram<D> {
    /// 表を開く。
    ///
    /// 途中で切れたファイルはエラーになる。中身だけが壊れたファイルは開けることがあり、そのときは
    /// 採点の値がおかしくなる。落ちたり止まらなくなったりはしない
    pub fn open(data: D) -> anyhow::Result<Self> {
        let d = data.as_ref();
        ensure!(
            d.len() >= HEADER && d.starts_with(MAGIC),
            "文字 n-gram の表ではありません"
        );
        let header = |i: usize| read_u32(d, 8 + 4 * i);
        let (order, vocab, chars_len) =
            (header(0) as usize, header(1) as usize, header(5) as usize);
        ensure!(
            (2..=MAX_ORDER).contains(&order),
            "長さ {order} は読めません"
        );
        let (prob_bits, backoff_bits) = (header(6), header(7));
        ensure!(
            [prob_bits, backoff_bits]
                .iter()
                .all(|bits| (1..=8).contains(bits)),
            "代表値の番号のビット数が正しくありません"
        );
        let probs_at = (HEADER + 6 * chars_len).next_multiple_of(8);
        let backoffs_at = probs_at + 4 * vocab;
        let mut at = backoffs_at + 4 * vocab;
        let mut parents = vocab;
        let mut levels = Vec::new();
        for _ in 1..order {
            at = at.next_multiple_of(8);
            ensure!(at + 4 * (1 + SECTIONS) <= d.len(), "表が途中で切れています");
            let len = read_u32(d, at) as usize;
            let mut end = at + 4 * (1 + SECTIONS);
            let mut sections = [0; SECTIONS];
            for (i, s) in sections.iter_mut().enumerate() {
                *s = end.next_multiple_of(8);
                end = *s + read_u32(d, at + 4 * (i + 1)) as usize;
            }
            ensure!(end <= d.len(), "表が途中で切れています");
            levels.push(LevelView {
                parents,
                len,
                sections,
            });
            parents = len;
            at = end;
        }
        Ok(CharNgram {
            chars_at: HEADER,
            chars_len,
            probs_at,
            backoffs_at,
            levels,
            bos: header(2),
            eos: header(3),
            unk: header(4),
            prob_bits,
            backoff_bits,
            data,
        })
    }

    /// 長さごとの n-gram の数
    pub fn counts(&self) -> Vec<usize> {
        let first = self.levels[0].parents;
        std::iter::once(first)
            .chain(self.levels.iter().map(|l| l.len))
            .collect()
    }

    /// 文字の番号。表になければ None
    pub fn char_id(&self, c: char) -> Option<u32> {
        let d = self.data.as_ref();
        let i = lower_bound(0, self.chars_len, |i| {
            read_u32(d, self.chars_at + 4 * i) < c as u32
        });
        (i < self.chars_len && read_u32(d, self.chars_at + 4 * i) == c as u32)
            .then(|| read_u16(d, self.chars_at + 4 * self.chars_len + 2 * i) as u32)
    }

    /// 文頭の状態
    pub fn begin(&self) -> State {
        let mut s = State {
            len: 1,
            ..State::default()
        };
        s.ranks[0] = self.bos;
        s.backoffs[0] = read_f32(self.data.as_ref(), self.backoffs_at + 4 * self.bos as usize);
        s
    }

    /// 次の文字の確率 (log10) を返し、状態を進める。表にない文字は `None` を渡す
    pub fn step(&self, state: &mut State, id: Option<u32>) -> f32 {
        self.step_id(state, id.unwrap_or(self.unk))
    }

    /// ここで文が終わる確率 (log10)
    pub fn end(&self, state: &State) -> f32 {
        self.step_id(&mut state.clone(), self.eos)
    }

    fn step_id(&self, state: &mut State, id: u32) -> f32 {
        let d = self.data.as_ref();
        let mut next = State::default();
        next.ranks[0] = id;
        next.backoffs[0] = read_f32(d, self.backoffs_at + 4 * id as usize);
        let mut prob = read_f32(d, self.probs_at + 4 * id as usize);

        // 文脈を 1 文字ずつ伸ばし、表にある一番長い n-gram を探す
        let mut node = id as usize;
        let mut matched = 0;
        let mut found = None;
        for (k, level) in self.levels.iter().enumerate().take(state.len) {
            let (from, to) = self.children(level, node);
            let Some(i) = self.find(level, from, to, state.ranks[k]) else {
                break;
            };
            matched = k + 1;
            found = Some((level, i));
            if matched < self.levels.len() {
                next.ranks[matched] = (i - from) as u32;
                next.backoffs[matched] = self.backoff(level, i);
            }
            node = i;
        }
        if let Some((level, i)) = found {
            let code = read_bits(
                d,
                level.sections[5],
                i * self.prob_bits as usize,
                self.prob_bits,
            );
            prob = read_f32(d, level.sections[4] + 4 * code as usize);
        }
        // 使えなかった長い文脈の分の backoff
        prob += state.backoffs[matched..state.len].iter().sum::<f32>();
        next.len = (matched + 1).min(self.levels.len());
        *state = next;
        prob
    }

    /// 親 `p` の子の範囲
    fn children(&self, level: &LevelView, p: usize) -> (usize, usize) {
        let d = self.data.as_ref();
        let start = if p == 0 {
            0
        } else {
            self.select(level, p - 1) + 1
        };
        // 子が少ないことが多いので、まず近くを探す
        let near = read_u64(d, level.sections[3] + start / 8) >> (start % 8);
        let end = if near != 0 {
            start + near.trailing_zeros() as usize
        } else {
            self.select(level, p)
        };
        // 壊れた表では、p 番目の 1 が p より前にあることになる場合がある
        (start.saturating_sub(p), end.saturating_sub(p))
    }

    /// 形のビット列で、`n` 番目 (0 始まり) の 1 の場所
    fn select(&self, level: &LevelView, n: usize) -> usize {
        let d = self.data.as_ref();
        let hint = level.sections[2] + 4 * (n / SELECT_STEP);
        let ranks = level.sections[2] + 4 * hints_len(level.parents);
        let (from, to) = (read_u32(d, hint) as usize, read_u32(d, hint + 4) as usize);
        let group = lower_bound(from + 1, to + 1, |i| {
            read_u32(d, ranks + 4 * i) as usize <= n
        }) - 1;
        let mut rest = n.saturating_sub(read_u32(d, ranks + 4 * group) as usize);
        let mut word = group * RANK_WORDS;
        while word < (group + 1) * RANK_WORDS {
            let mut w = read_u64(d, level.sections[3] + 8 * word);
            let ones = w.count_ones() as usize;
            if rest < ones {
                for _ in 0..rest {
                    w &= w - 1;
                }
                return word * 64 + w.trailing_zeros() as usize;
            }
            rest -= ones;
            word += 1;
        }
        // 壊れた表で、1 が足りないとき。先まで探すと、変換が終わらないほど遅くなる
        word * 64
    }

    /// `from..to` の子から、番号が `rank` のものを探す
    fn find(&self, level: &LevelView, from: usize, to: usize, rank: u32) -> Option<usize> {
        if from >= to {
            return None;
        }
        let d = self.data.as_ref();
        let index = |b: usize| level.sections[0] + BLOCK_ENTRY * b;
        let block = lower_bound(from / BLOCK + 1, (to - 1) / BLOCK + 1, |b| {
            read_u16(d, index(b) + 4) as u32 <= rank
        }) - 1;
        let head = read_u32(d, index(block));
        let rice = head >> POS_BITS;
        let mut bit = (head & ((1 << POS_BITS) - 1)) as usize;
        let mut next_gap = || {
            let high = read_unary(d, level.sections[1], &mut bit);
            let low = read_bits(d, level.sections[1], bit, rice);
            bit += rice as usize;
            high << rice | low
        };

        let mut i = block * BLOCK;
        let mut value = read_u16(d, index(block) + 4) as u32;
        while i < from {
            // 前の親の子は読み飛ばす。親の最初の子の差は、番号そのもの
            value = next_gap();
            i += 1;
        }
        let end = to.min((block + 1) * BLOCK);
        loop {
            if value >= rank {
                return (value == rank).then_some(i);
            }
            i += 1;
            if i == end {
                return None;
            }
            value = value.wrapping_add(next_gap()).wrapping_add(1);
        }
    }

    fn backoff(&self, level: &LevelView, i: usize) -> f32 {
        let d = self.data.as_ref();
        let flags = |w: usize| read_u64(d, level.sections[7] + 8 * w);
        let (word, bit) = (i / 64, i % 64);
        if flags(word) >> bit & 1 == 0 {
            return 0.0;
        }
        let group = word / RANK_WORDS;
        let mut n = read_u32(d, level.sections[6] + 4 * group);
        for w in group * RANK_WORDS..word {
            n = n.wrapping_add(flags(w).count_ones());
        }
        n = n.wrapping_add((flags(word) & ((1 << bit) - 1)).count_ones());
        let code = read_bits(
            d,
            level.sections[9],
            n as usize * self.backoff_bits as usize,
            self.backoff_bits,
        );
        read_f32(d, level.sections[8] + 4 * code as usize)
    }
}

/// `from..to` で、`less` が最初に偽になる場所。`less` は途中で 1 回だけ真から偽に変わること
fn lower_bound(mut from: usize, mut to: usize, less: impl Fn(usize) -> bool) -> usize {
    while from < to {
        let mid = from.midpoint(to);
        if less(mid) {
            from = mid + 1;
        } else {
            to = mid;
        }
    }
    from
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fmt::Write;

    use super::*;

    const CHARS: &str = "あいうえおかきくけこ";

    /// 決まった手順で作る、欠けのある 4-gram の ARPA。確率の値は適当だが、backoff の計算は確かめられる
    fn sample() -> String {
        let mut seed = 1u32;
        let mut random = |n: u32| {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            (seed >> 16) % n
        };
        let mut words: Vec<String> = ["<unk>", "<s>", "</s>"].map(String::from).to_vec();
        words.extend(CHARS.chars().map(String::from));
        let mut levels: Vec<Vec<Vec<String>>> =
            vec![words.iter().map(|w| vec![w.clone()]).collect()];
        for k in 1..4 {
            let prev = &levels[k - 1];
            let mut level = Vec::new();
            for a in prev {
                for b in prev {
                    // 前後の短い n-gram が両方あるものだけを、ときどき間引いて足す
                    if a[1..] == b[..k - 1] && a[0] != "</s>" && b[k - 1] != "<s>" && random(3) > 0
                    {
                        level.push(a.iter().chain(&b[k - 1..]).cloned().collect());
                    }
                }
            }
            levels.push(level);
        }
        let mut s = "\\data\\\n".to_string();
        for (k, level) in levels.iter().enumerate() {
            writeln!(s, "ngram {}={}", k + 1, level.len()).unwrap();
        }
        for (k, level) in levels.iter().enumerate() {
            writeln!(s, "\n\\{}-grams:", k + 1).unwrap();
            for g in level {
                write!(s, "-{}\t{}", random(16) as f32 / 4.0, g.join(" ")).unwrap();
                if k < 3 {
                    write!(s, "\t-{}", random(8) as f32 / 8.0).unwrap();
                }
                s.push('\n');
            }
        }
        s + "\n\\end\\\n"
    }

    /// 定義どおりの計算。一番長い n-gram を使い、なければ backoff を足して文脈を縮める
    fn naive(grams: &HashMap<String, (f32, f32)>, context: &[String], word: &str) -> f32 {
        let key = [context, &[word.to_string()]].concat().join(" ");
        if let Some(g) = grams.get(&key) {
            return g.0;
        }
        let backoff = grams.get(&context.join(" ")).map_or(0.0, |g| g.1);
        backoff + naive(grams, &context[1..], word)
    }

    #[test]
    fn matches_definition() {
        let text = sample();
        let grams: HashMap<String, (f32, f32)> = text
            .lines()
            .filter(|l| l.contains('\t'))
            .map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                let backoff = f.get(2).map_or(0.0, |b| b.parse().unwrap());
                (f[1].to_string(), (f[0].parse().unwrap(), backoff))
            })
            .collect();
        let arpa = Arpa::read(text.as_bytes()).unwrap();
        let options = Options {
            prob_bits: 5,
            backoff_bits: 3,
        };
        let data = build(&arpa, &options).unwrap();
        assert_eq!(data, build(&arpa, &options).unwrap());
        let table = CharNgram::open(&data).unwrap();
        assert!(table.counts()[3] > 1000, "{:?}", table.counts());

        let chars: Vec<char> = CHARS.chars().chain(['漢']).collect();
        for seed in 0..500usize {
            let mut context = vec!["<s>".to_string()];
            let mut state = table.begin();
            for i in 0..12 {
                let c = chars[(seed * 7919 + i * i * 31 + seed / 11 * i) % chars.len()];
                let id = table.char_id(c);
                assert_eq!(id.is_none(), c == '漢');
                let word = id.map_or("<unk>".to_string(), |_| c.to_string());
                let eos = naive(&grams, &context, "</s>");
                assert!((table.end(&state) - eos).abs() < 1e-4);
                let expected = naive(&grams, &context, &word);
                assert!((table.step(&mut state, id) - expected).abs() < 1e-4);
                context.push(word);
                if context.len() > 3 {
                    context.remove(0);
                }
            }
        }
    }

    #[test]
    fn rejects_other_files() {
        assert!(CharNgram::open(b"something else".as_slice()).is_err());
        let arpa = Arpa::read(sample().as_bytes()).unwrap();
        let options = Options {
            prob_bits: 8,
            backoff_bits: 8,
        };
        let data = build(&arpa, &options).unwrap();
        assert!(CharNgram::open(&data[..data.len() / 2]).is_err());
    }
}
