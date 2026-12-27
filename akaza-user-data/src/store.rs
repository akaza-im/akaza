use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context, Result};
use log::{error, info, warn};

use libakaza::config::EncryptionKeyStorage;
use libakaza::user_side_data::user_data::UserData;

use crate::key::{needs_only_key_file, prepare_key};
use crate::secret_service::SecretService;

const SAVE_INTERVAL: Duration = Duration::from_secs(3);
/// 鍵を使えないとき、もう一度試すまでの間隔の上限 ([`SAVE_INTERVAL`] の何回分か)
const MAX_RETRY_TICKS: u32 = 10;

/// 学習データを読み込み、別スレッドで定期的に保存する。drop すると、最後に 1 回保存して止まる。
///
/// 鍵を使えない間は、空の学習データで始める。その間に学習した内容は保存せず、
/// 鍵を使えるようになったら、保存してあった学習データに置き換える。
pub struct UserDataStore {
    user_data: Arc<Mutex<UserData>>,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl UserDataStore {
    pub fn start(storage: EncryptionKeyStorage) -> Result<Self> {
        let dir = data_dir()?;
        let user_data = Arc::new(Mutex::new(UserData::default()));
        let mut loader = Loader {
            storage,
            loaded: false,
            ticks: 0,
            next_try: 0,
            last_error: String::new(),
        };
        // 保管庫への問い合わせは待たされることがあるので、起動を止めないように別スレッドで行う
        if needs_only_key_file(storage, &dir) {
            loader.try_load(&dir, &user_data);
        }

        let (stop, stopped) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("akaza-user-data".to_string())
            .spawn({
                let user_data = user_data.clone();
                move || {
                    loop {
                        loader.tick(&dir, &user_data);
                        let result = stopped.recv_timeout(SAVE_INTERVAL);
                        if loader.loaded {
                            save(&user_data);
                        }
                        if result != Err(RecvTimeoutError::Timeout) {
                            break;
                        }
                    }
                }
            })?;
        Ok(Self {
            user_data,
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    pub fn user_data(&self) -> Arc<Mutex<UserData>> {
        self.user_data.clone()
    }
}

impl Drop for UserDataStore {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Loader {
    storage: EncryptionKeyStorage,
    loaded: bool,
    ticks: u32,
    next_try: u32,
    last_error: String,
}

impl Loader {
    /// まだ読み込めていなければ、間隔を延ばしながら試す
    fn tick(&mut self, dir: &Path, user_data: &Mutex<UserData>) {
        if self.loaded {
            return;
        }
        if self.ticks >= self.next_try {
            self.try_load(dir, user_data);
            self.next_try = self.ticks + (self.ticks + 1).min(MAX_RETRY_TICKS);
        }
        self.ticks += 1;
    }

    fn try_load(&mut self, dir: &Path, user_data: &Mutex<UserData>) {
        let key = match prepare_key(self.storage, dir, &SecretService) {
            Ok(key) => key,
            Err(err) => {
                let message = format!("{err:#}");
                // 既定のログにも出す。同じ理由は繰り返さない
                if message != self.last_error {
                    error!(
                        "Cannot use the encryption key. Learning is paused until it is available: {message}"
                    );
                    self.last_error = message;
                }
                return;
            }
        };
        match UserData::load_from_default_path(key.as_deref()) {
            Ok(loaded) => match user_data.lock() {
                Ok(mut user_data) => user_data.replace(loaded),
                Err(_) => warn!("Cannot get mutex for loading user data"),
            },
            Err(err) => error!("Cannot load user data: {err:#}"),
        }
        if !self.last_error.is_empty() {
            info!("The encryption key is available now. Learning is resumed");
        }
        self.loaded = true;
    }
}

fn save(user_data: &Mutex<UserData>) {
    // 変更がなければ何も書かれない
    match user_data.lock() {
        Ok(mut data) => {
            if let Err(err) = data.write_user_files() {
                warn!("Cannot save user data: {err:#}");
            }
        }
        Err(_) => warn!("Cannot get mutex for saving user data"),
    }
}

pub(crate) fn data_dir() -> Result<PathBuf> {
    xdg::BaseDirectories::with_prefix("akaza")
        .get_data_home()
        .context("Cannot determine XDG data directory")
}
