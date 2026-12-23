//! 変換エンジンの読み込みと、IBus からの呼び出しの受け口。
//!
//! 辞書キャッシュの作り直しには数秒かかる。その間 IBus への登録を遅らせると、デスクトップ環境が
//! エンジンの起動を待ち、キー入力が止まってしまう。そこで先に登録し、準備ができるまでは
//! キー入力をそのままアプリケーションに渡す。設計の経緯は `docs/adr/0011-register-before-dict-cache.md`。

use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::{Error, Result};
use log::{error, info, warn};

use ibus_sys::core::to_gboolean;
use ibus_sys::engine::{
    IBusEngine, ibus_engine_hide_auxiliary_text, ibus_engine_update_auxiliary_text,
};
use ibus_sys::glib::{g_object_ref, g_object_unref, gpointer, guint};
use ibus_sys::text::StringExt;
use libakaza::config::Config;
use libakaza::dict::cache_process::CacheProcess;
use libakaza::engine::bigram_word_viterbi_engine::BigramWordViterbiEngineBuilder;
use libakaza::user_side_data::user_data::UserData;

use crate::context::AkazaContext;

const LOADING_MESSAGE: &str = "Akaza: 辞書を準備中…";

pub struct EngineHost {
    state: State,
    user_data: Arc<Mutex<UserData>>,
    started_at: Instant,
}

enum State {
    /// 子プロセスが辞書キャッシュを作っている
    Loading {
        process: CacheProcess,
        config: Config,
        focused: FocusedEngine,
    },
    Ready(Box<AkazaContext>),
    /// エンジンを読み込めなかった。エラーは [`EngineHost::into_result`] で取り出す
    Failed(Error),
}

/// [`EngineHost::poll`] の結果
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Progress {
    Loading,
    Ready,
    Failed,
}

impl EngineHost {
    /// 辞書キャッシュが最新なら、エンジンを読み込んでから戻る。
    /// 古ければ子プロセスで作り始め、終わるのを待たずに戻る。
    pub fn start(config: Config, user_data: Arc<Mutex<UserData>>) -> Result<Self> {
        let started_at = Instant::now();
        let process = BigramWordViterbiEngineBuilder::new(config.engine.clone())
            .start_cache_build()
            .unwrap_or_else(|err| {
                warn!("Cannot build dictionary cache in background: {err:?}");
                None
            });
        let state = match process {
            Some(process) => State::Loading {
                process,
                config,
                focused: FocusedEngine::default(),
            },
            None => State::Ready(Box::new(load_context(config, &user_data)?)),
        };
        let host = Self {
            state,
            user_data,
            started_at,
        };
        if !host.is_loading() {
            host.log_initialized();
        }
        Ok(host)
    }

    pub fn is_loading(&self) -> bool {
        matches!(self.state, State::Loading { .. })
    }

    /// 辞書キャッシュができていれば、エンジンを読み込む。まだなら何もしない。
    pub fn poll(&mut self) -> Progress {
        let cache_built = match &mut self.state {
            State::Ready(_) => return Progress::Ready,
            State::Failed(_) => return Progress::Failed,
            State::Loading { process, .. } => match process.try_wait() {
                Ok(None) => return Progress::Loading,
                Ok(Some(())) => true,
                Err(err) => {
                    error!("Cannot build dictionary cache: {err:?}");
                    false
                }
            },
        };

        // load_context が失敗したときは、下で Failed の中身を差し替える
        let loading = std::mem::replace(&mut self.state, State::Failed(Error::msg("not loaded")));
        let State::Loading {
            mut config,
            focused,
            ..
        } = loading
        else {
            unreachable!("checked above");
        };
        if !cache_built {
            // もう一度子プロセスで作っても失敗する見込みが高いので、キャッシュなしで読み込む
            config.engine.dict_cache = false;
        }

        match load_context(config, &self.user_data) {
            Ok(mut context) => {
                if let Some(engine) = focused.get() {
                    unsafe { ibus_engine_hide_auxiliary_text(engine) };
                    // 読み込み中に受け取った focus_in の分
                    context.do_focus_in(engine);
                }
                self.state = State::Ready(Box::new(context));
                self.log_initialized();
                Progress::Ready
            }
            Err(err) => {
                self.state = State::Failed(err);
                Progress::Failed
            }
        }
    }

    /// エンジンを読み込めなかったときに、その理由を返す
    pub fn into_result(self) -> Result<()> {
        match self.state {
            State::Failed(err) => Err(err),
            _ => Ok(()),
        }
    }

    /// 準備ができていれば変換の処理を返す
    pub fn context(&mut self) -> Option<&mut AkazaContext> {
        match &mut self.state {
            State::Ready(context) => Some(context),
            _ => None,
        }
    }

    /// 準備中は `false` を返し、キー入力をアプリケーションに渡す
    pub fn process_key_event(
        &mut self,
        engine: *mut IBusEngine,
        keyval: guint,
        keycode: guint,
        modifiers: guint,
    ) -> bool {
        self.context()
            .is_some_and(|context| context.process_key_event(engine, keyval, keycode, modifiers))
    }

    /// # Safety
    /// `engine` は有効な IBusEngine を指していること。
    pub unsafe fn focus_in(&mut self, engine: *mut IBusEngine) {
        match &mut self.state {
            State::Ready(context) => context.do_focus_in(engine),
            State::Loading { focused, .. } => unsafe {
                focused.set(engine);
                ibus_engine_update_auxiliary_text(
                    engine,
                    LOADING_MESSAGE.to_ibus_text(),
                    to_gboolean(true),
                );
            },
            State::Failed(_) => {}
        }
    }

    /// アプリケーションが入力の状態をリセットしたとき。
    ///
    /// マウスでカーソルを動かしたときなどに届く。
    pub fn reset(&mut self) {
        if let Some(context) = self.context() {
            context.clear_left_context();
        }
    }

    fn log_initialized(&self) {
        info!(
            "Initialized ibus-akaza engine in {} milliseconds.",
            self.started_at.elapsed().as_millis()
        );
    }
}

fn load_context(config: Config, user_data: &Arc<Mutex<UserData>>) -> Result<AkazaContext> {
    let engine = BigramWordViterbiEngineBuilder::new(config.engine.clone())
        .user_data(user_data.clone())
        .build()?;
    AkazaContext::new(Box::new(engine), config)
}

/// 最後にフォーカスを受け取った IBusEngine。
///
/// 準備ができる前に IBus 側で破棄されることがあるので、参照カウントを持っておく。
#[derive(Default)]
struct FocusedEngine(Option<*mut IBusEngine>);

impl FocusedEngine {
    /// # Safety
    /// `engine` は有効な IBusEngine を指していること。
    unsafe fn set(&mut self, engine: *mut IBusEngine) {
        let engine = unsafe { g_object_ref(engine as gpointer) } as *mut IBusEngine;
        // 古い方は drop で参照が外れる
        *self = Self(Some(engine));
    }

    fn get(&self) -> Option<*mut IBusEngine> {
        self.0
    }
}

impl Drop for FocusedEngine {
    fn drop(&mut self) {
        if let Some(engine) = self.0 {
            unsafe { g_object_unref(engine as gpointer) };
        }
    }
}
