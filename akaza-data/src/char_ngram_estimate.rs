//! 文字 n-gram を数えて、確率を計算する。
//!
//! 補正 Kneser-Ney 平滑化を使う。計算の式は Heafield ほか "Scalable Modified Kneser-Ney Language Model
//! Estimation" (ACL 2013) による。設計は `docs/adr/0025-estimate-char-ngram-in-rust.md` を参照。
//!
//! 1 文字を 16 ビットの番号にして、文章全体をメモリに置く。n-gram は、キーで組に分け、組ごとに
//! 文章を読み直して集め、並べ替えて数える。一時ファイルは使わない。

use std::io::{BufRead, Write};

use anyhow::{Context, bail, ensure};
use rayon::prelude::*;
use rustc_hash::FxHashMap;

/// n-gram を 16 ビットずつ `u64` に詰めるので、4 文字まで
const MAX_ORDER: usize = 4;
const ID_BITS: usize = 16;
const BOS: u16 = 1;
const EOS: u16 = 2;
/// 番号 0 は、前に文字がないことを表すのに使う
const SPECIAL: [&str; 3] = ["", "<s>", "</s>"];
/// 1 つの組で一度に並べ替えるキーの数の目安
const PART_LEN: usize = 1 << 25;

/// 番号に直した文章。文ごとに `<s>` と `</s>` で挟む
struct Corpus {
    ids: Vec<u16>,
    chars: Vec<char>,
}

impl Corpus {
    /// 1 行に 1 文、文字を空白で区切った文章を読む
    fn read(mut src: impl BufRead) -> anyhow::Result<Self> {
        let mut ids = Vec::new();
        let mut chars = Vec::new();
        let mut known = FxHashMap::default();
        let mut line = String::new();
        while src.read_line(&mut line)? > 0 {
            ids.push(BOS);
            for word in line.split_ascii_whitespace() {
                let mut it = word.chars();
                let (Some(c), None) = (it.next(), it.next()) else {
                    bail!("1 文字ずつ空白で区切られていません: {word}");
                };
                let next = SPECIAL.len() + chars.len();
                let id = *known.entry(c).or_insert(next);
                if id == next {
                    chars.push(c);
                }
                ids.push(u16::try_from(id).context("文字の種類が多すぎます")?);
            }
            ids.push(EOS);
            line.clear();
        }
        ensure!(!ids.is_empty(), "文章が空です");
        ensure!(u32::try_from(ids.len()).is_ok(), "文章が長すぎます");
        Ok(Corpus { ids, chars })
    }

    fn word(&self, id: u16) -> String {
        match SPECIAL.get(id as usize) {
            Some(it) => it.to_string(),
            None => self.chars[id as usize - SPECIAL.len()].to_string(),
        }
    }

    /// 長さ `n` のすべての n-gram と、その前の文字を渡す。`<s>` で始まるものは、前の文字が 0 になる
    fn for_each_gram(&self, n: usize, mut f: impl FnMut(u64, u16)) {
        let mask = u64::MAX >> (64 - ID_BITS * n);
        let (mut key, mut prev_key, mut len) = (0u64, 0u64, 0);
        for &id in &self.ids {
            if id == BOS {
                (key, len) = (0, 0);
            }
            if len >= n {
                prev_key = key >> (ID_BITS * (n - 1));
            }
            key = (key << ID_BITS) | id as u64;
            len += 1;
            // `<s>` だけの 1-gram は、文字として出てくることがないので数えない
            if len >= n && !(n == 1 && id == BOS) {
                let prev = if len > n { prev_key as u16 } else { 0 };
                f(key & mask, prev);
            }
        }
    }
}

/// 残した n-gram。`count` は、一番長い段と `<s>` で始まるものでは出た回数、ほかでは前に来る文字の種類の数
struct Gram {
    key: u64,
    count: u32,
}

/// 同じ文脈に続く文字をまとめたもの
#[derive(Default, Clone, Copy)]
struct Continuations {
    total: u64,
    /// `count` が 1、2、3 以上の、残した n-gram の数
    kept: [u64; 3],
    /// 捨てた n-gram の `count` の和
    pruned: u64,
}

impl Continuations {
    fn add(&mut self, other: &Self) {
        self.total += other.total;
        self.pruned += other.pruned;
        for (a, b) in self.kept.iter_mut().zip(other.kept) {
            *a += b;
        }
    }
}

/// 1 つの長さの n-gram を数えた結果
#[derive(Default)]
struct Counts {
    /// キーの昇順
    grams: Vec<Gram>,
    /// 1 つ短い段で残した n-gram ごとの、続く文字のまとめ
    continuations: FxHashMap<u64, Continuations>,
    /// `count` が 1 から 4 の n-gram の数。捨てたものも含む
    count_of_counts: [u64; 4],
}

fn hash(key: u64) -> u64 {
    key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32
}

/// 長さ `n` の n-gram を数える。出た回数が `threshold` 以下のものは捨てる。
/// `contexts` は、1 つ短い段で残した n-gram
fn count(corpus: &Corpus, n: usize, is_last: bool, threshold: u32, contexts: &[Gram]) -> Counts {
    let parts = corpus.ids.len().div_ceil(PART_LEN) as u64;
    let parts: Vec<Counts> = (0..parts)
        .into_par_iter()
        .map(|part| {
            let mut keys = Vec::new();
            corpus.for_each_gram(n, |key, prev| {
                if hash(key) % parts == part {
                    // 一番長い段では、前の文字は要らない (4-gram では詰める場所もない)
                    keys.push(if is_last {
                        key
                    } else {
                        (key << ID_BITS) | prev as u64
                    });
                }
            });
            keys.sort_unstable();
            count_sorted(&keys, is_last, threshold, contexts)
        })
        .collect();

    let mut result = Counts::default();
    for part in parts {
        result.grams.extend(part.grams);
        for (key, it) in &part.continuations {
            result.continuations.entry(*key).or_default().add(it);
        }
        for (a, b) in result.count_of_counts.iter_mut().zip(part.count_of_counts) {
            *a += b;
        }
    }
    result.grams.sort_unstable_by_key(|it| it.key);
    result
}

fn count_sorted(keys: &[u64], is_last: bool, threshold: u32, contexts: &[Gram]) -> Counts {
    let mut result = Counts::default();
    let gram_of = |key: u64| if is_last { key } else { key >> ID_BITS };
    for same in keys.chunk_by(|a, b| gram_of(*a) == gram_of(*b)) {
        let key = gram_of(same[0]);
        let raw = same.len() as u32;
        let count = if is_last || same[0] as u16 == 0 {
            raw
        } else {
            same.chunk_by(|a, b| a == b).count() as u32
        };
        if count <= 4 {
            result.count_of_counts[count as usize - 1] += 1;
        }
        let is_kept = raw > threshold;
        if is_kept {
            result.grams.push(Gram { key, count });
        }
        let context = key >> ID_BITS;
        // `<s>` だけの 1-gram は数えていないが、文脈としては使う
        if context <= BOS as u64 || find(contexts, context).is_some() {
            let it = result.continuations.entry(context).or_default();
            it.total += count as u64;
            if is_kept {
                it.kept[count.min(3) as usize - 1] += 1;
            } else {
                it.pruned += count as u64;
            }
        }
    }
    result
}

fn find(grams: &[Gram], key: u64) -> Option<usize> {
    grams.binary_search_by_key(&key, |it| it.key).ok()
}

/// 回数が 1、2、3 以上の n-gram から割り引く量
fn discounts(n: usize, count_of_counts: [u64; 4]) -> anyhow::Result<[f64; 3]> {
    let t = count_of_counts.map(|it| it as f64);
    let y = t[0] / (t[0] + 2.0 * t[1]);
    let mut result = [0.0; 3];
    for (i, it) in result.iter_mut().enumerate() {
        let k = (i + 1) as f64;
        *it = k - (k + 1.0) * y * t[i + 1] / t[i];
        ensure!(
            (0.0..=k).contains(it),
            "{n}-gram の割り引く量を計算できません。文章が短すぎます: {count_of_counts:?}"
        );
    }
    Ok(result)
}

/// 1 つの長さの n-gram の確率。`Counts::grams` と同じ順
struct Probs {
    grams: Vec<Gram>,
    probs: Vec<f64>,
}

/// `src` (1 文字ずつ空白で区切った文章) から確率を計算し、ARPA 形式で `dst` に書く。
///
/// `prune` は、長さごとの捨てる回数。その回数以下の n-gram を捨てる。長さの最大は `prune` の数になる。
pub fn estimate(src: impl BufRead, dst: impl Write, prune: &[u32]) -> anyhow::Result<()> {
    let order = prune.len();
    ensure!(
        (2..=MAX_ORDER).contains(&order),
        "長さは 2 から {MAX_ORDER} まで: {order}"
    );
    // 長い n-gram を残すときは、その一部の短い n-gram も残っていなければならない
    ensure!(
        prune[0] == 0 && prune.is_sorted(),
        "捨てる回数は 0 から始めて、減らない順に並べてください: {prune:?}"
    );
    let corpus = Corpus::read(src)?;

    // `</s>` と `<unk>` を足した、次に来る文字の種類
    let vocab = (corpus.chars.len() + 2) as f64;
    let mut levels: Vec<Probs> = Vec::with_capacity(order);
    // 文脈の、短い文脈に回す割合。文脈の長さごと
    let mut backoffs: Vec<FxHashMap<u64, f64>> = Vec::with_capacity(order);
    for (i, threshold) in prune.iter().enumerate() {
        let n = i + 1;
        let contexts = levels.last().map_or(&[][..], |it| &it.grams);
        let counts = count(&corpus, n, n == order, *threshold, contexts);
        log::info!("{n}-gram: {} 件を残す", counts.grams.len());
        let discount = discounts(n, counts.count_of_counts)?;
        let backoff: FxHashMap<u64, f64> = (counts.continuations.iter())
            .map(|(key, it)| {
                let discounted = it.kept.iter().zip(discount).map(|(n, d)| *n as f64 * d);
                let mass = discounted.sum::<f64>() + it.pruned as f64;
                (*key, mass / it.total as f64)
            })
            .collect();
        let suffix_mask = (1u64 << (ID_BITS * i)) - 1;
        let probs = (counts.grams.iter())
            .map(|gram| {
                let context = gram.key >> ID_BITS;
                let shorter = match levels.last() {
                    None => 1.0 / vocab,
                    Some(it) => {
                        let index = find(&it.grams, gram.key & suffix_mask);
                        it.probs[index.expect("短い n-gram は残っている")]
                    }
                };
                let discounted = gram.count as f64 - discount[gram.count.min(3) as usize - 1];
                discounted / counts.continuations[&context].total as f64
                    + backoff[&context] * shorter
            })
            .collect();
        levels.push(Probs {
            grams: counts.grams,
            probs,
        });
        backoffs.push(backoff);
    }
    write_arpa(&corpus, &levels, &backoffs, backoffs[0][&0] / vocab, dst)
}

fn write_arpa(
    corpus: &Corpus,
    levels: &[Probs],
    backoffs: &[FxHashMap<u64, f64>],
    unk_prob: f64,
    mut out: impl Write,
) -> anyhow::Result<()> {
    // `<unk>` と `<s>` は数えていないので、ここで足す
    writeln!(out, "\\data\\\nngram 1={}", levels[0].grams.len() + 2)?;
    for (i, level) in levels.iter().enumerate().skip(1) {
        writeln!(out, "ngram {}={}", i + 1, level.grams.len())?;
    }
    let backoff = |n: usize, key: u64| {
        let it = backoffs.get(n).and_then(|it| it.get(&key));
        it.map_or(0.0, |it| it.log10() as f32)
    };
    for (i, level) in levels.iter().enumerate() {
        let n = i + 1;
        writeln!(out, "\n\\{n}-grams:")?;
        if n == 1 {
            writeln!(out, "{}\t<unk>\t0", unk_prob.log10() as f32)?;
            writeln!(out, "0\t<s>\t{}", backoff(1, BOS as u64))?;
        }
        for (gram, prob) in level.grams.iter().zip(&level.probs) {
            write!(out, "{}\t", prob.log10() as f32)?;
            for j in (0..n).rev() {
                let id = (gram.key >> (ID_BITS * j)) as u16;
                let end = if j == 0 { "" } else { " " };
                write!(out, "{}{end}", corpus.word(id))?;
            }
            if n < levels.len() {
                write!(out, "\t{}", backoff(n, gram.key))?;
            }
            writeln!(out)?;
        }
    }
    writeln!(out, "\n\\end\\")?;
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const KINDS: u32 = 300;

    fn char_at(i: u32) -> char {
        char::from_u32('一' as u32 + i).unwrap()
    }

    /// 決まった手順で作る文章。番号の小さい文字ほどよく出て、前の文字によって次に来やすい文字が変わる
    fn sample() -> String {
        let mut seed = 1u32;
        let mut random = |n: u32| {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            (seed >> 16) % n
        };
        let mut text = String::new();
        for _ in 0..500 {
            let mut prev = 0;
            let words: Vec<String> = (0..random(12) + 1)
                .map(|_| {
                    prev = match random(3) {
                        0 => (prev * 3 + 1) % 20,
                        _ => random(KINDS) * random(KINDS) / KINDS,
                    };
                    char_at(prev).to_string()
                })
                .collect();
            text += &words.join(" ");
            text.push('\n');
        }
        text
    }

    fn run(prune: &[u32]) -> anyhow::Result<HashMap<String, (f64, f64)>> {
        let mut out = Vec::new();
        estimate(sample().as_bytes(), &mut out, prune)?;
        Ok(std::str::from_utf8(&out)?
            .lines()
            .map(|line| line.split('\t').collect::<Vec<_>>())
            .filter(|it| it.len() >= 2)
            .map(|it| {
                let backoff = it.get(2).map_or(0.0, |it| it.parse().unwrap());
                (it[1].to_string(), (it[0].parse().unwrap(), backoff))
            })
            .collect())
    }

    /// 定義どおりの計算。一番長い n-gram を使い、なければ backoff を足して文脈を縮める
    fn prob(grams: &HashMap<String, (f64, f64)>, context: &[&str], word: &str) -> f64 {
        let gram = [context, &[word]].concat().join(" ");
        if let Some((prob, _)) = grams.get(&gram) {
            return *prob;
        }
        let backoff = grams.get(&context.join(" ")).map_or(0.0, |it| it.1);
        backoff + prob(grams, &context[1..], word)
    }

    /// どの文脈でも、次の文字の確率の和が 1 になる
    #[test]
    fn probabilities_sum_to_one() -> anyhow::Result<()> {
        for prune in [&[0, 0][..], &[0, 1, 2], &[0, 1, 2, 3]] {
            let grams = run(prune)?;
            let mut words: Vec<String> = (0..KINDS).map(|i| char_at(i).to_string()).collect();
            words.extend(["</s>".to_string(), "<unk>".to_string()]);
            words.retain(|word| grams.contains_key(word));
            for context in grams.keys().filter(|it| !it.ends_with("</s>")) {
                let context: Vec<&str> = context.split(' ').collect();
                let context = &context[context.len().saturating_sub(prune.len() - 1)..];
                let sum: f64 = words
                    .iter()
                    .map(|word| 10f64.powf(prob(&grams, context, word)))
                    .sum();
                assert!((sum - 1.0).abs() < 1e-5, "{context:?}: {sum}");
            }
        }
        Ok(())
    }

    /// 同じ文章を KenLM の `lmplz -o 4 --prune 0 1 2 3` に渡した結果と同じになる
    #[test]
    fn matches_kenlm() -> anyhow::Result<()> {
        let grams = run(&[0, 1, 2, 3])?;
        for (gram, prob, backoff) in GOLDEN {
            let (p, b) = grams[gram];
            assert!((p - prob).abs() < 1e-5, "{gram}: {p} {prob}");
            assert!((b - backoff).abs() < 1e-5, "{gram}: {b} {backoff}");
        }
        Ok(())
    }

    #[test]
    fn rejects_bad_input() {
        let run = |src: &str, prune: &[u32]| estimate(src.as_bytes(), Vec::new(), prune);
        assert!(run("", &[0, 0]).is_err());
        assert!(run("あい う\n", &[0, 0]).is_err());
        // 短すぎて、割り引く量を決められない
        assert!(run("あ い\n", &[0, 0]).is_err());
        let text = sample();
        assert!(run(&text, &[0, 2, 1]).is_err());
        assert!(run(&text, &[1, 1]).is_err());
        assert!(run(&text, &[0; 5]).is_err());
    }

    const GOLDEN: [(&str, f64, f64); 10] = [
        ("<unk>", -3.0387523, 0.0),
        ("</s>", -1.1245369, 0.0),
        ("<s>", 0.0, -0.40846178),
        ("丏", -1.9401641, -0.120645806),
        ("乱 一", -0.5181962, 0.0),
        ("丅 </s>", -0.6815501, 0.0),
        ("丒 丏 丆", -0.4973477, 0.0),
        ("乫 丂 万", -0.19322531, 0.0),
        ("一 丁 丄 不", -0.49221697, 0.0),
        ("<s> 丁 丄 不", -0.4369366, 0.0),
    ];
}
