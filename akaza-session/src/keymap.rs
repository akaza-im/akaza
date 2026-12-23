use std::collections::HashMap;

use log::{error, trace};

use libakaza::keymap::{KeyPattern, KeyState};

use crate::key;

#[derive(Hash, PartialEq, Debug)]
struct KeyvalPattern {
    key_state: KeyState,
    keyval: u32,
    modifier: u32,
}

impl Eq for KeyvalPattern {}

impl KeyvalPattern {
    fn new(key_state: KeyState, keyval: u32, modifier: u32) -> Self {
        KeyvalPattern {
            key_state,
            keyval,
            modifier,
        }
    }
}

pub struct KeyvalMap {
    keymap: HashMap<KeyvalPattern, String>,
}

impl KeyvalMap {
    pub(crate) fn new(
        keymap: HashMap<KeyPattern, String>,
        keyval_from_name: impl Fn(&str) -> Option<u32>,
    ) -> Self {
        let mut mapping: HashMap<KeyvalPattern, String> = HashMap::new();

        for (key_pattern, command) in keymap {
            let key = &key_pattern.key;
            let mut modifier = 0_u32;
            if key_pattern.ctrl {
                modifier |= key::CONTROL_MASK;
            }
            if key_pattern.shift {
                modifier |= key::SHIFT_MASK;
            }
            let Some(keyval) = keyval_from_name(key) else {
                error!("Unknown key symbol: {} {:?}", key, key_pattern);
                continue;
            };
            trace!("Insert: {} {} {} {:?}", modifier, keyval, key, key_pattern);
            for state in &key_pattern.states {
                mapping.insert(
                    KeyvalPattern::new(*state, keyval, modifier),
                    command.clone(),
                );
            }
        }

        KeyvalMap { keymap: mapping }
    }

    pub fn get(&self, key_state: &KeyState, keyval: u32, modifier: u32) -> Option<&String> {
        trace!("MODIFIER: {}", modifier);
        self.keymap
            .get(&KeyvalPattern::new(*key_state, keyval, modifier))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_keyval_pattern_equality() {
        // KeyvalPatternの等価性をテスト
        let pattern1 = KeyvalPattern::new(KeyState::PreComposition, 97, 0);
        let pattern2 = KeyvalPattern::new(KeyState::PreComposition, 97, 0);
        let pattern3 = KeyvalPattern::new(KeyState::PreComposition, 98, 0);

        assert_eq!(pattern1, pattern2, "Identical patterns should be equal");
        assert_ne!(pattern1, pattern3, "Different keyval should not be equal");
    }

    #[test]
    fn test_keyval_pattern_different_states() {
        // 異なるKeyStateでパターンが異なることを確認
        let pattern1 = KeyvalPattern::new(KeyState::PreComposition, 97, 0);
        let pattern2 = KeyvalPattern::new(KeyState::Composition, 97, 0);

        assert_ne!(
            pattern1, pattern2,
            "Different key states should not be equal"
        );
    }

    #[test]
    fn test_keyval_pattern_different_modifiers() {
        // 異なるmodifierでパターンが異なることを確認
        let pattern1 = KeyvalPattern::new(KeyState::PreComposition, 97, 0);
        let pattern2 = KeyvalPattern::new(KeyState::PreComposition, 97, key::CONTROL_MASK);

        assert_ne!(
            pattern1, pattern2,
            "Different modifiers should not be equal"
        );
    }

    /// 名前の分かるキーだけが登録され、知らないキーがあってもほかのキーは使えること
    #[test]
    fn test_keymap_skips_unknown_key_names() {
        let pattern = |key: &str| KeyPattern {
            key: key.to_string(),
            ctrl: true,
            shift: false,
            states: vec![KeyState::Composition],
        };
        let keymap = KeyvalMap::new(
            HashMap::from([
                (pattern("a"), "escape".to_string()),
                (pattern("NoSuchKey"), "page_up".to_string()),
            ]),
            |name| (name == "a").then_some(0x61),
        );

        assert_eq!(keymap.keymap.len(), 1);
        assert_eq!(
            keymap.get(&KeyState::Composition, 0x61, key::CONTROL_MASK),
            Some(&"escape".to_string())
        );
        assert_eq!(keymap.get(&KeyState::Composition, 0x61, 0), None);
        assert_eq!(
            keymap.get(&KeyState::Conversion, 0x61, key::CONTROL_MASK),
            None
        );
    }
}
