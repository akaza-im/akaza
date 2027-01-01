//! ローマ字の打ち間違いを直す。設計と実測値は docs/adr/0020 を参照。

use std::collections::HashSet;
use std::ops::Range;

use crate::engine::base::HenkanEngine;
use crate::left_context::LeftContext;
use crate::romkan::RomKanConverter;

/// ローマ字の変え方
#[derive(Debug, Clone, Copy, PartialEq)]
enum Edit {
    /// 隣り合う 2 文字の入れ替え
    Swap,
    /// 隣のキーへの置き換え、1 文字の削除、1 文字の追加
    Other,
}

/// どのくらい自然になれば直すか
struct Threshold {
    /// 直した読みのコストが、打ったとおりの読みよりこれだけ低くなければ直さない。
    ///
    /// 珍しい語や英字の混ざった語でも、ユーザー辞書や学習でコストが下がっていれば、
    /// 打ったとおりに変換される
    min_gain: f32,
    /// 比べるときに足すコスト。入れ替えが最も多い打ち間違いなので、優先する
    penalty: f32,
}

/// 抜けた文字として補うもの
const INSERTED: &str = "aiueokstnhmyrwgzdbp";

/// 文が不自然かどうかを、1 文字あたりのコストで決める。文の長さによらずにかかる分は、先に引く
const BASE_COST: f32 = 6.0;
const UNNATURAL_COST_PER_CHAR: f32 = 2.2;
/// 短い読みは、手がかりが少ないので直さない
const MIN_YOMI_CHARS: usize = 4;
/// 不自然な文を直すとき、変え方を試すローマ字の長さの上限。長いほど、待たせる時間が延びる
const MAX_SWAP_LEN: usize = 40;
const MAX_OTHER_LEN: usize = 20;
/// 数のあとの助詞は、そこだけを比べたコストが、これより下がらなければ直さない
const MIN_PARTICLE_GAIN: f32 = 3.0;

/// かなにならない文字が残るローマ字を、1 か所だけ直して、最も自然に変換できるローマ字を返す。
///
/// `cost` は、打ったとおりに変換したときの `rerank_cost`。残る文字がないとき、大文字を含むとき、
/// 1 か所では直らないとき、直しても十分に自然にならないときは `None` を返す。
pub fn correct_unconverted(
    engine: &dyn HenkanEngine,
    romkan: &RomKanConverter,
    romaji: &str,
    cost: f32,
    context: &LeftContext,
) -> Option<String> {
    if !is_correctable(romkan, romaji) {
        return None;
    }
    let position = romkan.find_unconverted(romaji)?;
    if is_next_to_number(romaji, position) {
        return None;
    }
    let range = position.saturating_sub(2)..position + 3;
    let candidates = candidates(romkan, romaji, range, INSERTED);
    let threshold = |edit| Threshold {
        min_gain: 5.0,
        penalty: if edit == Edit::Swap { 0.0 } else { 1.0 },
    };
    select(
        engine,
        romkan,
        candidates,
        threshold,
        |_| true,
        cost,
        context,
    )
}

/// すべてかなになっても、変換結果が文として不自然なローマ字を、1 か所だけ直して返す。
///
/// `cost` は、打ったとおりに変換したときの `rerank_cost`。直すところをすべての位置から探すので、
/// 入力中の探索量を抑えるため、読みの長さとコストで対象を絞る。
pub fn correct_unnatural(
    engine: &dyn HenkanEngine,
    romkan: &RomKanConverter,
    romaji: &str,
    cost: f32,
    context: &LeftContext,
) -> Option<String> {
    if !is_correctable(romkan, romaji) || romkan.find_unconverted(romaji).is_some() {
        return None;
    }
    let chars = romkan.to_hiragana(romaji).chars().count();
    if chars < MIN_YOMI_CHARS || cost - BASE_COST < UNNATURAL_COST_PER_CHAR * chars as f32 {
        return None;
    }
    if romaji.len() > MAX_SWAP_LEN {
        return None;
    }
    // 「2027もある」より 1 語の「2027貰う」のほうが安い、というように、数のあとのコストは
    // 当てにならない。数のあとの助詞は、そこだけを変換して比べても、直したほうが自然なときだけ直す
    let is_natural = |corrected: &str| {
        let Some((typed, corrected)) = edited_after_number(romaji, corrected) else {
            return true;
        };
        // 「7gaatsu」(7 月) や「2nicchi」(2 日) は、助詞ではなく単位の打ち間違い
        let is_date = ["nichi", "gatsu"]
            .iter()
            .any(|it| corrected.starts_with(it));
        if is_date || !PARTICLES.iter().any(|it| typed.starts_with(it)) {
            return true;
        }
        let cost =
            |romaji: &str| engine.lowest_cost(&romkan.to_hiragana(romaji), &LeftContext::default());
        match (cost(typed), cost(corrected)) {
            (Ok(typed), Ok(corrected)) => corrected + MIN_PARTICLE_GAIN < typed,
            _ => false,
        }
    };
    // 抜けた文字を補っても、正しく直ることは少ないので試さない
    let (swaps, mut others): (Vec<_>, Vec<_>) = candidates(romkan, romaji, 0..romaji.len(), "")
        .into_iter()
        .partition(|(_, edit)| *edit == Edit::Swap);
    if romaji.len() > MAX_OTHER_LEN {
        others.clear();
    }
    let threshold = |edit| match edit {
        Edit::Swap => Threshold {
            min_gain: 5.0,
            penalty: 0.0,
        },
        Edit::Other => Threshold {
            min_gain: 10.0,
            penalty: 0.0,
        },
    };
    // 入れ替えは候補が少ないので先に試し、直らなかったときだけ、ほかの変え方も試す
    select(engine, romkan, swaps, threshold, is_natural, cost, context)
        .or_else(|| select(engine, romkan, others, threshold, is_natural, cost, context))
}

/// 数字に続く部分を直したときに、その部分の直す前と直した後を返す。ほかの場所なら `None`
fn edited_after_number<'a>(typed: &'a str, corrected: &'a str) -> Option<(&'a str, &'a str)> {
    let is_digit = |c: char| c.is_ascii_digit();
    let position = (typed.bytes().zip(corrected.bytes()))
        .take_while(|(a, b)| a == b)
        .count();
    let start = typed[..position].rfind(is_digit)? + 1;
    let until_number = |s: &'a str| &s[..s.find(is_digit).unwrap_or(s.len())];
    Some((
        until_number(&typed[start..]),
        until_number(&corrected[start..]),
    ))
}

/// 直した候補をそれぞれ変換し、最も自然なものを選ぶ。
///
/// `accept` が `false` を返すローマ字は選ばない。
/// 速くするため 1 つの経路だけで比べる。表示する変換結果は、呼び出し側で変換し直して作る。
fn select(
    engine: &dyn HenkanEngine,
    romkan: &RomKanConverter,
    candidates: Vec<(String, Edit)>,
    threshold: impl Fn(Edit) -> Threshold,
    accept: impl Fn(&str) -> bool,
    cost: f32,
    context: &LeftContext,
) -> Option<String> {
    let mut best: Option<(f32, String)> = None;
    for (romaji, edit) in candidates {
        let Threshold { min_gain, penalty } = threshold(edit);
        let yomi = romkan.to_hiragana(&romaji);
        let Ok(new_cost) = engine.lowest_cost(&yomi, context) else {
            continue;
        };
        let new_cost = new_cost + penalty;
        if new_cost + min_gain < cost
            && best.as_ref().is_none_or(|(it, _)| new_cost < *it)
            && accept(&romaji)
        {
            best = Some((new_cost, romaji));
        }
    }
    best.map(|(_, romaji)| romaji)
}

/// 「12gtsu」(12 月) や「10mman」(10 万) のような打ち間違いと紛らわしいので、助詞が続くときだけ
/// 単位とみなすもの
const AMBIGUOUS_UNITS: [&str; 7] = ["g", "m", "l", "mm", "w", "v", "p"];
const PARTICLES: [&str; 11] = [
    "no", "wo", "ha", "ga", "ni", "de", "to", "mo", "kara", "made", "yori",
];

/// 「500gください」のように、単位に続けて打つ助詞以外の語。残りがかなになるかどうかで決めると、
/// 「10gruai」(10 ぐらい) や「3mnanenn」(3 万円) が直らなくなる
const WORDS_AFTER_UNIT: [&str; 23] = [
    "kudasai", "gurai", "kurai", "hodo", "ijou", "ika", "miman", "da", "iri",
    // 「500g食べる」のように、助詞を省いて続ける動詞
    "tabe", "tsuka", "tuka", "kau", "katta", "kaima", "kaita", "kaou", "kawa", "nomu", "nonn",
    "yase", "kuwae", "goto",
];

/// `position` にある、かなにならない英字が、「10kg」「2x3」「mp3」のように数字に付いたものかどうか。
///
/// 母音のない並びか、単位で始まる並びだけを対象にする。「12gtsu」「3cou」のような打ち間違いは、
/// 数字のあとでも直せるようにしておく。
fn is_next_to_number(romaji: &str, position: usize) -> bool {
    // 「y=ax+3」「f=ma」のような、「=」の隣の変数
    if romaji[..position].ends_with('=') || romaji[position + 1..].starts_with('=') {
        return true;
    }
    let is_letter = |c: char| c.is_ascii_lowercase();
    let is_digit = |c: char| c.is_ascii_digit();
    let start = romaji[..position]
        .rfind(|c| !is_letter(c))
        .map_or(0, |it| it + 1);
    let (head, tail) = romaji.split_at(start);
    let end = tail.find(|c| !is_letter(c)).unwrap_or(tail.len());
    let (word, rest) = tail.split_at(end);

    // 「30pnn」(30 分) の「nn」は「ん」
    let is_symbol = !word.contains(['a', 'i', 'u', 'e', 'o']) && !word.contains("nn");
    if !head.ends_with(is_digit) {
        return is_symbol && rest.starts_with(is_digit);
    }
    let is_ambiguous_unit = |unit: &&str| {
        word.strip_prefix(unit).is_some_and(|it| {
            // 「12gtukau」は「12 月買う」の打ち間違いかもしれない
            let is_month = *unit == "g" && it.starts_with("tu") && is_month(head);
            !is_month
                && (PARTICLES.iter().chain(&WORDS_AFTER_UNIT)).any(|next| it.starts_with(next))
        })
    };
    is_symbol || AMBIGUOUS_UNITS.iter().any(is_ambiguous_unit)
}

/// 1〜12 で終わるかどうか
fn is_month(head: &str) -> bool {
    let digits = &head[head.trim_end_matches(|c: char| c.is_ascii_digit()).len()..];
    digits.parse::<u32>().is_ok_and(|it| (1..=12).contains(&it))
}

/// 「500g」「100w」のように、数字に続く子音で終わるとき、その子音の位置
fn trailing_unit(romaji: &str) -> Option<usize> {
    let head = (romaji.strip_suffix("mm")).or_else(|| {
        romaji.strip_suffix(|c: char| c.is_ascii_lowercase() && !"aiueon".contains(c))
    })?;
    head.ends_with(|c: char| c.is_ascii_digit())
        .then_some(head.len())
}

/// ローマ字の打ち間違いとして扱える入力かどうか
fn is_correctable(romkan: &RomKanConverter, romaji: &str) -> bool {
    // かな入力や漢字直接入力の表では、キーの並びから打ち間違いを推測できない
    romkan.is_romaji()
        && romaji.is_ascii()
        && !romaji.contains(|c: char| c.is_uppercase())
        // 「それなwww」の w は、打ち間違いではない
        && !romaji.contains("www")
}

/// `range` の中を 1 か所だけ変えて、かなにならない文字が残らないものを返す。
/// 読みが同じになるものは 1 つにまとめる。
fn candidates(
    romkan: &RomKanConverter,
    romaji: &str,
    range: Range<usize>,
    inserted: &str,
) -> Vec<(String, Edit)> {
    // 数字や句読点は変えない
    let is_target = |key: &str| key.starts_with(|c: char| c.is_ascii_lowercase() || c == '-');

    // 単位や負号は、打ったとおりに残す
    let literals = |romaji: &str| -> Vec<String> {
        (romkan.literals(romaji).into_iter())
            .map(|range| romaji[range].to_string())
            .collect()
    };
    let typed_literals = literals(romaji);
    let end = trailing_unit(romaji).unwrap_or(romaji.len());

    let mut edited: Vec<(String, Edit)> = vec![];
    for i in range.start..range.end.min(end) {
        let (head, tail) = romaji.split_at(i);
        let (typed, rest) = tail.split_at(1);
        // 「03-1234」「-5度」の「-」は長音ではないので変えない
        let is_hyphen = typed == "-" && !head.ends_with(|c: char| c.is_ascii_lowercase());
        // 「気温が-5」の「-」を消して、正の数にしない
        let may_be_minus = typed == "-"
            && ["ga", "mo"].iter().any(|it| head.ends_with(it))
            && rest.starts_with(|c: char| c.is_ascii_digit());
        if !is_target(typed) || is_hyphen || may_be_minus {
            continue;
        }
        if let Some(next) = rest.get(..1)
            && next != typed
            && is_target(next)
        {
            edited.push((format!("{head}{next}{typed}{}", &rest[1..]), Edit::Swap));
        }
        for key in neighbors(typed).chars() {
            edited.push((format!("{head}{key}{rest}"), Edit::Other));
        }
        edited.push((format!("{head}{rest}"), Edit::Other));
        for key in inserted.chars() {
            edited.push((format!("{head}{key}{tail}"), Edit::Other));
        }
    }
    // 同じ読みになるなら、入れ替えとして扱う
    edited.sort_by_key(|(_, edit)| *edit != Edit::Swap);

    // zh の「←」や z/ の「・」のような記号を、直した結果として新しく作らない
    let symbols = |yomi: &str| {
        yomi.matches(['←', '↓', '↑', '→', '・', '‥', '…', '『', '』'])
            .count()
    };
    let letters = |yomi: &str| yomi.matches(|c: char| c.is_ascii_alphabetic()).count();
    let typed_yomi = romkan.to_hiragana(romaji);
    let mut seen = HashSet::from([typed_yomi.clone()]);
    edited.retain(|(romaji, _)| {
        let yomi = romkan.to_hiragana(romaji);
        !yomi.is_empty()
            // ssh を「っす」、nhk を「んほ」にしない
            && !yomi.starts_with(['っ', 'ん'])
            && symbols(&yomi) <= symbols(&typed_yomi)
            && letters(&yomi) <= letters(&typed_yomi)
            && romkan.find_unconverted(romaji).is_none()
            && literals(romaji) == typed_literals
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
    use std::ops::Range;

    use anyhow::Result;

    use super::*;
    use crate::config::{PunctuationStyle, SymbolStyle};
    use crate::graph::candidate::Candidate;
    use crate::graph::graph_resolver::KBestPath;

    fn corrected(romaji: &str) -> Vec<String> {
        let romkan = RomKanConverter::default_mapping().unwrap();
        let Some(position) = romkan.find_unconverted(romaji) else {
            return vec![];
        };
        if !is_correctable(&romkan, romaji) {
            return vec![];
        }
        let range = position.saturating_sub(2)..position + 3;
        candidates(&romkan, romaji, range, INSERTED)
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
    fn test_candidates_for_all_positions() {
        let romkan = RomKanConverter::default_mapping().unwrap();
        let edited = |romaji: &str| -> Vec<(String, Edit)> {
            candidates(&romkan, romaji, 0..romaji.len(), "")
                .into_iter()
                .map(|(it, edit)| (romkan.to_hiragana(&it), edit))
                .collect()
        };
        let has = |got: &[(String, Edit)], yomi: &str, edit| got.contains(&(yomi.into(), edit));
        let got = edited("onegiashimasu");
        assert!(has(&got, "おねがいします", Edit::Swap), "{got:?}");
        // 打ったとおりの読みは含まない
        assert!(got.iter().all(|(it, _)| it != "おねぎあします"));
        assert!(has(&edited("hiuga"), "ほうが", Edit::Other));
        // 「ニーズ/指導」の uz を入れ替えて、z/ の「・」を作らない
        let table = "../romkan/default.json";
        let slash = SymbolStyle::JapaneseBracketWesternSlash;
        let romkan =
            RomKanConverter::new_with_styles(table, PunctuationStyle::TableDefault, slash).unwrap();
        let got = candidates(&romkan, "ni-zu/sidou", 0..11, "");
        assert!(!got.is_empty());
        assert!(
            got.iter()
                .all(|(it, _)| !romkan.to_hiragana(it).contains('・'))
        );
        // 数字は変えない
        assert!(edited("12gatu").iter().all(|(it, _)| it.starts_with("12")));
        // 番地や電話番号の「-」は、長音として打ちすぎたものではない
        assert!(edited("03-1234-5678").is_empty());
        assert!(
            edited("14-4gou")
                .iter()
                .all(|(it, _)| it.starts_with("14-4"))
        );
        // 長音の「-」は直す
        assert!(has(&edited("de-ta-a"), "でーたあ", Edit::Other));
    }

    /// 数字に付いた英字は、打ち間違いとして消さない
    #[test]
    fn test_letters_next_to_number() {
        let path = "../romkan/default.json";
        let romkan = RomKanConverter::new(path).unwrap();
        for (romaji, expected) in [
            ("10kg", true),
            ("5cmno", true),
            ("0.5mm", true),
            ("2x3", true),
            ("1920x1080", true),
            ("mp3", true),
            ("h264", true),
            ("v2", true),
            ("sinnkimp3", false),
            ("kaigis3ji", false),
            ("arigtaou", false),
            ("3ninnhaarigtaou", false),
            ("500gno", true),
            ("500gkudasai", true),
            ("100wno", true),
            ("10gruai", false),
            ("3mnanenn", false),
            ("3kmkara", true),
            ("12gtsu", false),
            ("3cou", false),
            ("3ji30pnn", false),
            ("10mman", false),
            ("500gtaberu", true),
            ("500gtukau", true),
            ("500wtsukau", true),
            ("12gtukau", false),
            ("x=10kg", true),
            ("f=ma", true),
            ("a=bnotoki", true),
            ("aot5funn", false),
            ("yku3mannenn", false),
        ] {
            // 単位だけを英字のまま残せば、かなにならない文字は残らない
            let is_kept = (romkan.find_unconverted(romaji))
                .is_none_or(|position| is_next_to_number(romaji, position));
            assert_eq!(is_kept, expected, "{romaji}");
        }
    }

    /// 数字に続く部分を直したときは、次の数字までの範囲を取り出す
    #[test]
    fn test_edited_after_number() {
        for (typed, corrected, expected) in [
            ("2027moaru", "2027morau", Some(("moaru", "morau"))),
            ("1,980nisuru", "1,980innsuru", Some(("nisuru", "innsuru"))),
            ("3jini5kai", "3jiin5kai", Some(("jini", "jiin"))),
            ("arigtaou3", "arigatou3", None),
        ] {
            assert_eq!(edited_after_number(typed, corrected), expected, "{typed}");
        }
    }

    /// 読みごとのコストだけを返すエンジン
    struct FakeEngine(Vec<(&'static str, f32)>);

    impl HenkanEngine for FakeEngine {
        fn learn(&mut self, _: &[Candidate]) {}
        fn learn_with_context(&mut self, _: &[Candidate], _: &LeftContext) {}
        fn forget(&mut self, _: &Candidate) -> bool {
            false
        }
        fn learn_phrase(&mut self, _: &[Candidate]) {}
        fn predict(&self, _: &[String], _: usize) -> Vec<Vec<Candidate>> {
            vec![]
        }
        fn forget_phrase(&mut self, _: &[Candidate]) -> bool {
            false
        }
        fn convert(&self, _: &str, _: Option<&[Range<usize>]>) -> Result<Vec<Vec<Candidate>>> {
            unimplemented!()
        }
        fn convert_k_best(
            &self,
            _: &str,
            _: Option<&[Range<usize>]>,
            _: usize,
        ) -> Result<Vec<KBestPath>> {
            unimplemented!()
        }
        fn convert_k_best_with_context(
            &self,
            _: &str,
            _: Option<&[Range<usize>]>,
            _: usize,
            _: &LeftContext,
        ) -> Result<Vec<KBestPath>> {
            unimplemented!()
        }
        fn lowest_cost(&self, yomi: &str, _: &LeftContext) -> Result<f32> {
            let cost = self.0.iter().find(|(it, _)| *it == yomi);
            Ok(cost.map_or(100.0, |(_, cost)| *cost))
        }
    }

    /// 数のあとの助詞は、そこだけを見ても直したほうが自然なときだけ直す
    #[test]
    fn test_correct_after_number() {
        let romkan = RomKanConverter::default_mapping().unwrap();
        let correct = |romaji, costs| {
            let context = LeftContext::default();
            correct_unnatural(&FakeEngine(costs), &romkan, romaji, 50.0, &context)
        };
        // 全体のコストは「2027もらう」のほうが低くても、「もある」は自然
        let costs = vec![("2027もらう", 20.0), ("もある", 8.0), ("もらう", 7.0)];
        assert_eq!(correct("2027moaru", costs), None);
        let costs = vec![("3にんまえ", 20.0), ("にんあめ", 20.0), ("にんまえ", 9.0)];
        assert_eq!(correct("3ninname", costs).as_deref(), Some("3ninnmae"));
        // 助詞で始まらないときと、「日」「月」に直すときは、全体のコストだけで決める
        let costs = vec![("7がつ", 20.0), ("があつ", 9.0), ("がつ", 9.0)];
        assert_eq!(correct("7gaatsu", costs).as_deref(), Some("7gatsu"));
        let costs = vec![("10じまで", 20.0), ("じゅまで", 9.0), ("じまで", 9.0)];
        assert_eq!(correct("10jumade", costs).as_deref(), Some("10jimade"));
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
