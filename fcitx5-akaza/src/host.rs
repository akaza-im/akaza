use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Error, Result};
use log::{error, warn};

use akaza_session::Session;
use akaza_session::user_dict::{add_default_user_dict, find_user_dicts};
use libakaza::config::Config;
use libakaza::dict::cache_process::{self, CacheProcess};
use libakaza::engine::bigram_word_viterbi_engine::BigramWordViterbiEngineBuilder;
use libakaza::user_side_data::encryption_key::load_or_create_default_encryption_key;
use libakaza::user_side_data::user_data::UserData;

use crate::user_data_saver::UserDataSaver;

pub(crate) type KeysymFromName = Box<dyn Fn(&str) -> Option<u32>>;

/// 変換エンジンを読み込み、[`Session`] を持つ。
///
/// 辞書キャッシュの作り直しには数秒かかる。その間 fcitx5 を止めないように、子プロセスで作り、
/// できあがるまではキー入力を受け取らない。
pub(crate) struct Host {
    state: State,
    user_data: Arc<Mutex<UserData>>,
    keysym_from_name: KeysymFromName,
    user_dicts: Vec<String>,
    _saver: UserDataSaver,
}

enum State {
    Loading {
        process: CacheProcess,
        config: Config,
    },
    Ready(Box<Session>),
    Failed,
}

/// 値は `addon/akaza.h` の `AkazaStatus` と同じ
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Loading = 0,
    Ready = 1,
    Failed = 2,
}

impl Host {
    pub(crate) fn start(keysym_from_name: KeysymFromName, cache_builder: PathBuf) -> Result<Self> {
        cache_process::init_with_helper(cache_builder);

        let mut config = Config::load()?;
        let data_dir = xdg::BaseDirectories::with_prefix("akaza").create_data_directory("")?;
        add_default_user_dict(&mut config, &data_dir);

        let user_dicts = find_user_dicts(&config, &data_dir)
            .into_iter()
            .map(|it| it.path)
            .collect();

        let user_data = Arc::new(Mutex::new(load_user_data()));
        let process = BigramWordViterbiEngineBuilder::new(config.engine.clone())
            .start_cache_build()
            .unwrap_or_else(|err| {
                warn!("Cannot build dictionary cache in background: {err:#}");
                None
            });
        let mut host = Self {
            state: State::Failed,
            _saver: UserDataSaver::start(user_data.clone())?,
            user_data,
            keysym_from_name,
            user_dicts,
        };
        host.state = match process {
            Some(process) => State::Loading { process, config },
            None => State::Ready(Box::new(host.load_session(config)?)),
        };
        Ok(host)
    }

    /// 辞書キャッシュができていれば、エンジンを読み込む
    pub(crate) fn poll(&mut self) -> Status {
        let cache_built = match &mut self.state {
            State::Ready(_) => return Status::Ready,
            State::Failed => return Status::Failed,
            State::Loading { process, .. } => match process.try_wait() {
                Ok(None) => return Status::Loading,
                Ok(Some(())) => true,
                Err(err) => {
                    error!("Cannot build dictionary cache: {err:#}");
                    false
                }
            },
        };

        let State::Loading { mut config, .. } = std::mem::replace(&mut self.state, State::Failed)
        else {
            unreachable!("checked above");
        };
        if !cache_built {
            // もう一度子プロセスで作っても失敗する見込みが高いので、キャッシュなしで読み込む
            config.engine.dict_cache = false;
        }
        match self.load_session(config) {
            Ok(session) => {
                self.state = State::Ready(Box::new(session));
                Status::Ready
            }
            Err(err) => {
                error!("Cannot load the conversion engine: {err:#}");
                Status::Failed
            }
        }
    }

    pub(crate) fn session(&mut self) -> Option<&mut Session> {
        match &mut self.state {
            State::Ready(session) => Some(session),
            _ => None,
        }
    }

    /// メニューから編集できるユーザー辞書のパス
    pub(crate) fn user_dicts(&self) -> &[String] {
        &self.user_dicts
    }

    /// 以後のキー入力を受け取らないようにする
    pub(crate) fn fail(&mut self) {
        self.state = State::Failed;
    }

    fn load_session(&self, config: Config) -> Result<Session> {
        let engine = BigramWordViterbiEngineBuilder::new(config.engine.clone())
            .user_data(self.user_data.clone())
            .build()?;
        Session::new(Box::new(engine), &config, &self.keysym_from_name)
    }
}

fn load_user_data() -> UserData {
    let key = load_or_create_default_encryption_key()
        .inspect_err(|err: &Error| {
            warn!("Cannot load/create encryption key, user data will not be encrypted: {err:#}")
        })
        .ok();
    UserData::load_from_default_path(key.as_deref()).unwrap_or_else(|err| {
        error!("Cannot load user data: {err:#}");
        UserData::default()
    })
}
