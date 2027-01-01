use std::collections::BTreeSet;
use std::path::Path;

use anyhow::Context;

use libakaza::corpus::read_corpus_file;
use libakaza::graph::word_node::{BOS_TOKEN_KEY, EOS_TOKEN_KEY};

/// 学習コーパスで隣り合う 2 語の一覧を作る。文頭と文末も語として数える。
///
/// 変換候補の選び直しで、例文で直した変換が戻らないようにするために使う。
/// 1 行に 1 組、`表記/読み<TAB>表記/読み` の形で書き、同じ入力からはいつも同じファイルになる。
pub fn make_corpus_pairs(corpora: &[String], dst: &str) -> anyhow::Result<()> {
    let mut pairs = BTreeSet::new();
    for path in corpora {
        for sentence in read_corpus_file(Path::new(path)).with_context(|| path.clone())? {
            let words = sentence.nodes.iter().map(|node| node.key());
            let words: Vec<&str> = std::iter::once(BOS_TOKEN_KEY)
                .chain(words)
                .chain([EOS_TOKEN_KEY])
                .collect();
            pairs.extend(words.windows(2).map(|it| format!("{}\t{}\n", it[0], it[1])));
        }
    }
    std::fs::write(dst, pairs.iter().map(String::as_str).collect::<String>())?;
    println!("{dst}: {} 組", pairs.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_sorted_unique_pairs() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = |name: &str| dir.path().join(name).to_string_lossy().to_string();
        std::fs::write(path("a.txt"), ";; コメント\n絵馬/えま を/を\n")?;
        std::fs::write(path("b.txt"), "\n絵馬/えま\n絵馬/えま を/を\n")?;
        make_corpus_pairs(&[path("a.txt"), path("b.txt")], &path("out"))?;
        assert_eq!(
            std::fs::read_to_string(path("out"))?,
            "__BOS__/__BOS__\t絵馬/えま\n\
             を/を\t__EOS__/__EOS__\n\
             絵馬/えま\t__EOS__/__EOS__\n\
             絵馬/えま\tを/を\n"
        );
        Ok(())
    }
}
