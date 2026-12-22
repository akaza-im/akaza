use std::io;

use anyhow::{Context, Result};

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

#[cfg(test)]
mod tests {
    use memmap2::Mmap;

    use super::*;

    /// 使用中のファイルを置き換えても、mmap している側の内容は変わらない
    #[test]
    fn replacing_file_keeps_mapping_valid() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("cache");
        let path = path.to_str().unwrap();

        replace_file(path, |tmp| std::fs::write(tmp, "old content"))?;
        // SAFETY: 置き換えは rename で行うので、map したファイルは変わらない
        let mapped = unsafe { Mmap::map(&std::fs::File::open(path)?) }?;

        replace_file(path, |tmp| std::fs::write(tmp, "new"))?;
        assert_eq!(&mapped[..], b"old content");
        assert_eq!(std::fs::read(path)?, b"new");

        // 一時ファイルが残っていないこと
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }
}
