use std::ffi::{CStr, CString, c_char, c_void};
use std::os::unix::ffi::OsStrExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::ptr;

use log::error;

use akaza_session::input_mode::{InputMode, get_all_input_modes};
use akaza_session::{CandidateList, Frontend, Preedit, Session, key};

use crate::host::{Host, Status};
use crate::logger;

/// 表示の更新と確定を C++ に伝える関数。`addon/akaza.h` の `AkazaUi` と同じ並びにする。
///
/// 渡す文字列は、関数から戻るまで有効。
#[repr(C)]
pub struct AkazaUi {
    context: *mut c_void,
    is_private: bool,
    commit_text: unsafe extern "C" fn(*mut c_void, *const c_char),
    update_preedit: unsafe extern "C" fn(*mut c_void, *const c_char),
    update_auxiliary_text: unsafe extern "C" fn(*mut c_void, *const c_char),
    update_candidates: unsafe extern "C" fn(*mut c_void, *const *const c_char, usize, usize, usize),
    update_input_mode: unsafe extern "C" fn(*mut c_void),
}

impl Frontend for &AkazaUi {
    fn commit_text(&mut self, text: &str) {
        if !text.is_empty() {
            unsafe { (self.commit_text)(self.context, to_c_string(text).as_ptr()) };
        }
    }

    fn update_preedit(&mut self, preedit: Preedit) {
        unsafe { (self.update_preedit)(self.context, to_c_string(preedit.text).as_ptr()) };
    }

    fn hide_preedit(&mut self) {
        unsafe { (self.update_preedit)(self.context, c"".as_ptr()) };
    }

    fn update_auxiliary_text(&mut self, text: Option<&str>) {
        let text = to_c_string(text.unwrap_or_default());
        unsafe { (self.update_auxiliary_text)(self.context, text.as_ptr()) };
    }

    fn update_candidates(&mut self, candidates: &CandidateList, visible: bool) {
        let texts: Vec<_> = if visible {
            candidates
                .candidates()
                .iter()
                .map(|it| to_c_string(it))
                .collect()
        } else {
            vec![]
        };
        let pointers: Vec<_> = texts.iter().map(|it| it.as_ptr()).collect();
        unsafe {
            (self.update_candidates)(
                self.context,
                pointers.as_ptr(),
                pointers.len(),
                candidates.page_size(),
                candidates.cursor_pos(),
            )
        };
    }

    fn update_input_mode(&mut self, _input_mode: &InputMode) {
        // 切り替えはこのあとで終わるので、C++ 側は akaza_input_mode で読み直す
        unsafe { (self.update_input_mode)(self.context) };
    }
}

fn to_c_string(text: &str) -> CString {
    // NUL を含む候補は辞書の誤りでしかありえない
    CString::new(text.replace('\0', "")).unwrap_or_default()
}

/// panic を C++ に伝えない。Rust の外に出ると、fcitx5 ごと落ちる。
///
/// panic のあとは状態が壊れているかもしれないので、以後のキー入力はアプリケーションに渡す。
fn guard<T>(host: &mut Host, default: T, f: impl FnOnce(&mut Host) -> T) -> T {
    catch_unwind(AssertUnwindSafe(|| f(host))).unwrap_or_else(|_| {
        error!("akaza stopped by an internal error. Restart fcitx5 to use it again.");
        host.fail();
        default
    })
}

/// # Safety
/// `host` は `akaza_new` が返したもの、`ui` は有効な `AkazaUi` であること。
unsafe fn with_session<T>(
    host: *mut Host,
    ui: *const AkazaUi,
    default: T,
    f: impl FnOnce(&mut Session, &mut dyn Frontend) -> T,
) -> T
where
    T: Copy,
{
    let (host, mut ui) = unsafe { (&mut *host, &*ui) };
    guard(host, default, |host| match host.session() {
        Some(session) => {
            session.set_private(ui.is_private);
            f(session, &mut ui)
        }
        None => default,
    })
}

/// 読み込みを始める。失敗したら NULL を返す。
///
/// `keysym_from_name` は、`Return` のようなキー名を keysym に変換する。知らない名前には 0 を返すこと。
/// `cache_builder` は `fcitx5-akaza-build-cache` のパス。
///
/// # Safety
/// `cache_builder` は NUL で終わる文字列であること。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn akaza_new(
    keysym_from_name: unsafe extern "C" fn(*const c_char) -> u32,
    cache_builder: *const c_char,
) -> *mut Host {
    logger::init();
    let cache_builder = unsafe { CStr::from_ptr(cache_builder) };
    let cache_builder = PathBuf::from(std::ffi::OsStr::from_bytes(cache_builder.to_bytes()));
    let keysym_from_name = move |name: &str| {
        let keysym = unsafe { keysym_from_name(to_c_string(name).as_ptr()) };
        (keysym != 0).then_some(keysym)
    };
    let start = || Host::start(Box::new(keysym_from_name), cache_builder);
    match catch_unwind(AssertUnwindSafe(start)) {
        Ok(Ok(host)) => Box::into_raw(Box::new(host)),
        Ok(Err(err)) => {
            error!("Cannot start akaza: {err:#}");
            ptr::null_mut()
        }
        Err(_) => ptr::null_mut(),
    }
}

/// 学習データを保存して終わる
///
/// # Safety
/// `host` は `akaza_new` が返したもので、以後使わないこと。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn akaza_free(host: *mut Host) {
    let host = unsafe { Box::from_raw(host) };
    let _ = catch_unwind(AssertUnwindSafe(|| drop(host)));
}

/// 読み込みの状態を返す。読み込み中は、終わるまで定期的に呼ぶこと。
///
/// # Safety
/// `host` は `akaza_new` が返したものであること。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn akaza_poll(host: *mut Host) -> Status {
    guard(unsafe { &mut *host }, Status::Failed, Host::poll)
}

/// キーが押された。キーを消費したら `true` を返す。
///
/// # Safety
/// `with_session` と同じ。ほかの関数も同じ。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn akaza_press_key(
    host: *mut Host,
    ui: *const AkazaUi,
    keysym: u32,
    states: u32,
) -> bool {
    // CapsLock と NumLock は、ショートカットの判定に関係しない。
    // 残りの状態は X11 と同じ値で、fcitx5 の内部だけで使うものは除く。
    let modifiers = states
        & (key::SHIFT_MASK
            | key::CONTROL_MASK
            | key::MOD1_MASK
            | key::MOD3_MASK
            | key::MOD4_MASK
            | key::MOD5_MASK
            | key::SUPER_MASK
            | key::HYPER_MASK
            | key::META_MASK);
    unsafe {
        with_session(host, ui, false, |session, ui| {
            session.process_key_event(ui, keysym, 0, modifiers)
        })
    }
}

/// 一覧全体の `index` 番目の候補を選んで確定する
///
/// # Safety
/// `akaza_press_key` と同じ。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn akaza_commit_candidate(host: *mut Host, ui: *const AkazaUi, index: usize) {
    unsafe {
        with_session(host, ui, (), |session, ui| {
            session.commit_candidate_at(ui, index)
        })
    }
}

/// 入力中の内容を、表示しているとおりに確定する
///
/// # Safety
/// `akaza_press_key` と同じ。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn akaza_commit(host: *mut Host, ui: *const AkazaUi) {
    unsafe { with_session(host, ui, (), |session, ui| session.commit(ui)) }
}

/// 入力中の内容を捨て、直前に確定した語も忘れる。入力欄やカーソルの位置が変わったときに呼ぶ
///
/// # Safety
/// `akaza_press_key` と同じ。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn akaza_reset(host: *mut Host, ui: *const AkazaUi) {
    unsafe { with_session(host, ui, (), |session, ui| session.reset(ui)) }
}

/// 入力中の内容を確定して、入力モードを切り替える。`mode` は `addon/akaza.h` の `AkazaInputMode` の値。
///
/// # Safety
/// `akaza_press_key` と同じ。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn akaza_set_input_mode(host: *mut Host, ui: *const AkazaUi, mode: i32) {
    let Some(mode) = get_all_input_modes().iter().find(|it| it.mode_code == mode) else {
        error!("Unknown input mode: {mode}");
        return;
    };
    unsafe {
        with_session(host, ui, (), |session, ui| {
            session.commit(ui);
            session.set_input_mode(ui, mode);
        })
    }
}

/// 編集できるユーザー辞書のパスを、1 つずつ `callback` に渡す。読み込み中でも呼べる。
///
/// # Safety
/// `host` は `akaza_new` が返したものであること。渡す文字列は、`callback` から戻るまで有効。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn akaza_user_dicts(
    host: *const Host,
    context: *mut c_void,
    callback: unsafe extern "C" fn(*mut c_void, *const c_char),
) {
    for path in unsafe { &*host }.user_dicts() {
        unsafe { callback(context, to_c_string(path).as_ptr()) };
    }
}

/// 入力モードの番号を返す。値は `addon/akaza.h` の `AkazaInputMode` と同じ。読み込み中は -1 を返す。
///
/// # Safety
/// `host` は `akaza_new` が返したものであること。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn akaza_input_mode(host: *mut Host) -> i32 {
    let host = unsafe { &mut *host };
    host.session().map_or(-1, |it| it.input_mode().mode_code)
}
