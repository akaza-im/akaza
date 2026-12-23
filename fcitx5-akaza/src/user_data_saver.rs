use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::Result;
use log::warn;

use libakaza::user_side_data::user_data::UserData;

const INTERVAL: Duration = Duration::from_secs(3);

/// 学習データを別スレッドで定期的に保存する。drop すると、最後に 1 回保存して止まる。
pub(crate) struct UserDataSaver {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl UserDataSaver {
    pub(crate) fn start(user_data: Arc<Mutex<UserData>>) -> Result<Self> {
        let (stop, stopped) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("akaza-save".to_string())
            .spawn(move || {
                loop {
                    let result = stopped.recv_timeout(INTERVAL);
                    // 変更がなければ何も書かれない
                    match user_data.lock() {
                        Ok(mut data) => {
                            if let Err(err) = data.write_user_files() {
                                warn!("Cannot save user data: {err:#}");
                            }
                        }
                        Err(_) => warn!("Cannot get mutex for saving user data"),
                    }
                    if result != Err(RecvTimeoutError::Timeout) {
                        break;
                    }
                }
            })?;
        Ok(Self {
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

impl Drop for UserDataSaver {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
