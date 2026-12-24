//! テスト用の最小限の IBus クライアント
//!
//! アプリケーションの代わりに入力コンテキストを作り、キーを送って、
//! エンジンから届く preedit と確定文字列を受け取る。
//!
//! `ibus_bus_new()` はプロセス内で 1 つの接続を使い回すため、テストごとに別の
//! ibus-daemon へつなげない。そこで接続だけは GDBus で直接行う。

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use ibus_sys::core::ibus_init;
use ibus_sys::keys::ibus_keyval_from_name;
use ibus_sys::text::IBusText;

const IBUS_NAME: &CStr = c"org.freedesktop.IBus";
const IBUS_PATH: &CStr = c"/org/freedesktop/IBus";

const G_DBUS_CONNECTION_FLAGS_AUTHENTICATION_CLIENT: c_uint = 1 << 0;
const G_DBUS_CONNECTION_FLAGS_MESSAGE_BUS_CONNECTION: c_uint = 1 << 3;
const G_SIGNAL_MATCH_DATA: c_uint = 1 << 4;

const IBUS_CAP_PREEDIT_TEXT: u32 = 1 << 0;
const IBUS_CAP_FOCUS: u32 = 1 << 3;

pub const IBUS_INPUT_PURPOSE_FREE_FORM: u32 = 0;
pub const IBUS_INPUT_PURPOSE_PASSWORD: u32 = 8;
pub const IBUS_INPUT_PURPOSE_PIN: u32 = 9;

pub const IBUS_INPUT_HINT_NONE: u32 = 0;

/// 入力コンテキストの作成やエンジンの起動を待つ上限 (ミリ秒)
const CALL_TIMEOUT_MS: c_int = 30_000;

#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: *mut c_char,
}

unsafe extern "C" {
    fn g_error_free(error: *mut GError);
    fn g_object_unref(object: *mut c_void);
    fn g_main_context_iteration(context: *mut c_void, may_block: c_int) -> c_int;
    fn g_signal_connect_data(
        instance: *mut c_void,
        signal: *const c_char,
        handler: *const c_void,
        data: *mut c_void,
        destroy_data: *const c_void,
        flags: c_uint,
    ) -> std::ffi::c_ulong;
    fn g_signal_handlers_disconnect_matched(
        instance: *mut c_void,
        mask: c_uint,
        signal_id: c_uint,
        detail: u32,
        closure: *mut c_void,
        func: *mut c_void,
        data: *mut c_void,
    ) -> c_uint;
    fn g_variant_new(format: *const c_char, ...) -> *mut c_void;
    fn g_variant_get(value: *mut c_void, format: *const c_char, ...);
    fn g_variant_unref(value: *mut c_void);
    fn g_free(mem: *mut c_void);
    fn g_dbus_connection_new_for_address_sync(
        address: *const c_char,
        flags: c_uint,
        observer: *mut c_void,
        cancellable: *mut c_void,
        error: *mut *mut GError,
    ) -> *mut c_void;
    fn g_dbus_connection_call_sync(
        connection: *mut c_void,
        bus_name: *const c_char,
        object_path: *const c_char,
        interface_name: *const c_char,
        method_name: *const c_char,
        parameters: *mut c_void,
        reply_type: *const c_void,
        flags: c_uint,
        timeout_msec: c_int,
        cancellable: *mut c_void,
        error: *mut *mut GError,
    ) -> *mut c_void;

    fn ibus_text_get_text(text: *mut IBusText) -> *const c_char;
    fn ibus_input_context_new(
        path: *const c_char,
        connection: *mut c_void,
        cancellable: *mut c_void,
        error: *mut *mut GError,
    ) -> *mut c_void;
    fn ibus_input_context_set_capabilities(context: *mut c_void, capabilities: u32);
    fn ibus_input_context_focus_in(context: *mut c_void);
    fn ibus_input_context_set_content_type(context: *mut c_void, purpose: u32, hints: u32);
    fn ibus_input_context_focus_out(context: *mut c_void);
    fn ibus_input_context_reset(context: *mut c_void);
    fn ibus_input_context_process_key_event(
        context: *mut c_void,
        keyval: u32,
        keycode: u32,
        state: u32,
    ) -> c_int;
}

/// エンジンから届いた内容
#[derive(Debug, Default, Clone)]
pub struct Received {
    /// 確定した文字列をつなげたもの
    pub committed: String,
    /// いま表示されている未確定文字列
    pub preedit: String,
}

unsafe extern "C" fn on_commit_text(_: *mut c_void, text: *mut IBusText, data: *mut c_void) {
    unsafe {
        let received = &*(data as *const RefCell<Received>);
        received.borrow_mut().committed += &text_to_string(text);
    }
}

unsafe extern "C" fn on_update_preedit_text(
    _: *mut c_void,
    text: *mut IBusText,
    _cursor_pos: c_uint,
    visible: c_int,
    data: *mut c_void,
) {
    unsafe {
        let received = &*(data as *const RefCell<Received>);
        received.borrow_mut().preedit = if visible != 0 {
            text_to_string(text)
        } else {
            String::new()
        };
    }
}

unsafe extern "C" fn on_hide_preedit_text(_: *mut c_void, data: *mut c_void) {
    unsafe {
        let received = &*(data as *const RefCell<Received>);
        received.borrow_mut().preedit.clear();
    }
}

unsafe fn text_to_string(text: *mut IBusText) -> String {
    unsafe {
        CStr::from_ptr(ibus_text_get_text(text))
            .to_string_lossy()
            .into_owned()
    }
}

/// GError の内容を取り出して解放する
unsafe fn take_error(error: *mut GError) -> String {
    unsafe {
        if error.is_null() {
            return "unknown error".to_string();
        }
        let message = CStr::from_ptr((*error).message)
            .to_string_lossy()
            .into_owned();
        g_error_free(error);
        message
    }
}

pub struct IBusClient {
    connection: *mut c_void,
    context: *mut c_void,
    // コールバックにアドレスを渡すので Box に入れて動かないようにする
    received: Box<RefCell<Received>>,
}

impl IBusClient {
    /// ibus-daemon に接続し、フォーカスの当たった入力コンテキストを作る
    pub fn connect(address: &str) -> Result<Self> {
        let address = CString::new(address)?;
        unsafe {
            // 受け取った IBusText などを復元できるように、libibus の型を登録する
            ibus_init();

            let mut error = null_mut();
            let connection = g_dbus_connection_new_for_address_sync(
                address.as_ptr(),
                G_DBUS_CONNECTION_FLAGS_AUTHENTICATION_CLIENT
                    | G_DBUS_CONNECTION_FLAGS_MESSAGE_BUS_CONNECTION,
                null_mut(),
                null_mut(),
                &mut error,
            );
            if connection.is_null() {
                bail!("Cannot connect to ibus-daemon: {}", take_error(error));
            }
            // 以降で失敗しても Drop で接続を解放できるように、先に作っておく
            let mut client = IBusClient {
                connection,
                context: null_mut(),
                received: Box::default(),
            };

            let reply = client.call(
                IBUS_PATH,
                IBUS_NAME,
                c"CreateInputContext",
                g_variant_new(c"(s)".as_ptr(), c"akaza-e2e".as_ptr()),
            )?;
            let mut path: *mut c_char = null_mut();
            g_variant_get(reply, c"(o)".as_ptr(), &mut path as *mut *mut c_char);
            g_variant_unref(reply);

            let mut error = null_mut();
            client.context = ibus_input_context_new(path, connection, null_mut(), &mut error);
            g_free(path as *mut c_void);
            if client.context.is_null() {
                bail!("Cannot create input context: {}", take_error(error));
            }

            client.connect_signal(c"commit-text", on_commit_text as *const c_void);
            client.connect_signal(
                c"update-preedit-text",
                on_update_preedit_text as *const c_void,
            );
            client.connect_signal(c"hide-preedit-text", on_hide_preedit_text as *const c_void);

            ibus_input_context_set_capabilities(
                client.context,
                IBUS_CAP_PREEDIT_TEXT | IBUS_CAP_FOCUS,
            );
            ibus_input_context_focus_in(client.context);

            // `ibus engine akaza` と同じ方法で切り替える。新しい IBus では、入力コンテキスト
            // ごとの SetEngine は既定で拒否される。
            // エンジンが起動していなければ、ibus-daemon がここで起動する
            let reply = client.call(
                IBUS_PATH,
                IBUS_NAME,
                c"SetGlobalEngine",
                g_variant_new(c"(s)".as_ptr(), c"akaza".as_ptr()),
            )?;
            g_variant_unref(reply);

            Ok(client)
        }
    }

    unsafe fn call(
        &self,
        path: &CStr,
        interface: &CStr,
        method: &CStr,
        parameters: *mut c_void,
    ) -> Result<*mut c_void> {
        unsafe {
            let mut error = null_mut();
            let reply = g_dbus_connection_call_sync(
                self.connection,
                IBUS_NAME.as_ptr(),
                path.as_ptr(),
                interface.as_ptr(),
                method.as_ptr(),
                parameters,
                null(),
                0,
                CALL_TIMEOUT_MS,
                null_mut(),
                &mut error,
            );
            if reply.is_null() {
                bail!("{} failed: {}", method.to_string_lossy(), take_error(error));
            }
            Ok(reply)
        }
    }

    fn callback_data(&self) -> *mut c_void {
        &*self.received as *const RefCell<Received> as *mut c_void
    }

    unsafe fn connect_signal(&self, signal: &CStr, handler: *const c_void) {
        unsafe {
            g_signal_connect_data(
                self.context,
                signal.as_ptr(),
                handler,
                self.callback_data(),
                null(),
                0,
            );
        }
    }

    /// キーを 1 つ送る。IME がキーを消費したら true を返す
    pub fn send_key(&self, name: &str) -> bool {
        self.send_key_with_modifiers(name, 0)
    }

    /// 修飾キー (`IBusModifierType`) を押しながらキーを送る
    pub fn send_key_with_modifiers(&self, name: &str, modifiers: u32) -> bool {
        let c_name = CString::new(name).unwrap();
        unsafe {
            let keyval = ibus_keyval_from_name(c_name.as_ptr());
            ibus_input_context_process_key_event(self.context, keyval, 0, modifiers) != 0
        }
    }

    /// 入力欄の種類 (`IBUS_INPUT_PURPOSE_*`) と補足 (`IBUS_INPUT_HINT_*`) を伝える
    pub fn set_content_type(&self, purpose: u32, hints: u32) {
        unsafe { ibus_input_context_set_content_type(self.context, purpose, hints) }
    }

    /// フォーカスを外して、戻す
    pub fn refocus(&self) {
        unsafe {
            ibus_input_context_focus_out(self.context);
            ibus_input_context_focus_in(self.context);
        }
    }

    /// 入力の状態をリセットする。アプリケーションは、マウスでカーソルを動かしたときなどに呼ぶ
    pub fn reset(&self) {
        unsafe { ibus_input_context_reset(self.context) }
    }

    /// 条件を満たすまで、エンジンからの通知を待つ。最後に受け取っていた内容を返す
    pub fn wait_until(&self, timeout: Duration, condition: impl Fn(&Received) -> bool) -> Received {
        let deadline = Instant::now() + timeout;
        loop {
            while unsafe { g_main_context_iteration(null_mut(), 0) } != 0 {}
            let received = self.received.borrow().clone();
            if condition(&received) || Instant::now() >= deadline {
                return received;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for IBusClient {
    fn drop(&mut self) {
        unsafe {
            if !self.context.is_null() {
                g_signal_handlers_disconnect_matched(
                    self.context,
                    G_SIGNAL_MATCH_DATA,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    self.callback_data(),
                );
                g_object_unref(self.context);
            }
            g_object_unref(self.connection);
        }
    }
}
