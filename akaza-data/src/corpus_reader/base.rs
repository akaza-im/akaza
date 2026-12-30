use std::fs::File;
use std::io::Write;
use std::path::Path;

pub trait CorpusReader {
    fn process_file<F>(&self, ifname: &Path, ofname: &Path, annotate: &mut F) -> anyhow::Result<()>
    where
        F: FnMut(&str) -> anyhow::Result<String>;
}

/// _SUCCESS ファイルを書く
pub fn write_success_file(dst_dir: &Path) -> anyhow::Result<()> {
    let mut success = File::create(dst_dir.join("_SUCCESS"))?;
    success.write_all("DONE".as_bytes())?;
    Ok(())
}

/// 行を「。」で文に分ける。前後の空白は落とし、空の文は返さない。
///
/// CirrusSearch のダンプは 1 記事が 1 行、青空文庫は 1 段落が 1 行なので、
/// そのまま 1 文として扱うと、文頭・文末の統計がほとんど取れない。
/// 「。」のすぐあとに閉じ括弧が続くときは、引用のあとも文が続くことが多いので分けない。
pub fn split_sentences(line: &str) -> Vec<&str> {
    let mut sentences = Vec::new();
    let mut start = 0;
    let mut chars = line.char_indices().peekable();
    while let Some((pos, c)) = chars.next() {
        if c != '。' {
            continue;
        }
        if let Some((_, '。' | '」' | '』' | '）' | ')' | '】' | '〉' | '》' | '”')) = chars.peek()
        {
            continue;
        }
        let end = pos + c.len_utf8();
        sentences.push(line[start..end].trim());
        start = end;
    }
    sentences.push(line[start..].trim());
    sentences.retain(|s| !s.is_empty());
    sentences
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_split_sentences() {
        assert_eq!(
            split_sentences("今日は雨。 明日は晴れ。たぶん"),
            vec!["今日は雨。", "明日は晴れ。", "たぶん"]
        );
        assert_eq!(split_sentences("見出し"), vec!["見出し"]);
        assert!(split_sentences("").is_empty());
    }

    #[test]
    fn test_split_sentences_keeps_quotation() {
        assert_eq!(
            split_sentences("「そうだ。」と言った。「うん。」"),
            vec!["「そうだ。」と言った。", "「うん。」"]
        );
        assert_eq!(
            split_sentences("そう。。。次。"),
            vec!["そう。。。", "次。"]
        );
    }
}
