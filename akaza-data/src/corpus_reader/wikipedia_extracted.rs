use std::borrow::Cow;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

use anyhow::Context;
use regex::Regex;

use crate::corpus_reader::base::{CorpusReader, split_sentences};
use crate::utils::contains_japanese;

/// wikiextractor で処理したデータを取り扱うための処理
pub struct ExtractedWikipediaProcessor {
    yomigana_pattern: Regex,
}

impl ExtractedWikipediaProcessor {
    pub fn new() -> anyhow::Result<ExtractedWikipediaProcessor> {
        // 上級個人情報保護士（じょうきゅうこじんじょうほうほごし）は、財団法人全日本情報学習振興協会が設けている民間資格の称号。
        // → 上級個人情報保護士は、財団法人全日本情報学習振興協会が設けている民間資格の称号。
        // カタカナ混じりの読みがなにも対応する
        // 例: コロンバイン高校銃乱射事件（コロンバインこうこうじゅうらんしゃじけん、英: ...）
        let yomigana_pattern = Regex::new(r"[（\(][\u3041-\u309F\u30A0-\u30FF、]+[）)]")?;

        Ok(ExtractedWikipediaProcessor { yomigana_pattern })
    }

    fn remove_yomigana<'a>(&self, src: &'a str) -> Cow<'a, str> {
        self.yomigana_pattern.replace_all(src, "")
    }
}

impl CorpusReader for ExtractedWikipediaProcessor {
    fn process_file<F>(&self, ifname: &Path, ofname: &Path, annotate: &mut F) -> anyhow::Result<()>
    where
        F: FnMut(&str) -> anyhow::Result<String>,
    {
        let file = File::open(ifname)?;
        let mut buf = String::new();
        for line in BufReader::new(file).lines() {
            let line = line?;
            let line = line.trim();
            if line.starts_with('<') {
                // <doc id="3697757" url="https://ja.wikipedia.org/wiki?curid=3697757"
                //  title="New Sunrise">
                // のような、タグから始まる行を無視する。
                continue;
            }
            // &lt;section begin="WEST順位" /&gt;
            //  class="wikitable sortable" style="text-align: center;"
            // ! !!class="unsortable"| チーム!!!!!!!!!!!!!!!!!!!!出場権または降格
            // &lt;section end="WEST順位" /&gt;
            // !colspan="4"|日本!!colspan="2"|リーグ戦!!colspan="2"|!!colspan="2"|天皇杯!!colspan="2"|期間通算
            if line.starts_with(" class=") || line.starts_with("&lt;") || line.starts_with('!') {
                continue;
            }
            if line.is_empty() {
                // 空行を無視する
                continue;
            }
            let line = self.remove_yomigana(line);

            for sentence in split_sentences(&line) {
                // 日本語を含まない文 (英数字や記号だけの文) は無視する。
                // 75||19||colspan=2|-||1||0||76||19
                if !contains_japanese(sentence) {
                    continue;
                }
                buf.push_str(&annotate(sentence).with_context(|| sentence.to_string())?);
                buf.push('\n');
            }
        }
        let mut ofile = File::create(ofname)?;
        ofile.write_all(buf.as_bytes())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_remove_yomigana() -> anyhow::Result<()> {
        // 上級個人情報保護士（じょうきゅうこじんじょうほうほごし）は、財団法人全日本情報学習振興協会が設けている民間資格の称号。
        // → 上級個人情報保護士は、財団法人全日本情報学習振興協会が設けている民間資格の称号。
        let runner = ExtractedWikipediaProcessor::new()?;
        let got =
            runner.remove_yomigana("上級個人情報保護士（じょうきゅうこじんじょうほうほごし）は");
        assert_eq!(got, "上級個人情報保護士は");
        Ok(())
    }

    #[test]
    fn test_remove_yomigana_katakana_mixed() -> anyhow::Result<()> {
        // カタカナ混じりの読みがなも除去できること
        let runner = ExtractedWikipediaProcessor::new()?;
        let got = runner.remove_yomigana(
            "コロンバイン高校銃乱射事件（コロンバインこうこうじゅうらんしゃじけん）は",
        );
        assert_eq!(got, "コロンバイン高校銃乱射事件は");
        Ok(())
    }

    #[test]
    fn test_process_file() -> anyhow::Result<()> {
        // 英数字で始まる行を捨てず、文ごとに 1 行にすること
        let src = tempfile::NamedTempFile::new()?;
        let dst = tempfile::NamedTempFile::new()?;
        std::fs::write(
            src.path(),
            "<doc id=\"1\">\nFAQ（エフエーキュー）とは、質問集。 1984年は閏年。\n75||19||colspan=2|-||1\n</doc>\n",
        )?;
        ExtractedWikipediaProcessor::new()?.process_file(
            src.path(),
            dst.path(),
            &mut |s: &str| Ok(s.to_string()),
        )?;
        assert_eq!(
            std::fs::read_to_string(dst.path())?,
            "FAQとは、質問集。\n1984年は閏年。\n"
        );
        Ok(())
    }
}
