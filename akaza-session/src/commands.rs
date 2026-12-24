use std::collections::HashMap;

use crate::frontend::Frontend;

use log::error;

use crate::input_mode::{
    INPUT_MODE_ALNUM, INPUT_MODE_FULLWIDTH_ALNUM, INPUT_MODE_HALFWIDTH_KATAKANA,
    INPUT_MODE_HIRAGANA, INPUT_MODE_KATAKANA,
};
use crate::session::Session;

/**
 * shortcut key を設定可能な機能。
 */
pub type Command = fn(&mut Session, &mut dyn Frontend) -> bool;

pub fn commands_map() -> HashMap<&'static str, Command> {
    let mut function_map: HashMap<&'static str, Command> = HashMap::new();

    // shorthand
    let mut register = |name: &'static str, cmd: Command| function_map.insert(name, cmd);

    register("commit_candidate", |session, ui| {
        session.commit_candidate(ui);
        true
    });
    // 無変換状態では、ひらがなに変換してコミットします
    register("commit_preedit", |session, ui| {
        session.commit_preedit(ui);
        true
    });
    // Home/End などで確定した後、キー自体はアプリケーションへ通す。
    // false を返すと process_key_event はキーを消費せずに false を返すため、
    // 確定後にカーソル移動が行われる。
    register("commit_candidate_and_pass_through", |session, ui| {
        session.commit_candidate(ui);
        false
    });
    register("commit_preedit_and_pass_through", |session, ui| {
        session.commit_preedit(ui);
        false
    });
    register("escape", |session, ui| {
        session.escape(ui);
        true
    });
    register("forget_candidate", |session, ui| {
        session.forget_candidate(ui);
        true
    });
    register("page_up", |session, ui| {
        session.page_up(ui);
        true
    });
    register("page_down", |session, ui| {
        session.page_down(ui);
        true
    });

    register("set_input_mode_hiragana", |session, ui| {
        session.set_input_mode(ui, &INPUT_MODE_HIRAGANA);
        true
    });
    register("set_input_mode_alnum", |session, ui| {
        session.set_input_mode(ui, &INPUT_MODE_ALNUM);
        true
    });
    register("set_input_mode_fullwidth_alnum", |session, ui| {
        session.set_input_mode(ui, &INPUT_MODE_FULLWIDTH_ALNUM);
        true
    });
    register("set_input_mode_katakana", |session, ui| {
        session.set_input_mode(ui, &INPUT_MODE_KATAKANA);
        true
    });
    register("set_input_mode_halfwidth_katakana", |session, ui| {
        session.set_input_mode(ui, &INPUT_MODE_HALFWIDTH_KATAKANA);
        true
    });

    register("update_candidates", |session, ui| {
        session.update_candidates(ui)
    });
    register("erase_character_before_cursor", |session, ui| {
        session.erase_character_before_cursor(ui);
        true
    });
    register("cursor_up", |session, ui| session.cursor_up(ui));
    register("cursor_down", |session, ui| session.cursor_down(ui));
    register("cursor_right", |session, ui| {
        session.cursor_right(ui);
        true
    });
    register("cursor_left", |session, ui| {
        session.cursor_left(ui);
        true
    });
    register("extend_clause_right", |session, ui| {
        if let Err(e) = session.extend_clause_right(ui) {
            error!("extend_clause_right failed: {}", e);
            return false;
        }
        true
    });
    register("extend_clause_left", |session, ui| {
        if let Err(e) = session.extend_clause_left(ui) {
            error!("extend_clause_left failed: {}", e);
            return false;
        }
        true
    });
    register("cycle_segmentation", |session, ui| {
        session.cycle_segmentation(ui)
    });
    register("convert_to_full_hiragana", |session, ui| {
        if let Err(e) = session.convert_to_full_hiragana(ui) {
            error!("convert_to_full_hiragana failed: {}", e);
            return false;
        }
        true
    });
    register("convert_to_full_katakana", |session, ui| {
        if let Err(e) = session.convert_to_full_katakana(ui) {
            error!("convert_to_full_katakana failed: {}", e);
            return false;
        }
        true
    });
    register("convert_to_half_katakana", |session, ui| {
        if let Err(e) = session.convert_to_half_katakana(ui) {
            error!("convert_to_half_katakana failed: {}", e);
            return false;
        }
        true
    });
    register("convert_to_full_romaji", |session, ui| {
        if let Err(e) = session.convert_to_full_romaji(ui) {
            error!("convert_to_full_romaji failed: {}", e);
            return false;
        }
        true
    });
    register("convert_to_half_romaji", |session, ui| {
        if let Err(e) = session.convert_to_half_romaji(ui) {
            error!("convert_to_half_romaji failed: {}", e);
            return false;
        }
        true
    });

    {
        // TODO コピペがすごい。マクロかうまいなにかでまとめて登録できるようにしたい。
        register("press_number_1", |session, ui| {
            session.process_num_key(1, ui)
        });
        register("press_number_2", |session, ui| {
            session.process_num_key(2, ui)
        });
        register("press_number_3", |session, ui| {
            session.process_num_key(3, ui)
        });
        register("press_number_4", |session, ui| {
            session.process_num_key(4, ui)
        });
        register("press_number_5", |session, ui| {
            session.process_num_key(5, ui)
        });
        register("press_number_6", |session, ui| {
            session.process_num_key(6, ui)
        });
        register("press_number_7", |session, ui| {
            session.process_num_key(7, ui)
        });
        register("press_number_8", |session, ui| {
            session.process_num_key(8, ui)
        });
        register("press_number_9", |session, ui| {
            session.process_num_key(9, ui)
        });
        register("press_number_0", |session, ui| {
            session.process_num_key(0, ui)
        });
    }

    function_map
}
