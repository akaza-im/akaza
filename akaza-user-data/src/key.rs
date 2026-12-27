use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use anyhow::{Context, Result, bail};
use log::{info, warn};

use libakaza::config::EncryptionKeyStorage;
use libakaza::user_side_data::encryption_key::{
    KEY_FILE, KEY_LEN, generate_encryption_key, load_or_create_encryption_key, save_encryption_key,
};
use libakaza::user_side_data::key_migration::{
    can_read_user_data, has_encrypted_data, migrate_from_key_file, reencrypt_user_data,
};

use crate::secret_service::SecretService;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeyLookup {
    Found(Vec<u8>),
    /// 鍵はあるが、保管庫がロックされていて読めない
    Locked,
    Missing,
}

/// 鍵ファイル以外の、鍵の置き場所
pub(crate) trait KeyStore {
    fn get(&self) -> Result<KeyLookup>;
    /// 鍵を保存する。すでにあれば置き換える
    fn set(&self, key: &[u8]) -> Result<()>;
}

/// 学習データを読み書きする鍵を用意する。必要なら、鍵を作り、学習データを移行する。
///
/// エラーは「今は鍵を使えない」ことを表す。学習データを読み書きせず、後でもう一度呼ぶこと。
/// `None` は、鍵なしで学習データを読み書きすることを表す。
pub(crate) fn prepare_key(
    storage: EncryptionKeyStorage,
    dir: &Path,
    store: &dyn KeyStore,
) -> Result<Option<Vec<u8>>> {
    match storage {
        EncryptionKeyStorage::File => {
            restore_key_file(dir, store)?;
            Ok(load_or_create_encryption_key(&dir.join(KEY_FILE))
                .inspect_err(|err| {
                    warn!(
                        "Cannot load/create encryption key, user data will not be encrypted: {err:#}"
                    )
                })
                .ok())
        }
        EncryptionKeyStorage::SecretService => prepare_stored_key(dir, store).map(Some),
    }
}

/// 鍵ファイルだけで鍵を用意できるか。できるなら [`prepare_key`] は保管庫に問い合わせない。
pub(crate) fn needs_only_key_file(storage: EncryptionKeyStorage, dir: &Path) -> bool {
    storage == EncryptionKeyStorage::File
        && (!has_encrypted_data(dir)
            || fs::read(dir.join(KEY_FILE)).is_ok_and(|key| can_read_user_data(dir, &key)))
}

/// 鍵を保管庫に預けていて、設定を鍵ファイルに戻したときに、鍵ファイルで学習データを読めるようにする。
///
/// 移行の途中で古い鍵ファイルが残っていれば、学習データをその鍵に戻す。
/// なければ、保管庫の鍵をファイルに書く。
fn restore_key_file(dir: &Path, store: &dyn KeyStore) -> Result<()> {
    if needs_only_key_file(EncryptionKeyStorage::File, dir) {
        return Ok(());
    }
    let _lock = lock(dir)?;
    match store.get() {
        Ok(KeyLookup::Found(key)) if key.len() == KEY_LEN => {
            if let Some(key_file) = read_key_file(dir)?.filter(|it| it.len() == KEY_LEN) {
                let count = reencrypt_user_data(dir, &key, &key_file)?;
                info!("Moved {count} user data files back to the encryption key file");
            } else {
                save_encryption_key(&dir.join(KEY_FILE), &key)?;
                info!("Restored the encryption key file from the keyring");
            }
        }
        Ok(KeyLookup::Locked) => bail!("The keyring that has the encryption key is locked"),
        Ok(_) => {}
        // 保管庫を使ったことがない環境では、鍵ファイルを作り直して続ける
        Err(err) => info!("Cannot look for the encryption key in the keyring: {err:#}"),
    }
    Ok(())
}

fn prepare_stored_key(dir: &Path, store: &dyn KeyStore) -> Result<Vec<u8>> {
    let _lock = lock(dir)?;
    let key_file = read_key_file(dir)?;
    let key = match store.get()? {
        // 同じ鍵が鍵ファイルにあるなら、平文で置かれていた鍵なので使わない
        KeyLookup::Found(key) if key_file.as_ref() != Some(&key) => {
            if key.len() != KEY_LEN {
                bail!("The key in the keyring has a wrong size: {}", key.len());
            }
            key
        }
        KeyLookup::Locked => bail!("The keyring is locked"),
        KeyLookup::Found(_) | KeyLookup::Missing => {
            if key_file.is_none() && has_encrypted_data(dir) {
                warn!(
                    "The key of the existing user data is not in the keyring. Creating a new one"
                );
            }
            let key = generate_encryption_key();
            store.set(&key)?;
            if store.get()? != KeyLookup::Found(key.clone()) {
                bail!("The keyring did not keep the encryption key");
            }
            info!("Stored a new encryption key in the keyring");
            key
        }
    };
    migrate_from_key_file(dir, &key)?;
    Ok(key)
}

/// 学習データを読むための鍵を探す。鍵を作ったり、学習データを移行したりはしない。
pub fn find_key() -> Result<Option<Vec<u8>>> {
    find_key_in(&crate::store::data_dir()?, &SecretService)
}

fn find_key_in(dir: &Path, store: &dyn KeyStore) -> Result<Option<Vec<u8>>> {
    let key_file = read_key_file(dir)?;
    // どちらに預ける設定でも、移行の途中では鍵ファイルの鍵で暗号化されていることがある
    let can_read = |key: &Vec<u8>| can_read_user_data(dir, key);
    if !has_encrypted_data(dir) || key_file.as_ref().is_some_and(can_read) {
        return Ok(key_file);
    }
    match store.get() {
        Ok(KeyLookup::Found(key)) => Ok(Some(key)),
        Ok(KeyLookup::Missing) => Ok(key_file),
        Ok(KeyLookup::Locked) => bail!("The keyring is locked"),
        Err(err) if key_file.is_none() => Err(err),
        Err(_) => Ok(key_file),
    }
}

fn read_key_file(dir: &Path) -> Result<Option<Vec<u8>>> {
    let path = dir.join(KEY_FILE);
    if !path.exists() {
        return Ok(None);
    }
    let key = fs::read(&path).with_context(|| format!("Cannot read {}", path.display()))?;
    Ok(Some(key))
}

/// ibus-akaza と fcitx5-akaza が同時に起動しても、別々の鍵を作らないようにする
fn lock(dir: &Path) -> Result<File> {
    fs::create_dir_all(dir)?;
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join("encryption.lock"))?;
    file.lock()?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use tempfile::TempDir;

    use libakaza::user_side_data::user_stats_utils::{
        read_user_stats_file_v2, write_user_entries_v2,
    };

    use super::*;
    use EncryptionKeyStorage::{File as KeyFile, SecretService as Keyring};

    const OLD: [u8; KEY_LEN] = [1; KEY_LEN];
    const STATS: &str = "unigram.v2.bin";

    struct FakeStore {
        /// `None` は Secret Service がないことを表す
        state: RefCell<Option<KeyLookup>>,
        can_set: bool,
    }

    impl FakeStore {
        fn new(state: Option<KeyLookup>) -> Self {
            Self {
                state: RefCell::new(state),
                can_set: true,
            }
        }
    }

    impl KeyStore for FakeStore {
        fn get(&self) -> Result<KeyLookup> {
            self.state.borrow().clone().context("not available")
        }

        fn set(&self, key: &[u8]) -> Result<()> {
            if !self.can_set {
                bail!("locked");
            }
            *self.state.borrow_mut() = Some(KeyLookup::Found(key.to_vec()));
            Ok(())
        }
    }

    fn write_stats(dir: &TempDir, key: &[u8]) {
        let path = dir.path().join(STATS);
        write_user_entries_v2(path.to_str().unwrap(), key, &[("語/ご".to_string(), 3)]).unwrap();
    }

    fn can_read_stats(dir: &TempDir, key: &[u8]) -> bool {
        let path = dir.path().join(STATS);
        read_user_stats_file_v2(path.to_str().unwrap(), key)
            .is_ok_and(|it| it == [("語/ご".to_string(), 3)])
    }

    /// 鍵ファイルを使っていた環境
    fn dir_with_key_file() -> TempDir {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join(KEY_FILE), OLD).unwrap();
        write_stats(&dir, &OLD);
        dir
    }

    fn prepare(
        storage: EncryptionKeyStorage,
        dir: &TempDir,
        store: &FakeStore,
    ) -> Result<Option<Vec<u8>>> {
        prepare_key(storage, dir.path(), store)
    }

    #[test]
    fn test_move_key_to_store() {
        let dir = dir_with_key_file();
        let store = FakeStore::new(Some(KeyLookup::Missing));

        let key = prepare(Keyring, &dir, &store).unwrap().unwrap();
        assert_ne!(key, OLD);
        assert!(can_read_stats(&dir, &key));

        // 次の起動では同じ鍵を使い、鍵ファイルを消す
        assert_eq!(prepare(Keyring, &dir, &store).unwrap().unwrap(), key);
        assert!(!dir.path().join(KEY_FILE).exists());
        assert!(can_read_stats(&dir, &key));
    }

    #[test]
    fn test_touch_nothing_while_store_is_unavailable() {
        for state in [None, Some(KeyLookup::Locked), Some(KeyLookup::Missing)] {
            let dir = dir_with_key_file();
            let store = FakeStore {
                state: RefCell::new(state.clone()),
                can_set: false,
            };
            assert!(prepare(Keyring, &dir, &store).is_err(), "{state:?}");
            assert!(can_read_stats(&dir, &OLD));
            assert_eq!(fs::read(dir.path().join(KEY_FILE)).unwrap(), OLD);
        }
    }

    /// 設定を鍵ファイルに戻し、もう一度保管庫に変えても、学習データを読める
    #[test]
    fn test_move_back_and_forth() {
        let dir = dir_with_key_file();
        let store = FakeStore::new(Some(KeyLookup::Missing));
        prepare(Keyring, &dir, &store).unwrap();
        let key = prepare(Keyring, &dir, &store).unwrap().unwrap();

        assert_eq!(prepare(KeyFile, &dir, &store).unwrap().unwrap(), key);
        assert_eq!(fs::read(dir.path().join(KEY_FILE)).unwrap(), key);
        assert!(can_read_stats(&dir, &key));

        // 平文で置かれていた鍵は使い続けない
        let new_key = prepare(Keyring, &dir, &store).unwrap().unwrap();
        assert_ne!(new_key, key);
        assert!(can_read_stats(&dir, &new_key));
    }

    /// 1 回目の起動のあとは、古い鍵ファイルが残っている。そこで設定を戻しても読める
    #[test]
    fn test_move_back_before_key_file_is_removed() {
        let dir = dir_with_key_file();
        let store = FakeStore::new(Some(KeyLookup::Missing));
        let key = prepare(Keyring, &dir, &store).unwrap().unwrap();

        // 保管庫がロックされていれば、開くまで待つ
        let locked = FakeStore::new(Some(KeyLookup::Locked));
        assert!(!needs_only_key_file(KeyFile, dir.path()));
        assert!(prepare(KeyFile, &dir, &locked).is_err());
        assert!(can_read_stats(&dir, &key));
        let found = find_key_in(dir.path(), &store).unwrap();
        assert_eq!(found, Some(key));

        let key = prepare(KeyFile, &dir, &store).unwrap().unwrap();
        assert_eq!(fs::read(dir.path().join(KEY_FILE)).unwrap(), key);
        assert!(can_read_stats(&dir, &key));

        let key = prepare(Keyring, &dir, &store).unwrap().unwrap();
        assert!(can_read_stats(&dir, &key));
    }

    #[test]
    fn test_key_file_waits_for_locked_store() {
        let dir = TempDir::new().unwrap();
        write_stats(&dir, &OLD);
        let store = FakeStore::new(Some(KeyLookup::Locked));
        assert!(prepare(KeyFile, &dir, &store).is_err());
        assert!(!dir.path().join(KEY_FILE).exists());
    }

    /// 保管庫を使ったことがなければ、これまでどおり鍵ファイルを作り直す
    #[test]
    fn test_key_file_without_store() {
        for state in [None, Some(KeyLookup::Missing)] {
            let dir = TempDir::new().unwrap();
            write_stats(&dir, &OLD);
            let key = prepare(KeyFile, &dir, &FakeStore::new(state)).unwrap();
            assert_eq!(fs::read(dir.path().join(KEY_FILE)).ok(), key);
        }
    }

    #[test]
    fn test_find_key_changes_nothing() {
        let dir = dir_with_key_file();
        let find = |state| find_key_in(dir.path(), &FakeStore::new(state));
        for state in [None, Some(KeyLookup::Missing), Some(KeyLookup::Locked)] {
            assert_eq!(find(state).unwrap(), Some(OLD.to_vec()));
        }
        assert!(can_read_stats(&dir, &OLD));

        fs::remove_file(dir.path().join(KEY_FILE)).unwrap();
        let key = vec![2; KEY_LEN];
        assert_eq!(
            find(Some(KeyLookup::Found(key.clone()))).unwrap(),
            Some(key)
        );
        assert!(find(Some(KeyLookup::Locked)).is_err());
        assert!(find(None).is_err());
        assert!(!dir.path().join(KEY_FILE).exists());
    }
}
