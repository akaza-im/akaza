use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;

use ibus_sys::core::to_gboolean;
use ibus_sys::engine::{IBusEngine, ibus_engine_register_properties, ibus_engine_update_property};
use ibus_sys::glib::{g_object_ref_sink, gchar, gpointer};
use ibus_sys::prop_list::{IBusPropList, ibus_prop_list_append, ibus_prop_list_new};
use ibus_sys::property::{
    IBusPropState_PROP_STATE_CHECKED, IBusPropState_PROP_STATE_UNCHECKED,
    IBusPropType_PROP_TYPE_MENU, IBusPropType_PROP_TYPE_NORMAL, IBusPropType_PROP_TYPE_RADIO,
    IBusProperty, ibus_property_new, ibus_property_set_label, ibus_property_set_state,
    ibus_property_set_sub_props, ibus_property_set_symbol,
};
use ibus_sys::text::{IBusText, StringExt};
use libakaza::config::{Config, DictConfig, DictEncoding, DictType, DictUsage};

use crate::input_mode::{InputMode, get_all_input_modes};

type InitPropsResult = (
    *mut IBusProperty,
    *mut IBusPropList,
    HashMap<String, *mut IBusProperty>,
    HashMap<String, String>,
);

pub struct PropController {
    prop_list: *mut IBusPropList,
    /// input mode のメニューの親プロパティ。
    input_mode_prop: *mut IBusProperty,
    /// メニューの input mode ごとのメニュープロパティたち。
    prop_dict: HashMap<String, *mut IBusProperty>,
    /// user dict menu items (prop_name -> path).
    user_dict_map: HashMap<String, String>,
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
impl PropController {
    pub fn new(initial_input_mode: InputMode, config: Config) -> Result<Self> {
        let (input_mode_prop, prop_list, prop_dict, user_dict_map) =
            Self::init_props(initial_input_mode, config)?;

        Ok(PropController {
            prop_list,
            input_mode_prop,
            prop_dict,
            user_dict_map,
        })
    }

    /// ibus の do_focus_in のときに呼ばれる。
    pub fn do_focus_in(&self, engine: *mut IBusEngine) {
        unsafe {
            ibus_engine_register_properties(engine, self.prop_list);
        }
    }

    /// タスクメニューからポップアップして選べるメニューを構築する。
    ///
    /// * `initial_input_mode`: 初期状態の input_mode
    fn init_props(initial_input_mode: InputMode, config: Config) -> Result<InitPropsResult> {
        unsafe {
            let prop_list =
                g_object_ref_sink(ibus_prop_list_new() as gpointer) as *mut IBusPropList;

            let input_mode_prop = g_object_ref_sink(ibus_property_new(
                c"InputMode".as_ptr() as *const gchar,
                IBusPropType_PROP_TYPE_MENU,
                format!("入力モード: {}", initial_input_mode.symbol).to_ibus_text(),
                c"".as_ptr() as *const gchar,
                "Switch input mode".to_ibus_text(),
                to_gboolean(true),
                to_gboolean(true),
                IBusPropState_PROP_STATE_UNCHECKED,
                std::ptr::null_mut(),
            ) as gpointer) as *mut IBusProperty;
            ibus_prop_list_append(prop_list, input_mode_prop);

            let props = g_object_ref_sink(ibus_prop_list_new() as gpointer) as *mut IBusPropList;
            let mut prop_map: HashMap<String, *mut IBusProperty> = HashMap::new();
            for input_mode in get_all_input_modes() {
                let prop = g_object_ref_sink(ibus_property_new(
                    (input_mode.prop_name.to_string() + "\0").as_ptr() as *const gchar,
                    IBusPropType_PROP_TYPE_RADIO,
                    input_mode.label.to_ibus_text(),
                    c"".as_ptr() as *const gchar,
                    std::ptr::null_mut() as *mut IBusText,
                    to_gboolean(true),
                    to_gboolean(true),
                    if input_mode.mode_code == initial_input_mode.mode_code {
                        IBusPropState_PROP_STATE_CHECKED
                    } else {
                        IBusPropState_PROP_STATE_UNCHECKED
                    },
                    std::ptr::null_mut(),
                ) as gpointer) as *mut IBusProperty;
                prop_map.insert(input_mode.prop_name.to_string(), prop);
                ibus_prop_list_append(props, prop);
            }
            ibus_property_set_sub_props(input_mode_prop, props);

            // ユーザー辞書
            let user_dict_map = Self::build_user_dict(prop_list, config)?;

            // 設定ファイルを開くというやつ
            Self::build_preference_menu(prop_list);

            Ok((input_mode_prop, prop_list, prop_map, user_dict_map))
        }
    }

    unsafe fn build_user_dict(
        prop_list: *mut IBusPropList,
        config: Config,
    ) -> Result<HashMap<String, String>> {
        unsafe {
            let user_dict_prop = g_object_ref_sink(ibus_property_new(
                c"UserDict".as_ptr() as *const gchar,
                IBusPropType_PROP_TYPE_MENU,
                "ユーザー辞書".to_ibus_text(),
                c"".as_ptr() as *const gchar,
                "User dict".to_ibus_text(),
                to_gboolean(true),
                to_gboolean(true),
                IBusPropState_PROP_STATE_UNCHECKED,
                std::ptr::null_mut(),
            ) as gpointer) as *mut IBusProperty;
            ibus_prop_list_append(prop_list, user_dict_prop);

            let props = g_object_ref_sink(ibus_prop_list_new() as gpointer) as *mut IBusPropList;
            let mut user_dict_map = HashMap::new();
            for (idx, dict) in Self::find_user_dicts(config)?.into_iter().enumerate() {
                let label = Path::new(&dict.path)
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| dict.path.clone());
                let prop_name = format!("UserDict.{idx}");
                let prop = g_object_ref_sink(ibus_property_new(
                    (prop_name.clone() + "\0").as_ptr() as *const gchar,
                    IBusPropType_PROP_TYPE_NORMAL,
                    label.to_ibus_text(),
                    c"".as_ptr() as *const gchar,
                    std::ptr::null_mut() as *mut IBusText,
                    to_gboolean(true),
                    to_gboolean(true),
                    IBusPropState_PROP_STATE_UNCHECKED,
                    std::ptr::null_mut(),
                ) as gpointer) as *mut IBusProperty;
                ibus_prop_list_append(props, prop);
                user_dict_map.insert(prop_name, dict.path);
            }
            ibus_property_set_sub_props(user_dict_prop, props);
            Ok(user_dict_map)
        }
    }

    fn find_user_dicts(config: Config) -> anyhow::Result<Vec<DictConfig>> {
        let base = xdg::BaseDirectories::with_prefix("akaza")?;
        let userdict_dir = base.create_data_directory("userdict")?;
        let data_dir = base.create_data_directory("")?;
        let default_user_dict = data_dir.join("SKK-JISYO.user");
        let dicts = config
            .engine
            .dicts
            .iter()
            .filter(|f| f.path.contains(&userdict_dir.to_string_lossy().to_string()))
            .cloned()
            .collect::<Vec<_>>();

        if dicts.is_empty() {
            return Ok(vec![DictConfig {
                path: default_user_dict.to_string_lossy().to_string(),
                encoding: DictEncoding::Utf8,
                dict_type: DictType::SKK,
                usage: DictUsage::Normal,
            }]);
        }

        Ok(dicts)
    }

    unsafe fn build_preference_menu(prop_list: *mut IBusPropList) {
        unsafe {
            let preference_prop = g_object_ref_sink(ibus_property_new(
                c"PrefPane".as_ptr() as *const gchar,
                IBusPropType_PROP_TYPE_NORMAL,
                "設定".to_ibus_text(),
                c"".as_ptr() as *const gchar,
                "Preference".to_ibus_text(),
                to_gboolean(true),
                to_gboolean(true),
                IBusPropState_PROP_STATE_UNCHECKED,
                std::ptr::null_mut(),
            ) as gpointer) as *mut IBusProperty;
            ibus_prop_list_append(prop_list, preference_prop);
        }
    }

    /// input_mode の切り替え時に実行される処理
    pub fn set_input_mode(&self, input_mode: &InputMode, engine: *mut IBusEngine) {
        // メニューの親項目のラベルを変更したい。
        unsafe {
            ibus_property_set_symbol(self.input_mode_prop, input_mode.symbol.to_ibus_text());
            ibus_property_set_label(
                self.input_mode_prop,
                format!("入力モード: {}", input_mode.symbol).to_ibus_text(),
            );
            ibus_engine_update_property(engine, self.input_mode_prop);
        }

        // 有効化する input mode だけをチェックし、他は外す。
        for (prop_name, property) in &self.prop_dict {
            let state = if prop_name == input_mode.prop_name {
                IBusPropState_PROP_STATE_CHECKED
            } else {
                IBusPropState_PROP_STATE_UNCHECKED
            };
            unsafe {
                ibus_property_set_state(*property, state);
                ibus_engine_update_property(engine, *property);
            }
        }
    }

    pub fn user_dict_path(&self, prop_name: &str) -> Option<&String> {
        self.user_dict_map.get(prop_name)
    }
}
