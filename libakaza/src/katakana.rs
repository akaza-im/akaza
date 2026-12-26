//! ひらがなからカタカナへの変換。
//!
//! kelp の変換関数は呼び出しのたびに変換表を作り直すので、変換のたびに多数の読みを処理する箇所では
//! 無視できない時間がかかる。kelp の変換は 1 文字ずつ独立しているため、BMP の仮名の範囲だけ
//! 結果を表にしておく。

use std::sync::OnceLock;

use kelp::{ConvOption, hira2kata, z2h};

/// ひらがなとカタカナのブロック
const KANA: std::ops::Range<u32> = 0x3040..0x3100;

type Table = Vec<String>;

/// 1 文字ずつ変換して `f` に渡す。`f` が `false` を返したら、そこでやめて `false` を返す。
fn convert_each(
    text: &str,
    table: &'static OnceLock<Table>,
    convert: fn(&str) -> String,
    mut f: impl FnMut(&str) -> bool,
) -> bool {
    let table = table.get_or_init(|| {
        KANA.map(|code| convert(char::from_u32(code).unwrap().encode_utf8(&mut [0; 4])))
            .collect()
    });
    text.chars().all(|c| {
        let mut buf = [0; 4];
        match (c as u32).checked_sub(KANA.start) {
            Some(index) if (index as usize) < table.len() => f(&table[index as usize]),
            _ if c.is_ascii() => f(c.encode_utf8(&mut buf)),
            _ => f(&convert(c.encode_utf8(&mut buf))),
        }
    })
}

fn convert(text: &str, table: &'static OnceLock<Table>, convert: fn(&str) -> String) -> String {
    let mut converted = String::with_capacity(text.len());
    convert_each(text, table, convert, |c| {
        converted.push_str(c);
        true
    });
    converted
}

static KATAKANA: OnceLock<Table> = OnceLock::new();

fn char_to_katakana(c: &str) -> String {
    hira2kata(c, ConvOption::default())
}

/// ひらがなを全角カタカナにする
pub(crate) fn to_katakana(text: &str) -> String {
    convert(text, &KATAKANA, char_to_katakana)
}

/// `text` が、`hiragana` を全角カタカナにしたものか。変換した文字列を作らずに調べる。
pub(crate) fn is_katakana_of(text: &str, hiragana: &str) -> bool {
    let mut rest = text;
    let matched = convert_each(hiragana, &KATAKANA, char_to_katakana, |c| {
        match rest.strip_prefix(c) {
            Some(it) => {
                rest = it;
                true
            }
            None => false,
        }
    });
    matched && rest.is_empty()
}

/// 全角カタカナなどを半角にする
pub(crate) fn to_halfwidth(text: &str) -> String {
    static TABLE: OnceLock<Table> = OnceLock::new();
    convert(text, &TABLE, |c| z2h(c, ConvOption::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_as_kelp() {
        // ASCII、記号、かな、全角英数、漢字の一部
        let codes = (0x20..0x7f).chain(0x3000..0x3100).chain(0xff00..0xfff0);
        let mut text: String = codes.filter_map(char::from_u32).collect();
        text.push_str("東京タワーがぱゔ🍣");
        assert_eq!(to_katakana(&text), hira2kata(&text, ConvOption::default()));
        assert_eq!(to_halfwidth(&text), z2h(&text, ConvOption::default()));
    }

    #[test]
    fn compares_without_converting() {
        assert!(is_katakana_of("タコ", "たこ"));
        assert!(is_katakana_of("ラーメン1", "らーめん1"));
        assert!(is_katakana_of("", ""));
        assert!(!is_katakana_of("たこ", "たこ"));
        assert!(!is_katakana_of("タコ", "たこや"));
        assert!(!is_katakana_of("タコヤキ", "たこ"));
        assert!(!is_katakana_of("蛸", "たこ"));
    }
}
