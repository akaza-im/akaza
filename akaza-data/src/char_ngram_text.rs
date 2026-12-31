//! 抽出済みのコーパスを、文字 n-gram を数えるための形に直す

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Context;
use rayon::prelude::*;
use rustc_hash::{FxHashSet, FxHasher};

use libakaza::lm::char_ngram::normalize;

/// 1 行に並べる文字数の上限。長すぎる行は分ける
const MAX_LINE_CHARS: usize = 2000;
/// 除きたい文と、この文字数以上続けて一致する行を除く
const OVERLAP_CHARS: usize = 12;
/// 一致を速く調べるための、短い並びの長さと間隔。
/// `OVERLAP_CHARS` 文字の一致があれば、間隔ごとの短い並びが必ず 1 つはその中に入る
const PROBE_CHARS: usize = 8;
const PROBE_STEP: usize = OVERLAP_CHARS - PROBE_CHARS + 1;

/// 学習データから除く文 (評価データの文) の集まり
#[derive(Default)]
pub struct Excluded {
    probes: FxHashSet<u64>,
    windows: HashSet<Vec<char>>,
}

impl Excluded {
    pub fn add(&mut self, sentence: &str) {
        let chars: Vec<char> = normalize(sentence).chars().collect();
        for w in chars.windows(OVERLAP_CHARS) {
            self.windows.insert(w.to_vec());
            for p in w.windows(PROBE_CHARS) {
                self.probes.insert(hash(p));
            }
        }
    }

    fn overlaps(&self, line: &[char]) -> bool {
        let probed = line
            .windows(PROBE_CHARS)
            .step_by(PROBE_STEP)
            .any(|p| self.probes.contains(&hash(p)));
        probed
            && line
                .windows(OVERLAP_CHARS)
                .any(|w| self.windows.contains(w))
    }
}

fn hash(chars: &[char]) -> u64 {
    let mut h = FxHasher::default();
    chars.hash(&mut h);
    h.finish()
}

#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    pub documents: usize,
    pub lines: usize,
    pub chars: usize,
    pub excluded_lines: usize,
}

/// `<doc>` 形式のファイルを順に読み、1 文字ずつ空白で区切って書き出す。
/// `max_documents` が 0 でなければ、先頭からその数の文書だけを使う。
/// 並列に処理するが、書き出す順番はいつもファイルの順。
pub fn write_corpus_text(
    files: &[PathBuf],
    max_documents: usize,
    excluded: &Excluded,
    out: &mut impl Write,
) -> anyhow::Result<Summary> {
    let mut summary = Summary::default();
    for chunk in files.chunks(rayon::current_num_threads() * 4) {
        let documents: Vec<Vec<(String, Summary)>> = chunk
            .par_iter()
            .map(|f| read_documents(f, excluded))
            .collect::<anyhow::Result<_>>()?;
        for (text, s) in documents.into_iter().flatten() {
            if max_documents != 0 && summary.documents == max_documents {
                return Ok(summary);
            }
            out.write_all(text.as_bytes())?;
            summary.documents += s.documents;
            summary.lines += s.lines;
            summary.chars += s.chars;
            summary.excluded_lines += s.excluded_lines;
        }
    }
    Ok(summary)
}

fn read_documents(file: &Path, excluded: &Excluded) -> anyhow::Result<Vec<(String, Summary)>> {
    let src = std::fs::read_to_string(file).with_context(|| file.display().to_string())?;
    let mut documents = Vec::new();
    for line in src.lines() {
        if line.starts_with("<doc ") {
            documents.push((
                String::new(),
                Summary {
                    documents: 1,
                    ..Summary::default()
                },
            ));
            continue;
        }
        if line == "</doc>" {
            continue;
        }
        let (text, summary) = documents
            .last_mut()
            .with_context(|| format!("{}: <doc> から始まっていません", file.display()))?;
        let chars: Vec<char> = normalize(line).chars().collect();
        if chars.is_empty() {
            continue;
        }
        if excluded.overlaps(&chars) {
            summary.excluded_lines += 1;
            continue;
        }
        for part in chars.chunks(MAX_LINE_CHARS) {
            for (i, &c) in part.iter().enumerate() {
                if i > 0 {
                    text.push(' ');
                }
                text.push(c);
            }
            text.push('\n');
            summary.lines += 1;
        }
        summary.chars += chars.len();
    }
    Ok(documents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_documents_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = Vec::new();
        for (i, body) in [
            "ＡＢ　c！\n\n2024年\n",
            "これは評価用の長い文なので使わない。\nい\n",
            "う\n",
        ]
        .iter()
        .enumerate()
        {
            let f = dir.path().join(format!("wiki_{i:02}"));
            std::fs::write(&f, format!("<doc id=\"{i}\" url=\"\">\n{body}</doc>\n")).unwrap();
            files.push(f);
        }
        let mut excluded = Excluded::default();
        excluded.add("評価用の長い文なので使わない");

        let mut out = Vec::new();
        let summary = write_corpus_text(&files, 2, &excluded, &mut out).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "A B c !\n2 0 2 4 年\nい\n");
        assert_eq!(
            summary,
            Summary {
                documents: 2,
                lines: 3,
                chars: 10,
                excluded_lines: 1
            }
        );
    }

    #[test]
    fn excludes_overlap_at_any_offset() {
        let mut excluded = Excluded::default();
        excluded.add("あいうえおかきくけこさし");
        for n in 0..12 {
            let line = |s: &str| {
                format!("{}{s}ん", "ん".repeat(n))
                    .chars()
                    .collect::<Vec<_>>()
            };
            assert!(excluded.overlaps(&line("あいうえおかきくけこさし")));
            assert!(!excluded.overlaps(&line("あいうえおかきくけこさ")));
        }
    }

    #[test]
    fn splits_long_lines() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("wiki_00");
        std::fs::write(
            &f,
            format!("<doc id=\"0\">\n{}\n</doc>\n", "あ".repeat(2001)),
        )
        .unwrap();
        let mut out = Vec::new();
        let s = write_corpus_text(&[f], 0, &Excluded::default(), &mut out).unwrap();
        assert_eq!((s.lines, s.chars), (2, 2001));
    }
}
