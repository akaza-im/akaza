use std::ffi::CString;
use std::process::Command;

use anyhow::Result;
use log::{error, info, trace, warn};

use akaza_session::input_mode::get_input_mode_from_prop_name;
use akaza_session::{Frontend, Session};
use ibus_sys::engine::{IBUS_INPUT_HINT_PRIVATE, IBusEngine, ibus_engine_get_content_type};
use ibus_sys::glib::guint;
use ibus_sys::ibus_key::IBUS_KEY_VoidSymbol;
use ibus_sys::keys::ibus_keyval_from_name;
use ibus_sys::lookup_table::IBusLookupTable;
use ibus_sys::property::IBusPropState_PROP_STATE_CHECKED;
use libakaza::config::Config;
use libakaza::engine::base::HenkanEngine;

use crate::ibus_frontend::IBusFrontend;
use crate::ui::prop_controller::PropController;

/// IBus からの呼び出しを [`Session`] につなぐ。IBus のメニューの処理も受け持つ。
pub struct AkazaContext {
    session: Session,
    lookup_table: IBusLookupTable,
    prop_controller: PropController,
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
impl AkazaContext {
    pub fn new(engine: Box<dyn HenkanEngine>, config: Config) -> Result<Self> {
        let session = Session::new(engine, &config, keyval_from_name)?;
        Ok(AkazaContext {
            // 大きさと位置は、候補を更新するたびに Session の状態に合わせる
            lookup_table: IBusLookupTable::new(10, 0, 1, 1),
            prop_controller: PropController::new(session.input_mode(), config)?,
            session,
        })
    }

    fn with_session<T>(
        &mut self,
        engine: *mut IBusEngine,
        f: impl FnOnce(&mut Session, &mut dyn Frontend) -> T,
    ) -> T {
        self.session.set_private(is_private_field(engine));
        // SAFETY: engine は IBus がコールバックに渡したもので、コールバックから戻るまで有効
        let mut ui =
            unsafe { IBusFrontend::new(engine, &mut self.lookup_table, &self.prop_controller) };
        f(&mut self.session, &mut ui)
    }

    pub fn process_key_event(
        &mut self,
        engine: *mut IBusEngine,
        keyval: guint,
        keycode: guint,
        modifiers: guint,
    ) -> bool {
        self.with_session(engine, |session, ui| {
            session.process_key_event(ui, keyval, keycode, modifiers)
        })
    }

    pub fn do_candidate_clicked(
        &mut self,
        engine: *mut IBusEngine,
        index: guint,
        _button: guint,
        _state: guint,
    ) {
        self.with_session(engine, |session, ui| {
            session.click_candidate(ui, index as usize)
        });
    }

    /// 直前に確定した語を忘れ、次の変換を文頭から始まるものとして扱う。
    pub fn clear_left_context(&mut self) {
        self.session.clear_left_context();
    }

    pub fn do_focus_in(&mut self, engine: *mut IBusEngine) {
        trace!("do_focus_in");
        self.clear_left_context();
        self.prop_controller.do_focus_in(engine);
    }

    /// Set props
    pub fn do_property_activate(
        &mut self,
        engine: *mut IBusEngine,
        prop_name: String,
        prop_state: guint,
    ) {
        info!("do_property_activate: {}, {}", prop_name, prop_state);
        if prop_name == "PrefPane" {
            info!("PrefPane matched. Attempting to launch akaza-conf...");
            let which_result = Command::new("which").arg("akaza-conf").output();
            match &which_result {
                Ok(output) => {
                    info!(
                        "which akaza-conf: status={}, stdout={}, stderr={}",
                        output.status,
                        String::from_utf8_lossy(&output.stdout).trim(),
                        String::from_utf8_lossy(&output.stderr).trim()
                    );
                }
                Err(e) => {
                    warn!("which akaza-conf failed: {}", e);
                }
            }
            info!("Launching akaza-conf process...");
            match Command::new("akaza-conf").spawn() {
                Ok(child) => {
                    info!("akaza-conf process spawned: pid={}", child.id());
                }
                Err(e) => {
                    error!("akaza-conf launch failed: {}", e);
                }
            }
        } else if prop_state == IBusPropState_PROP_STATE_CHECKED
            && prop_name.starts_with("InputMode.")
        {
            self.input_mode_activate(engine, prop_name);
        } else if prop_name.starts_with("UserDict.") {
            info!("Starting UserDict. operation");
            let Some(dict_path) = self.prop_controller.user_dict_path(&prop_name) else {
                warn!("Unknown user dict prop_name: {}", prop_name);
                return;
            };
            info!("Edit the {}", dict_path);

            // akaza-dict は別プロセスで起動し、辞書GUIの不具合が IME 本体のクラッシュに
            // 波及しないようにする（プロセス分離）。
            info!("Launching akaza-dict process...");
            match Command::new("akaza-dict").arg(dict_path).spawn() {
                Ok(child) => {
                    info!("akaza-dict process spawned: pid={}", child.id());
                }
                Err(e) => {
                    error!("akaza-dict launch failed: {}", e);
                }
            }
        }
    }

    fn input_mode_activate(&mut self, engine: *mut IBusEngine, prop_name: String) {
        match get_input_mode_from_prop_name(prop_name.as_str()) {
            Ok(input_mode) => {
                self.with_session(engine, |session, ui| {
                    session.set_input_mode(ui, &input_mode)
                });
            }
            _ => {
                warn!("Unknown prop_name: {}", prop_name);
            }
        }
    }
}

/// アプリケーションが、入力した内容を学習しないように求めている入力欄か
fn is_private_field(engine: *mut IBusEngine) -> bool {
    let (mut purpose, mut hints) = (0, 0);
    // SAFETY: engine は IBus がコールバックに渡したもので、コールバックから戻るまで有効
    unsafe { ibus_engine_get_content_type(engine, &mut purpose, &mut hints) };
    hints & IBUS_INPUT_HINT_PRIVATE != 0
}

fn keyval_from_name(name: &str) -> Option<u32> {
    let name = CString::new(name).ok()?;
    let keyval = unsafe { ibus_keyval_from_name(name.as_ptr()) };
    (keyval != IBUS_KEY_VoidSymbol).then_some(keyval)
}

impl Drop for AkazaContext {
    fn drop(&mut self) {
        warn!("Dropping AkazaContext");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_keyval_from_name() {
        assert_eq!(keyval_from_name("a"), Some('a' as u32));
        assert_eq!(keyval_from_name("Return"), Some(0xff0d));
        assert_eq!(keyval_from_name("ThisIsNotAValidKeyName12345"), None);
        assert_eq!(keyval_from_name("a\0"), None);
    }
}
