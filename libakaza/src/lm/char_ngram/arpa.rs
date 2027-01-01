//! ARPA 形式の文字 n-gram を読む

use std::collections::HashMap;
use std::io::BufRead;

use anyhow::{Context, bail, ensure};

/// n-gram の番号を 1 文字あたり 16 ビットで u128 に詰めるので、8 文字が上限
pub const MAX_ORDER: usize = 8;

/// 同じ長さの n-gram をまとめたもの。
///
/// n-gram は「最後の文字、その 1 つ前の文字、…」の順にたどる木にする。長さ 1 の段は文字の番号順、
/// それより長い段は親の順に並び、同じ親の中では文字の番号順に並ぶ。
#[derive(Default, Clone)]
pub struct Level {
    /// 一番古い文字 (親にない文字)
    pub chars: Vec<u32>,
    /// log10 の確率
    pub probs: Vec<f32>,
    /// log10 の backoff。一番長い段では使わない
    pub backoffs: Vec<f32>,
    /// 次の段での子の始まり。長さは n-gram の数 + 1。一番長い段では空
    pub children: Vec<u32>,
}

impl Level {
    pub fn len(&self) -> usize {
        self.chars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }
}

pub struct Arpa {
    pub levels: Vec<Level>,
    /// 番号順の文字。`<s>` などの特別なものも含む
    pub vocab: Vec<String>,
}

impl Arpa {
    pub fn id(&self, word: &str) -> Option<u32> {
        self.vocab.iter().position(|w| w == word).map(|i| i as u32)
    }

    pub fn read(reader: impl BufRead) -> anyhow::Result<Self> {
        let mut ids: HashMap<String, u32> = HashMap::new();
        let mut vocab = Vec::new();
        let mut levels: Vec<Level> = Vec::new();
        let mut prev_keys: Vec<u128> = Vec::new();
        let mut counts: Vec<usize> = Vec::new();
        let mut entries: Vec<(u128, f32, f32)> = Vec::new();
        let mut order = 0;
        let mut ended = false;

        for (no, line) in reader.lines().enumerate() {
            let line = line?;
            let at = || format!("ARPA の {} 行目", no + 1);
            if line.is_empty() || line == "\\data\\" {
                continue;
            }
            if let Some(count) = line.strip_prefix("ngram ") {
                let (_, n) = count.split_once('=').with_context(at)?;
                counts.push(n.trim().parse().with_context(at)?);
                continue;
            }
            if let Some(section) = line.strip_prefix('\\') {
                if order > 0 {
                    prev_keys = push_level(&mut levels, &prev_keys, &mut entries)?;
                    ensure!(
                        counts.get(order - 1) == Some(&prev_keys.len()),
                        "{order}-gram の数が見出しと違います"
                    );
                }
                if section == "end\\" {
                    ended = true;
                    break;
                }
                let n: usize = section
                    .strip_suffix("-grams:")
                    .and_then(|n| n.parse().ok())
                    .with_context(at)?;
                ensure!(n == order + 1 && n <= MAX_ORDER, "{}: 長さ {n}", at());
                order = n;
                continue;
            }

            let mut fields = line.split('\t');
            let prob: f32 = fields.next().unwrap().parse().with_context(at)?;
            let words = fields.next().with_context(at)?;
            let backoff: f32 = match fields.next() {
                Some(b) => b.parse().with_context(at)?,
                None => 0.0,
            };
            let mut key = 0;
            if order == 1 {
                ensure!(vocab.len() <= u16::MAX as usize, "文字の種類が多すぎます");
                key = vocab.len() as u128;
                let old = ids.insert(words.to_string(), key as u32);
                ensure!(old.is_none(), "{}: {words} が 2 回あります", at());
                vocab.push(words.to_string());
            } else {
                for w in words.rsplit(' ') {
                    let id = ids.get(w).with_context(at)?;
                    key = key << 16 | *id as u128;
                }
            }
            entries.push((key, prob, backoff));
        }
        if !ended || order < 2 || counts.len() != order {
            bail!("ARPA が途中で終わっています");
        }
        Ok(Arpa { levels, vocab })
    }
}

/// 1 つの段を木に足し、その段の n-gram の番号を昇順で返す
fn push_level(
    levels: &mut Vec<Level>,
    prev_keys: &[u128],
    entries: &mut Vec<(u128, f32, f32)>,
) -> anyhow::Result<Vec<u128>> {
    entries.sort_unstable_by_key(|e| e.0);
    let mut level = Level::default();
    let mut keys = Vec::with_capacity(entries.len());
    let mut children = vec![0u32; prev_keys.len() + 1];
    let mut parent = 0;
    for (key, prob, backoff) in entries.drain(..) {
        ensure!(
            keys.last() != Some(&key),
            "同じ {}-gram が 2 回あります",
            levels.len() + 1
        );
        if !levels.is_empty() {
            while prev_keys.get(parent).is_some_and(|&k| k < key >> 16) {
                parent += 1;
            }
            ensure!(
                prev_keys.get(parent) == Some(&(key >> 16)),
                "短い n-gram がない {}-gram があります",
                levels.len() + 1
            );
            children[parent + 1] += 1;
        }
        level.chars.push((key & 0xffff) as u32);
        level.probs.push(prob);
        level.backoffs.push(backoff);
        keys.push(key);
    }
    if let Some(prev) = levels.last_mut() {
        for i in 1..children.len() {
            children[i] += children[i - 1];
        }
        prev.children = children;
    }
    levels.push(level);
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_broken_input() {
        let err = |s: &str| Arpa::read(s.as_bytes()).err().unwrap().to_string();
        assert!(err("\\data\\\nngram 1=1\n\n\\1-grams:\n-1\tあ\t0\n").contains("途中で"));
        assert!(
            err("\\data\\\nngram 1=2\nngram 2=1\n\n\\1-grams:\n-1\tあ\t0\n\n\\2-grams:\n")
                .contains("見出し")
        );
    }
    #[test]
    fn rejects_duplicates() {
        let read = |words: &str, pairs: &str| {
            let text = format!(
                "\\data\\\nngram 1=2\nngram 2=2\n\n\\1-grams:\n{words}\n\\2-grams:\n{pairs}\n\\end\\\n"
            );
            Arpa::read(text.as_bytes()).map(|_| ())
        };
        let words = "-1\tあ\t0\n-1\tい\t0\n";
        let pairs = "-1\tあ い\n-1\tい い\n";
        assert!(read(words, pairs).is_ok());
        let err = read("-1\tあ\t0\n-1\tあ\t0\n", pairs).unwrap_err();
        assert!(err.to_string().contains("2 回"), "{err}");
        let err = read(words, "-1\tあ い\n-1\tあ い\n").unwrap_err();
        assert!(err.to_string().contains("2 回"), "{err}");
    }
}
