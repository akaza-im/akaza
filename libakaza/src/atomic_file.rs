use std::io;

use anyhow::{Context, Result};
use rsmarisa::Trie;

/// `write` で別名のファイルに書き出してから、rename で `path` を置き換える。
///
/// モデルやキャッシュは他の akaza プロセスが mmap している可能性がある。その場で上書きすると、
/// 切り詰められた領域を読んだプロセスが SIGBUS で落ちる。rename なら、既存のファイルを
/// mmap しているプロセスは古い内容を参照し続ける。
pub(crate) fn replace_file(path: &str, write: impl FnOnce(&str) -> io::Result<()>) -> Result<()> {
    let tmp_path = format!("{path}.{}.tmp", std::process::id());
    let result = write(&tmp_path).and_then(|()| std::fs::rename(&tmp_path, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    result.with_context(|| format!("Cannot write {path}"))
}

/// trie をキャッシュファイルとして保存する。
pub(crate) fn save_trie_cache(trie: &Trie, path: &str) -> Result<()> {
    replace_file(path, |tmp_path| trie.save(tmp_path))
}

#[cfg(test)]
mod tests {
    use rsmarisa::{Agent, Keyset};

    use super::*;

    fn build(key: &str) -> Trie {
        let mut keyset = Keyset::new();
        keyset.push_back_str(key).unwrap();
        let mut trie = Trie::new();
        trie.build(&mut keyset, 0);
        trie
    }

    fn contains(trie: &Trie, key: &str) -> bool {
        let mut agent = Agent::new();
        agent.set_query_str(key);
        trie.lookup(&mut agent)
    }

    /// mmap 中のキャッシュを作り直しても、読み込み済みの trie は壊れない
    #[test]
    fn replacing_cache_keeps_mapped_trie_valid() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("cache.marisa");
        let path = path.to_str().unwrap();

        save_trie_cache(&build("old"), path)?;
        let mut mapped = Trie::new();
        mapped.mmap(path)?;

        save_trie_cache(&build("new"), path)?;
        assert!(contains(&mapped, "old"));

        let mut reloaded = Trie::new();
        reloaded.mmap(path)?;
        assert!(contains(&reloaded, "new"));

        // 一時ファイルが残っていないこと
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }
}
