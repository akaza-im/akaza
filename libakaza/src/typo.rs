//! ローマ字の打ち間違いを直す。設計と実測値は docs/adr/0020 を参照。

use std::collections::HashSet;

use crate::engine::base::HenkanEngine;
use crate::graph::graph_resolver::KBestPath;
use crate::left_context::LeftContext;
use crate::romkan::RomKanConverter;

/// 直した読みのコストがこれだけ低くなければ、直さない。
///
/// 英字の混ざった語でも、ユーザー辞書や学習でコストが下がっていれば、打ったとおりに変換される
const MIN_GAIN: f32 = 5.0;

/// 入れ替え以外の直し方に足すコスト。入れ替えが最も多い打ち間違いなので、優先する
const EDIT_PENALTY: f32 = 1.0;

/// 抜けた文字として補うもの
const INSERTED: &str = "aiueokstnhmyrwgzdbp";

/// 打ち間違いを直した結果
pub struct Correction {
    /// 直したローマ字
    pub romaji: String,
    /// 直したローマ字の変換結果
    pub path: KBestPath,
}

/// かなにならない文字が残るローマ字を、1 か所だけ直して、最も自然に変換できるものを返す。
///
/// `cost` は、打ったとおりに変換したときの `rerank_cost`。残る文字がないとき、大文字を含むとき、
/// 1 か所では直らないとき、直しても十分に自然にならないときは `None` を返す。
pub fn correct(
    engine: &dyn HenkanEngine,
    romkan: &RomKanConverter,
    romaji: &str,
    cost: f32,
    context: &LeftContext,
) -> Option<Correction> {
    let mut best: Option<(f32, Correction)> = None;
    for (romaji, penalty) in candidates(romkan, romaji) {
        let yomi = romkan.to_hiragana(&romaji);
        let Ok(paths) = engine.convert_k_best_with_context(&yomi, None, 1, context) else {
            continue;
        };
        let Some(path) = paths.into_iter().next() else {
            continue;
        };
        let new_cost = path.rerank_cost + penalty;
        if new_cost + MIN_GAIN < cost && best.as_ref().is_none_or(|(it, _)| new_cost < *it) {
            best = Some((new_cost, Correction { romaji, path }));
        }
    }
    best.map(|(_, correction)| correction)
}

/// 残った文字の前後を 1 か所だけ直して、残る文字がなくなったローマ字と、足すコストを返す。
/// 読みが同じになるものは 1 つにまとめる。
fn candidates(romkan: &RomKanConverter, romaji: &str) -> Vec<(String, f32)> {
    // かな入力や漢字直接入力の表では、キーの並びから打ち間違いを推測できない
    if !romkan.is_romaji() || !romaji.is_ascii() || romaji.contains(|c: char| c.is_uppercase()) {
        return vec![];
    }
    // 「それなwww」の w は、打ち間違いではない
    if romaji.contains("www") {
        return vec![];
    }
    let Some(position) = romkan.find_unconverted(romaji) else {
        return vec![];
    };

    let mut edited: Vec<(String, f32)> = vec![];
    let end = (position + 3).min(romaji.len());
    for i in position.saturating_sub(2)..end {
        let (head, tail) = romaji.split_at(i);
        let (typed, rest) = tail.split_at(1);
        if let Some(next) = rest.get(..1)
            && next != typed
        {
            edited.push((format!("{head}{next}{typed}{}", &rest[1..]), 0.0));
        }
        for key in neighbors(typed).chars() {
            edited.push((format!("{head}{key}{rest}"), EDIT_PENALTY));
        }
        edited.push((format!("{head}{rest}"), EDIT_PENALTY));
        for key in INSERTED.chars() {
            edited.push((format!("{head}{key}{tail}"), EDIT_PENALTY));
        }
    }

    // zh の「←」のような記号を、直した結果として新しく作らない
    let arrows = |yomi: &str| yomi.matches(['←', '↓', '↑', '→']).count();
    let typed_arrows = arrows(&romkan.to_hiragana(romaji));
    let mut seen = HashSet::new();
    edited.retain(|(romaji, _)| {
        let yomi = romkan.to_hiragana(romaji);
        !yomi.is_empty()
            // ssh を「っす」、nhk を「んほ」にしない
            && !yomi.starts_with(['っ', 'ん'])
            && arrows(&yomi) <= typed_arrows
            && romkan.find_unconverted(romaji).is_none()
            && seen.insert(yomi)
    });
    edited
}

/// QWERTY 配列で隣にあるキー
fn neighbors(key: &str) -> &'static str {
    match key {
        "q" => "wa",
        "w" => "qeas",
        "e" => "wrsd",
        "r" => "etdf",
        "t" => "ryfg",
        "y" => "tugh",
        "u" => "yihj",
        "i" => "uojk",
        "o" => "ipkl",
        "p" => "ol-",
        "a" => "qwsz",
        "s" => "awedzx",
        "d" => "serfxc",
        "f" => "drtgcv",
        "g" => "ftyhvb",
        "h" => "gyujbn",
        "j" => "huiknm",
        "k" => "jiolm",
        "l" => "kop",
        "z" => "asx",
        "x" => "zsdc",
        "c" => "xdfv",
        "v" => "cfgb",
        "b" => "vghn",
        "n" => "bhjm",
        "m" => "njk",
        "-" => "p",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corrected(romaji: &str) -> Vec<String> {
        let romkan = RomKanConverter::default_mapping().unwrap();
        candidates(&romkan, romaji)
            .into_iter()
            .map(|(it, _)| romkan.to_hiragana(&it))
            .collect()
    }

    #[test]
    fn test_candidates() {
        for (typed, expected) in [
            // 入れ替え
            ("arigtaou", "ありがとう"),
            ("asitaahmakuhari", "あしたはまくはり"),
            // 隣のキー
            ("arigstou", "ありがとう"),
            // 抜けた文字
            ("arigtou", "ありがとう"),
            // 余分な文字
            ("arigfatou", "ありがとう"),
        ] {
            let got = corrected(typed);
            assert!(got.iter().any(|it| it == expected), "{typed}: {got:?}");
            assert!(got.iter().all(|it| it.chars().all(|c| !c.is_ascii())));
            let mut unique = got.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), got.len());
        }
        let got = corrected("watashtino");
        assert!(got.iter().any(|it| it == "わたしの"));
        assert!(got.iter().all(|it| !it.contains('←')), "{got:?}");
    }

    #[test]
    fn test_no_candidates() {
        for typed in [
            "",
            "arigatou",
            // まだ入力の途中
            "arig",
            "ariky",
            "kan",
            // 大文字を含む語と、1 か所では直らない語
            "NHKwo",
            "sorenawww",
            "httpno",
            // 「っす」や「んほ」で始まる読みにはしない
            "sshde",
            "nhkwo",
            "ありgた",
        ] {
            assert_eq!(corrected(typed), Vec::<String>::new(), "{typed}");
        }
    }

    #[test]
    fn test_only_for_romaji_tables() {
        for (table, expected) in [("default", true), ("atok", true), ("azik", true)]
            .into_iter()
            .chain([("kana", false), ("tut", false)])
        {
            let path =
                crate::resource::detect_resource_path("romkan", &format!("{table}.json")).unwrap();
            let romkan = RomKanConverter::new(&path).unwrap();
            assert_eq!(romkan.is_romaji(), expected, "{table}");
        }
    }
}
