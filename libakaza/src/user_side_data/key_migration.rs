//! 鍵ファイル (`encryption.key`) から、別の場所で管理する鍵への移行。

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, bail};
use log::{info, warn};

use crate::user_side_data::encryption_key::{KEY_FILE, KEY_LEN};
use crate::user_side_data::user_data::{ENCRYPTED_DICT_FILES, ENCRYPTED_STATS_FILES};
use crate::user_side_data::user_stats_utils::{decrypt_v2, set_aside, write_v2_encrypted};
use crate::user_side_data::v2_codec;

/// `dir` の学習データを `new_key` で暗号化し直す。
///
/// 学習データを読み込む前に、起動のたびに呼ぶ。鍵ファイルがなければ何もしない。
/// エラーを返したときは、古い鍵のままのファイルが残っていることがある。
/// `new_key` で保存すると学習内容が失われるので、学習データを読み書きせずに続けること。
///
/// 鍵ファイルは、暗号化し直すファイルがなかったとき、つまり次の起動で消す。
/// 更新前のプロセスが、終了するときに古い鍵で保存することがあるため。
pub fn migrate_from_key_file(dir: &Path, new_key: &[u8]) -> Result<()> {
    if new_key.len() != KEY_LEN {
        bail!(
            "encryption key must be {KEY_LEN} bytes, got {} bytes",
            new_key.len()
        );
    }
    let key_path = dir.join(KEY_FILE);
    let Some(old_key) = read_if_exists(&key_path)? else {
        return Ok(());
    };
    if old_key.len() != KEY_LEN {
        let kept = set_aside(&key_path)?;
        warn!("Kept invalid encryption key as {}", kept.display());
        return Ok(());
    }

    let migrated = reencrypt_user_data(dir, &old_key, new_key)?;
    if migrated == 0 {
        fs::remove_file(&key_path)
            .with_context(|| format!("Cannot remove {}", key_path.display()))?;
        info!("Removed {}", key_path.display());
    } else {
        info!("Re-encrypted {migrated} user data files with the new key");
    }
    Ok(())
}

/// `dir` の学習データのうち、`old_key` で読めるものを `new_key` で暗号化し直す。
///
/// 暗号化し直したファイルの数を返す。すでに `new_key` で読めるファイルには触らない。
pub fn reencrypt_user_data(dir: &Path, old_key: &[u8], new_key: &[u8]) -> Result<usize> {
    let mut count = 0;
    for (name, is_valid) in encrypted_files() {
        count += usize::from(reencrypt(&dir.join(name), old_key, new_key, is_valid)?);
    }
    Ok(count)
}

/// `dir` にある暗号化した学習データを、すべて `key` で読めるか。1 つもなければ `true`。
pub fn can_read_user_data(dir: &Path, key: &[u8]) -> bool {
    encrypted_files().all(|(name, is_valid)| match read_if_exists(&dir.join(name)) {
        Ok(Some(data)) => decrypt_v2(&data, key).is_ok_and(|it| is_valid(&it)),
        Ok(None) => true,
        Err(_) => false,
    })
}

/// 暗号化した学習データのファイル名と、復号した中身が正しい形式かを調べる関数
fn encrypted_files() -> impl Iterator<Item = (&'static str, fn(&[u8]) -> bool)> {
    let is_stats: fn(&[u8]) -> bool = |data| v2_codec::decode_stats(data).is_ok();
    let is_dict: fn(&[u8]) -> bool = |data| v2_codec::decode_dict(data).is_ok();
    let stats = ENCRYPTED_STATS_FILES
        .into_iter()
        .map(move |it| (it, is_stats));
    let dicts = ENCRYPTED_DICT_FILES
        .into_iter()
        .map(move |it| (it, is_dict));
    stats.chain(dicts)
}

/// `old_key` で読めるファイルを、`new_key` で暗号化し直す。暗号化し直したら `true` を返す。
///
/// どちらの鍵でも読めないファイルには触らない。学習データを読み込むときの処理に任せる。
fn reencrypt(
    path: &Path,
    old_key: &[u8],
    new_key: &[u8],
    is_valid: impl Fn(&[u8]) -> bool,
) -> Result<bool> {
    let Some(data) = read_if_exists(path)? else {
        return Ok(false);
    };
    let decrypt = |key: &[u8]| decrypt_v2(&data, key).ok().filter(|it| is_valid(it));
    if decrypt(new_key).is_some() {
        return Ok(false);
    }
    let Some(plaintext) = decrypt(old_key) else {
        warn!("Cannot decrypt {} with either key", path.display());
        return Ok(false);
    };
    let path_str = path
        .to_str()
        .with_context(|| format!("Path is not UTF-8: {}", path.display()))?;
    write_v2_encrypted(path_str, new_key, &plaintext)
        .with_context(|| format!("Cannot re-encrypt {}", path.display()))?;
    Ok(true)
}

/// `dir` に、暗号化した学習データがあるか。
pub fn has_encrypted_data(dir: &Path) -> bool {
    ENCRYPTED_STATS_FILES
        .iter()
        .chain(&ENCRYPTED_DICT_FILES)
        .any(|name| dir.join(name).exists())
}

fn read_if_exists(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(data) => Ok(Some(data)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("Cannot read {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use rustc_hash::FxHashMap;
    use tempfile::TempDir;

    use super::*;
    use crate::user_side_data::user_stats_utils::{
        read_user_dict_v2, read_user_stats_file_v2, write_user_dict_v2, write_user_entries_v2,
    };

    const OLD: [u8; 32] = [1; 32];
    const NEW: [u8; 32] = [2; 32];

    fn path(dir: &TempDir, name: &str) -> String {
        dir.path().join(name).to_str().unwrap().to_string()
    }

    fn write_stats(dir: &TempDir, name: &str, key: &[u8], word: &str) {
        write_user_entries_v2(&path(dir, name), key, &[(word.to_string(), 3)]).unwrap();
    }

    fn read_stats(dir: &TempDir, name: &str, key: &[u8]) -> Vec<(String, u32)> {
        read_user_stats_file_v2(&path(dir, name), key).unwrap()
    }

    fn setup() -> TempDir {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join(KEY_FILE), OLD).unwrap();
        for name in ENCRYPTED_STATS_FILES {
            write_stats(&dir, name, &OLD, name);
        }
        let dict = FxHashMap::from_iter([("よみ".to_string(), vec!["読み".to_string()])]);
        for name in ENCRYPTED_DICT_FILES {
            write_user_dict_v2(&path(&dir, name), &OLD, &dict).unwrap();
        }
        dir
    }

    #[test]
    fn test_migrate_then_remove_key_file() {
        let dir = setup();
        let key_path = dir.path().join(KEY_FILE);

        migrate_from_key_file(dir.path(), &NEW).unwrap();
        for name in ENCRYPTED_STATS_FILES {
            assert_eq!(read_stats(&dir, name, &NEW), [(name.to_string(), 3)]);
        }
        for name in ENCRYPTED_DICT_FILES {
            let dict = read_user_dict_v2(&path(&dir, name), &NEW).unwrap();
            assert_eq!(dict["よみ"], ["読み"]);
        }
        assert!(key_path.exists());

        migrate_from_key_file(dir.path(), &NEW).unwrap();
        assert!(!key_path.exists());

        // 鍵ファイルがなければ何もしない
        migrate_from_key_file(dir.path(), &NEW).unwrap();
        assert_eq!(read_stats(&dir, "unigram.v2.bin", &NEW).len(), 1);
    }

    /// 移行したあとで更新前のプロセスが古い鍵で保存しても、次の起動で移行し直す
    #[test]
    fn test_migrate_again_when_old_process_saved() {
        let dir = setup();
        migrate_from_key_file(dir.path(), &NEW).unwrap();
        write_stats(&dir, "bigram.v2.bin", &OLD, "あとから");

        migrate_from_key_file(dir.path(), &NEW).unwrap();
        assert_eq!(
            read_stats(&dir, "bigram.v2.bin", &NEW),
            [("あとから".to_string(), 3)]
        );
        assert!(dir.path().join(KEY_FILE).exists());
    }

    #[test]
    fn test_leave_undecryptable_file_untouched() {
        let dir = setup();
        write_stats(&dir, "unigram.v2.bin", &[3; 32], "別の鍵");
        let before = fs::read(dir.path().join("unigram.v2.bin")).unwrap();

        migrate_from_key_file(dir.path(), &NEW).unwrap();
        assert_eq!(fs::read(dir.path().join("unigram.v2.bin")).unwrap(), before);
        assert_eq!(read_stats(&dir, "bigram.v2.bin", &NEW).len(), 1);
    }

    #[test]
    fn test_set_aside_invalid_key_file() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join(KEY_FILE), b"short").unwrap();

        migrate_from_key_file(dir.path(), &NEW).unwrap();
        assert!(!dir.path().join(KEY_FILE).exists());
        assert!(dir.path().join("encryption.key.unreadable").exists());
    }

    /// 読めないファイルがあるときは、鍵ファイルを消さずにエラーを返す
    #[test]
    fn test_keep_key_file_on_io_error() {
        let dir = setup();
        fs::remove_file(dir.path().join("bigram.v2.bin")).unwrap();
        fs::create_dir(dir.path().join("bigram.v2.bin")).unwrap();

        assert!(migrate_from_key_file(dir.path(), &NEW).is_err());
        assert!(dir.path().join(KEY_FILE).exists());
    }
}
