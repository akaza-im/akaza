use std::fs::File;
use std::ops::Deref;

use anyhow::{Context, Result, bail};
use half::f16;
use memmap2::Mmap;

/// ヘッダ (エントリ数, u32 LE) のバイト数
const HEADER_LEN: usize = 4;

/// bigram / skip-bigram のスコア列。trie の key_id で引く。
///
/// ファイルから読むときはコピーせず mmap した領域を直接参照する。
///
/// ファイルフォーマット:
/// - [4B] num_entries (u32 LE)
/// - [2B × num_entries] f16 scores (LE)
pub(crate) enum Scores {
    Owned(Vec<f16>),
    Mapped { mmap: Mmap, len: usize },
}

impl Scores {
    pub(crate) fn mmap(path: &str) -> Result<Scores> {
        let file = File::open(path).with_context(|| format!("Cannot open {path}"))?;
        // SAFETY: 読み取り専用で map する。使用中のファイルを上書き・切り詰めしないことが前提で、
        // モデルの更新は別ファイルへの差し替え (unlink + create や rename) で行われる。
        let mmap = unsafe { Mmap::map(&file) }.with_context(|| format!("Cannot mmap {path}"))?;

        let Some(header) = mmap.first_chunk::<HEADER_LEN>() else {
            bail!("Score file is too short: {path}");
        };
        let len = u32::from_le_bytes(*header) as usize;
        if (mmap.len() - HEADER_LEN) / size_of::<f16>() < len {
            bail!("Score file is truncated: {path} (num_entries={len})");
        }
        Ok(Scores::Mapped { mmap, len })
    }
}

impl Deref for Scores {
    type Target = [f16];

    #[inline]
    fn deref(&self) -> &[f16] {
        match self {
            Scores::Owned(scores) => scores,
            // SAFETY: 長さは mmap() で検証済み。map の先頭はページ境界なので HEADER_LEN の位置は
            // f16 (2 バイト) 境界に揃う。f16 は u16 の repr(transparent) で任意のビット列が有効。
            // 値の解釈は LE プラットフォームを前提とする。
            Scores::Mapped { mmap, len } => unsafe {
                std::slice::from_raw_parts(mmap.as_ptr().add(HEADER_LEN).cast::<f16>(), *len)
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::NamedTempFile;

    fn write(bytes: &[u8]) -> NamedTempFile {
        let file = NamedTempFile::new().unwrap();
        std::fs::write(file.path(), bytes).unwrap();
        file
    }

    #[test]
    fn mmap_reads_scores() -> Result<()> {
        let mut bytes = 2u32.to_le_bytes().to_vec();
        bytes.extend(f16::from_f32(1.5).to_le_bytes());
        bytes.extend(f16::from_f32(-0.25).to_le_bytes());
        let file = write(&bytes);

        let scores = Scores::mmap(file.path().to_str().unwrap())?;
        assert_eq!(&scores[..], [f16::from_f32(1.5), f16::from_f32(-0.25)]);
        Ok(())
    }

    #[test]
    fn mmap_rejects_broken_files() {
        for bytes in [&[][..], &[1, 0], &[2, 0, 0, 0, 0, 0], &[0xff; 4]] {
            let file = write(bytes);
            assert!(Scores::mmap(file.path().to_str().unwrap()).is_err());
        }
    }
}
