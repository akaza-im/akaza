use ibus_sys::attr_list::{ibus_attr_list_append, ibus_attr_list_new};
use ibus_sys::attribute::{
    IBusAttrType_IBUS_ATTR_TYPE_BACKGROUND, IBusAttrType_IBUS_ATTR_TYPE_FOREGROUND,
    IBusAttrType_IBUS_ATTR_TYPE_UNDERLINE, IBusAttrUnderline_IBUS_ATTR_UNDERLINE_SINGLE,
    ibus_attribute_new,
};
use ibus_sys::core::to_gboolean;
use ibus_sys::engine::{
    IBusEngine, ibus_engine_commit_text, ibus_engine_hide_auxiliary_text,
    ibus_engine_hide_preedit_text, ibus_engine_update_auxiliary_text,
    ibus_engine_update_lookup_table, ibus_engine_update_preedit_text,
};
use ibus_sys::glib::guint;
use ibus_sys::lookup_table::IBusLookupTable;
use ibus_sys::text::{StringExt, ibus_text_set_attributes};

use akaza_session::input_mode::InputMode;
use akaza_session::{CandidateList, Frontend, Preedit};

use crate::ui::prop_controller::PropController;

/// [`Session`](akaza_session::Session) の出力を IBus に伝える
pub(crate) struct IBusFrontend<'a> {
    engine: *mut IBusEngine,
    lookup_table: &'a mut IBusLookupTable,
    prop_controller: &'a PropController,
}

impl<'a> IBusFrontend<'a> {
    /// # Safety
    /// `engine` は、返り値を使い終わるまで有効な IBusEngine を指していること。
    pub(crate) unsafe fn new(
        engine: *mut IBusEngine,
        lookup_table: &'a mut IBusLookupTable,
        prop_controller: &'a PropController,
    ) -> Self {
        Self {
            engine,
            lookup_table,
            prop_controller,
        }
    }
}

impl Frontend for IBusFrontend<'_> {
    fn commit_text(&mut self, text: &str) {
        unsafe { ibus_engine_commit_text(self.engine, text.to_ibus_text()) };
    }

    fn update_preedit(&mut self, preedit: Preedit) {
        unsafe {
            let attrs = ibus_attr_list_new();
            let len = preedit.text.chars().count() as guint;
            // 全部に下線をひく。
            ibus_attr_list_append(
                attrs,
                ibus_attribute_new(
                    IBusAttrType_IBUS_ATTR_TYPE_UNDERLINE,
                    IBusAttrUnderline_IBUS_ATTR_UNDERLINE_SINGLE,
                    0,
                    len,
                ),
            );
            // 背景色と文字色を設定する。
            // 範囲がプリエディット文字列の長さを超えると、VTE (libvte) の fudge_pango_colors() 内で
            // 整数アンダーフローによるスタックオーバーフローを引き起こし、gnome-terminal が
            // SIGSEGV でクラッシュする。
            for (attr_type, color) in [
                (IBusAttrType_IBUS_ATTR_TYPE_BACKGROUND, 0x00FFFFFF),
                (IBusAttrType_IBUS_ATTR_TYPE_FOREGROUND, 0x00000000),
            ] {
                ibus_attr_list_append(
                    attrs,
                    ibus_attribute_new(
                        attr_type,
                        color,
                        preedit.highlight.start as guint,
                        preedit.highlight.end as guint,
                    ),
                );
            }
            let text = preedit.text.to_ibus_text();
            ibus_text_set_attributes(text, attrs);
            ibus_engine_update_preedit_text(
                self.engine,
                text,
                len,
                to_gboolean(!preedit.text.is_empty()),
            );
        }
    }

    fn hide_preedit(&mut self) {
        unsafe { ibus_engine_hide_preedit_text(self.engine) };
    }

    fn update_auxiliary_text(&mut self, text: Option<&str>) {
        unsafe {
            match text {
                Some(text) => ibus_engine_update_auxiliary_text(
                    self.engine,
                    text.to_ibus_text(),
                    to_gboolean(true),
                ),
                None => ibus_engine_hide_auxiliary_text(self.engine),
            }
        }
    }

    fn update_candidates(&mut self, candidates: &CandidateList, visible: bool) {
        self.lookup_table.clear();
        for candidate in candidates.candidates() {
            self.lookup_table.append_candidate(candidate.to_ibus_text());
        }
        if !candidates.is_empty() {
            self.lookup_table
                .set_cursor_pos(candidates.cursor_pos() as guint);
        }
        unsafe {
            ibus_engine_update_lookup_table(self.engine, self.lookup_table, to_gboolean(visible))
        };
    }

    fn update_input_mode(&mut self, input_mode: &InputMode) {
        self.prop_controller.set_input_mode(input_mode, self.engine);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use akaza_session::key;

    /// 候補の選択位置の動き方が `IBusLookupTable` と同じであること
    #[test]
    fn test_candidate_list_moves_like_ibus_lookup_table() {
        type Move = (
            &'static str,
            fn(&mut CandidateList) -> bool,
            fn(&mut IBusLookupTable) -> bool,
        );
        let moves: [Move; 4] = [
            (
                "cursor_up",
                CandidateList::cursor_up,
                IBusLookupTable::cursor_up,
            ),
            (
                "cursor_down",
                CandidateList::cursor_down,
                IBusLookupTable::cursor_down,
            ),
            ("page_up", CandidateList::page_up, IBusLookupTable::page_up),
            (
                "page_down",
                CandidateList::page_down,
                IBusLookupTable::page_down,
            ),
        ];

        for len in [1, 2, 9, 10, 11, 19, 20, 25] {
            let mut list = CandidateList::default();
            list.set(vec!["候補".to_string(); len]);
            let mut table = IBusLookupTable::new(list.page_size() as guint, 0, 1, 1);
            for candidate in list.candidates() {
                table.append_candidate(candidate.to_ibus_text());
            }
            for start in 0..len {
                for (name, move_list, move_table) in moves {
                    assert!(list.set_cursor_pos(start));
                    table.set_cursor_pos(start as guint);
                    assert_eq!(move_list(&mut list), move_table(&mut table));
                    assert_eq!(
                        list.cursor_pos(),
                        table.get_cursor_pos() as usize,
                        "{name} from {start} of {len}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_modifier_masks() {
        use ibus_sys::core::*;
        for (ours, ibus) in [
            (key::SHIFT_MASK, IBusModifierType_IBUS_SHIFT_MASK),
            (key::LOCK_MASK, IBusModifierType_IBUS_LOCK_MASK),
            (key::CONTROL_MASK, IBusModifierType_IBUS_CONTROL_MASK),
            (key::MOD1_MASK, IBusModifierType_IBUS_MOD1_MASK),
            (key::MOD2_MASK, IBusModifierType_IBUS_MOD2_MASK),
            (key::MOD3_MASK, IBusModifierType_IBUS_MOD3_MASK),
            (key::MOD4_MASK, IBusModifierType_IBUS_MOD4_MASK),
            (key::MOD5_MASK, IBusModifierType_IBUS_MOD5_MASK),
            (key::SUPER_MASK, IBusModifierType_IBUS_SUPER_MASK),
            (key::HYPER_MASK, IBusModifierType_IBUS_HYPER_MASK),
            (key::META_MASK, IBusModifierType_IBUS_META_MASK),
            (key::RELEASE_MASK, IBusModifierType_IBUS_RELEASE_MASK),
        ] {
            assert_eq!(ours, ibus);
        }
    }
}
