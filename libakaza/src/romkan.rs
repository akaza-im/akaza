use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::ops::Range;

use crate::config::{PunctuationStyle, SymbolStyle};
use crate::resource::detect_resource_path;
use anyhow::Context;
use log::info;
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct RomKanConfig {
    mapping: HashMap<String, Option<String>>,
    extends: Option<String>,
}

fn load_romkan_map(file_path: &str) -> anyhow::Result<HashMap<String, String>> {
    info!("Loading romkan map: {}", file_path);
    let got: RomKanConfig = serde_json::from_reader(BufReader::new(
        File::open(file_path).with_context(|| file_path.to_string())?,
    ))
    .with_context(|| format!("Cannot parse {file_path} as JSON"))?;

    if let Some(parent) = got.extends {
        // 継承しているので親を読み込む。
        // 再帰的な処理になる。
        let path = detect_resource_path("romkan", &format!("{parent}.json"))?;
        let mut parent = load_romkan_map(&path)?;

        for (k, v) in got.mapping {
            if let Some(v) = v {
                parent.insert(k, v);
            } else {
                parent.remove(&k);
            }
        }

        Ok(parent)
    } else {
        // 継承していないのでそのまま。
        Ok(got
            .mapping
            .iter()
            .filter(|(_, v)| v.is_some())
            .map(|(k, v)| (k.clone(), v.clone().unwrap()))
            .collect())
    }
}

/// 数字のあとに打ったとき、続きがローマ字になりそうでも英字のまま残す単位。
///
/// 「g」「m」や、「10mman」(10 万) の打ち間違いと紛らわしい「mm」は入れない
const UNITS: [&str; 48] = [
    "kg", "mg", "km", "cm", "ml", "kb", "mb", "gb", "tb", "hz", "px", "pt", "fps", "dpi", "bps",
    "kbps", "mbps", "gbps", "kcal", "mA", "mAh", "kA", "mV", "kV", "mW", "kW", "kWh", "MWh", "GWh",
    "Hz", "kHz", "MHz", "GHz", "THz", "kB", "KiB", "MiB", "GiB", "mL", "dL", "dB", "Pa", "hPa",
    "kPa", "MPa", "kbit", "Mbps", "Gbps",
];
/// 「10km/h」のように、単位のあとの「/」に続く単位
const PER_UNITS: [&str; 17] = [
    "h", "s", "m", "g", "l", "L", "d", "kg", "km", "cm", "mm", "mg", "ml", "mL", "dL", "min", "sec",
];
/// 単位に続けて打つ語。「10km/hayai」の「h」は単位ではない
const WORDS_AFTER_UNIT: [&str; 20] = [
    "no", "wo", "ha", "ga", "ni", "de", "to", "mo", "ka", "kara", "made", "yori", "da", "ijou",
    "ika", "miman", "gurai", "kurai", "hodo", "nara",
];
/// 助詞や「以上」などが続くときだけ単位とみなすもの。ローマ字の一部や打ち間違いと紛らわしい
const AMBIGUOUS_UNITS: [&str; 6] = ["mm", "g", "m", "l", "w", "v"];

/// 「A4」「PS5」のような、大文字と数字の並びの長さ。なければ 0
fn uppercase_code_len(src: &str) -> usize {
    let digits = src.trim_start_matches(|c: char| c.is_ascii_uppercase());
    if digits.len() == src.len() || !starts_with_digit(digits) {
        return 0;
    }
    src.len()
        - digits
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len()
}

fn starts_with_digit(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_digit())
}

fn ends_with_digit(s: &str) -> bool {
    s.ends_with(|c: char| c.is_ascii_digit())
}

fn can_follow_unit(rest: &str) -> bool {
    !rest.starts_with(|c: char| c.is_ascii_alphabetic())
        || WORDS_AFTER_UNIT.iter().any(|it| rest.starts_with(it))
}

/// 「500gijou」の「ijou」のように、母音で始まり、前の単位と続けるとかなになってしまう語が続くか
fn starts_with_word_joined_to_unit(rest: &str) -> bool {
    let is_phrase = |rest: &str| {
        !rest.starts_with(|c: char| c.is_ascii_alphabetic())
            || ["no", "ni", "de", "ha", "wo", "to", "mo", "ga", "da", "nara"]
                .iter()
                .any(|it| rest.starts_with(it))
    };
    rest.starts_with("ijou")
        || ["ika", "inai"]
            .iter()
            .any(|it| rest.strip_prefix(it).is_some_and(is_phrase))
        // 「100gatari」(100g あたり)。「100gatarinai」は「100 が足りない」
        || rest
            .strip_prefix("atari")
            .is_some_and(|it| !it.starts_with("na") && !it.starts_with("ma"))
}

/// 「ある」「あげる」「上がる」「余る」「与える」「合わせる」から、先頭の「a」を除いたもので始まるか。
///
/// 「10mgagemasu」は「10mg あげます」で、「10m が」ではない。「1mgagennkai」(1m が限界) や
/// 「1mgamarude」(1m がまるで) と区別するため、活用語尾まで見る
fn starts_with_verb_without_a(rest: &str) -> bool {
    let has_ending = |stem: &str, endings: &[&str]| {
        rest.strip_prefix(stem)
            .is_some_and(|it| endings.iter().any(|next| it.starts_with(next)))
    };
    // 下一段活用の語尾
    let ichidan = [
        "ru", "ta", "te", "ma", "na", "re", "ra", "ro", "yo", "sa", "tu", "tsu", "zu",
    ];
    // 「ルート」「累計」「留守」のほかは、「ru」で始まれば「ある」とみなす。「ruiha」は「あるいは」
    let is_aru = rest.starts_with("ru")
        && !["ru-", "rui", "rusu"].iter().any(|it| rest.starts_with(it))
        || rest.starts_with("ruiha");
    // 「まるで」「丸い」「丸 1 日」などのほかは、「maru」で始まれば「余る」とみなす
    let is_amaru = rest.strip_prefix("maru").is_some_and(|it| {
        let is_other = it.starts_with(|c: char| c == '-' || c.is_ascii_digit())
            || [
                "de", "i", "ku", "goto", "mi", "me", "ma", "ta", "ti", "chi", "tto", "kko", "kki",
                "naga", "nage", "noma", "nomi", "nouti", "nouchi", "da", "hada", "ya", "ara",
                "ann", "kaj", "kaz", "kari", "ko",
            ]
            .iter()
            .any(|next| it.starts_with(next));
        // 「余るでしょう」「余るみたい」「余るくらい」「余るまで」「余るだけ」
        let is_ending = [
            "desho", "desyo", "mita", "kura", "made", "dake", "daro", "koto", "tame", "tabi", "mae",
        ]
        .iter()
        .any(|next| it.starts_with(next));
        !is_other || is_ending
    });
    // 「10mgari」(あり) のあと。「100mgari-do」は「100m がリード」
    let is_end = |rest: &str| {
        !rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '-')
            || [
                "no", "to", "ka", "ko", "na", "dake", "hazu", "mono", "you", "ba",
            ]
            .iter()
            .any(|next| rest.starts_with(next))
    };
    is_aru
        || is_amaru
        || [
            "rima", "rina", "risou", "rieru", "reba", "rou", "tta", "tte", "wase",
        ]
        .iter()
        .any(|it| rest.starts_with(it))
        || rest.strip_prefix("ri").is_some_and(is_end)
        || has_ending("ge", &ichidan)
        || has_ending("tae", &ichidan)
        || has_ending(
            "ga",
            &["ru", "ri", "reba", "rou", "rana", "razu", "tta", "tte"],
        )
        || has_ending("ma", &["ri", "reba", "rana", "razu", "tta", "tte"])
}

/// 式のすぐあとに続く助詞など
const WORDS_AFTER_FORMULA: [&str; 25] = [
    "janai", "mataha", "igai", "nandesu", "tteiu", "no", "to", "de", "ni", "wo", "ha", "ga", "mo",
    "ka", "da", "nara", "nanode", "naru", "made", "yori", "shita", "sita", "deshita", "aruiha",
    "oyobi",
];

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'i' | 'u' | 'e' | 'o')
}

/// 「x=a」「x=2a」のように、母音の変数が語の一部と紛らわしいときに、変数のあとの語とみなすもの
const WORDS_AFTER_SHORT_FORMULA: [&str; 19] = [
    "notoki",
    "desu",
    "dearu",
    "nara",
    "toiu",
    "tteiu",
    "toshite",
    "dakara",
    "dattara",
    "janai",
    "nandesu",
    "mataha",
    "nitsuite",
    "igainotoki",
    "wo",
    "aruiha",
    "oyobi",
    "mosiku",
    "moshiku",
];

/// 式の変数 1 文字のあとで、式を終えられるか。`before` は変数の前の演算子で、「2y」のような係数の
/// あとでは `None`。`is_kana` は、2 文字以上のローマ字でかなになる並びで始まるか
fn can_end_with_variable(
    variable: char,
    before: Option<char>,
    rest: &str,
    is_kana: &dyn Fn(&str) -> bool,
) -> bool {
    let Some(next) = rest.chars().next() else {
        return true;
    };
    if !next.is_ascii_alphanumeric() {
        // 「x=a-puru」(アープル) の「a」
        return next != '-';
    }
    let starts_word = is_vowel(next) || is_kana(rest);
    // 「xi」は「ぃ」で、語の先頭には来ない
    if variable == 'x' && starts_word {
        return true;
    }
    if is_vowel(variable) && matches!(before, None | Some('=')) {
        // 「x=3ika」は「3 以下」、「x=ano」は「あの」
        // 「akatu」だけでは変数の「a」とわからないので、「akatux<」のように次の式まで見る
        let is_before_formula = ["katu", "katsu"].iter().any(|it| {
            rest.strip_prefix(it)
                .and_then(|it| it.strip_prefix(|c: char| c.is_ascii_lowercase()))
                .is_some_and(|it| it.starts_with(['=', '<', '>']))
        });
        return is_before_formula
            || WORDS_AFTER_SHORT_FORMULA
                .iter()
                .any(|it| rest.starts_with(it));
    }
    // 「1+yigai」「1+ynandesu」のように、かなにならない英字。「3kmade」の「k」は単位の一部
    let can_be_variable = before.is_some()
        || matches!(variable, 'a' | 'b' | 'n' | 't' | 'y' | 'z')
        || matches!(next, 'd' | 'j')
        || rest.starts_with("mataha");
    let is_unconverted = match variable {
        // 「njanai」(んじゃない) で始まる語はない
        'n' => !is_vowel(next) && !matches!(next, 'n' | 'y'),
        _ => !is_vowel(variable) && !is_kana(&format!("{variable}{rest}")),
    };
    (can_be_variable && is_unconverted && starts_word)
        || starts_with_word_after_formula(variable, rest)
}

/// 変数とつなげるとかなになるが、変数のあとの語とみなせるもの。「1+ano」「1+tto」「1+xigai」
fn starts_with_word_after_formula(variable: char, rest: &str) -> bool {
    WORDS_AFTER_FORMULA
        .iter()
        // 「sha」「cha」「kyori」は別のかな
        .filter(|it| !(**it == "ha" && matches!(variable, 's' | 'c')))
        .filter(|it| !(**it == "yori" && !matches!(variable, 'x' | 'y')))
        // 「x=1+ika」は「イカ」
        .filter(|it| !(**it == "ka" && variable == 'i'))
        // 「maruiha」(丸いは)、「moyobi」(も呼び) は、変数のあとの語ではない
        .filter(|it| {
            !(matches!(**it, "aruiha" | "oyobi") && !matches!(variable, 'b' | 'x' | 'y' | 'z'))
        })
        // 「x=1+kigai」は「危害」
        .filter(|it| !(**it == "igai" && !is_vowel(variable)))
        .any(|it| rest.starts_with(it))
}

/// 「pa-n=100」(パーン) の「n」のように、長音のあとの「ん」か
fn is_n_after_long_vowel(head: &str, c: char) -> bool {
    let mut before = head.chars().rev();
    c == 'n'
        && before.next() == Some('-')
        && before.next().is_some_and(is_vowel)
        && before.next().is_some_and(|c| c.is_ascii_alphabetic())
}

/// 「1.5」「1,000」「1e-3」の長さ
fn number_len(text: &str) -> usize {
    let mut len = 0;
    for (index, c) in text.char_indices() {
        let next = &text.as_bytes()[index + 1..];
        let is_separator =
            c == ',' && len > 0 && next.len() >= 3 && next[..3].iter().all(u8::is_ascii_digit);
        if !(c.is_ascii_digit()
            || is_separator
            || (c == '.' && starts_with_digit(&text[index + 1..])))
        {
            break;
        }
        len = index + 1;
    }
    if len > 0
        && let Some(exponent) = text[len..].strip_prefix('e')
    {
        let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        if starts_with_digit(digits) {
            let end = digits
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(digits.len());
            return text.len() - digits.len() + end;
        }
    }
    len
}

/// 項から始まる `text` のうち、式とみなせる長さ。「1-y=x」「2y」「(x+1)*a」
///
/// `before` は項の前の演算子。`has_comparator` は、ここまでに「=」などがあったか。
/// `is_long_vowel` は「a-i」(アーイ) のように長音かもしれない並びがあったか
fn formula_len(
    text: &str,
    before: Option<char>,
    has_comparator: bool,
    is_long_vowel: bool,
    is_kana: &dyn Fn(&str) -> bool,
) -> Option<usize> {
    // 「f(x)」の「f(」
    let function = text
        .strip_prefix(|c: char| c.is_ascii_alphabetic())
        .filter(|it| it.starts_with('('));
    let mut term = function.unwrap_or(text);
    // 「(-2*y)」の符号。「|y|」は絶対値
    while let Some(it) = term.strip_prefix(['(', '|']) {
        term = it.strip_prefix(['+', '-']).unwrap_or(it);
    }
    let open = text.len() - term.len();
    let number = number_len(term);
    let letter = (term[number..].chars().next()).filter(|c| c.is_ascii_alphabetic());
    let mut ends = vec![];
    if number > 0 {
        ends.push((number, None));
        // 「50kg=x」「5%=x」
        let unit = (UNITS.iter().chain(&["%"]))
            .filter(|unit| term[number..].starts_with(**unit))
            .map(|unit| number + unit.len())
            .filter(|end| !term[*end..].starts_with(|c: char| c.is_ascii_alphanumeric()))
            .max();
        ends.extend(unit.map(|end| (end, None)));
    }
    if let Some(letter) = letter {
        ends.push((number + 1, Some(letter)));
        // 「x1」
        let index = term[number + 1..]
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(term.len() - number - 1);
        if number == 0 && index > 0 {
            ends.push((1 + index, None));
        }
    }
    let mut longest = None;
    for (end, variable) in ends {
        let rest = term[end..].trim_start_matches([')', '|']);
        let len = text.len() - rest.len();
        debug_assert!(len >= open + end);
        let is_closed = term[end..].starts_with([')', '|']);
        let can_end = match variable {
            Some(variable) if !is_closed => {
                let before = before.filter(|_| number == 0);
                // 先頭の変数だけでは式にならない
                can_end_with_variable(variable, before, rest, is_kana)
            }
            _ => true,
        };
        if before.is_some() && can_end && (has_comparator || !is_long_vowel) {
            longest = longest.max(Some(len));
        }
        let comparator = ["<=", ">=", "==", "!=", "=", "<", ">"]
            .iter()
            .find(|it| rest.starts_with(**it));
        let (operator, operator_len) = match (comparator, rest.chars().next()) {
            (Some(it), _) => ('=', it.len()),
            (None, Some(c @ ('+' | '-' | '*' | '/' | '^'))) => (c, 1),
            // 「(x+1)(x-1)」「2(x+1)」
            (None, Some('(')) if is_closed || variable.is_none() => ('*', 0),
            _ => continue,
        };
        let next = &rest[operator_len..];
        let next = next.strip_prefix(['+', '-']).unwrap_or(next);
        let is_long_vowel = is_long_vowel
            || (matches!(operator, '-' | '/')
                && before.is_none()
                && number == 0
                && variable.is_some_and(is_vowel));
        if let Some(it) = formula_len(
            next,
            Some(operator),
            has_comparator || comparator.is_some(),
            is_long_vowel,
            is_kana,
        ) {
            longest = longest.max(Some(text.len() - next.len() + it));
        }
    }
    longest
}

/// 「x=1-y」「1/y=x」のような式の範囲。「=」の左右どちらかに、演算子や変数があるもの
fn formulas(src: &str, is_kana: &dyn Fn(&str) -> bool) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = vec![];
    if !src.contains(['=', '<', '>']) {
        return ranges;
    }
    for (start, c) in src.char_indices() {
        if ranges.last().is_some_and(|it| start < it.end) {
            continue;
        }
        let head = &src[..start];
        let is_start = match c {
            '(' | '|' => true,
            '.' => !ends_with_digit(head) && starts_with_digit(&src[start + 1..]),
            // 「-x=3」
            '-' | '+' => head.is_empty() || head.ends_with(','),
            '0'..='9' => !head.ends_with(|c: char| c.is_ascii_digit() || c == '.'),
            // 「ataihax=10」は「値は x=10」
            _ if c.is_ascii_alphabetic() => {
                (!head.ends_with(|c: char| c.is_ascii_alphanumeric())
                    && !is_n_after_long_vowel(head, c))
                    || (!is_vowel(c)
                        && c != 'n'
                        && head.ends_with(|c: char| is_vowel(c) || c == 'n'))
            }
            _ => false,
        };
        if !is_start {
            continue;
        }
        let sign = matches!(c, '-' | '+') as usize;
        // 「x=1-a,2-b」の「2-b」も右辺
        let is_right_side = head.ends_with(['=', '<', '>'])
            || (head.ends_with(',') && ranges.last().is_some_and(|it| it.end + 1 == start));
        if let Some(len) = formula_len(&src[start + sign..], None, false, false, is_kana)
            && (is_right_side || src[start..start + sign + len].contains(['=', '<', '>']))
        {
            ranges.push(start..start + sign + len);
        }
    }
    ranges
}

/// 「x=10」「n-1」のような、式の変数 1 文字かどうか。`head` は変数の前、`tail` はあとのローマ字
fn is_variable(head: &str, variable: char, tail: &str) -> bool {
    let Some(operator) = tail.chars().next() else {
        return false;
    };
    // 「x<=10」「x!=3」のような 2 文字の演算子を先に調べる
    let value = ["<=", ">=", "==", "!="]
        .iter()
        .find_map(|it| tail.strip_prefix(it))
        .unwrap_or(&tail[operator.len_utf8()..]);
    let value = value.strip_prefix(['+', '-']).unwrap_or(value);
    let value = match value.strip_prefix('.') {
        Some(fraction) if starts_with_digit(fraction) => fraction,
        _ => value,
    };
    // 「y=x+1」「x+y=10」「x=y」。「a-i」は「あーい」なので、「-」のあとは数字だけ
    let is_next_variable = operator != '-'
        && value.starts_with(|c: char| c.is_ascii_lowercase())
        && !value[1..].starts_with(|c: char| c.is_ascii_alphanumeric());
    if !starts_with_digit(value) && !is_next_variable {
        return false;
    }
    let is_word_start = !head.ends_with(|c: char| c.is_ascii_alphanumeric())
        && !is_n_after_long_vowel(head, variable);
    match operator {
        '!' if !tail.starts_with("!=") => false,
        // 「ataihax=10」でも、子音のあとに「=」は来ない
        '=' | '<' | '>' | '+' | '*' | '!' => {
            is_word_start
                || (!is_vowel(variable)
                    && variable != 'n'
                    && head.ends_with(|c: char| is_vowel(c) || c == 'n'))
        }
        // 「a-3」は「あー3」
        '-' => is_word_start && !is_vowel(variable),
        // 「x/2」。「a/i」は「あ・い」
        '/' => is_word_start && !is_vowel(variable) && !value.starts_with(is_vowel),
        _ => false,
    }
}

/// 数と単位のあいだに入る位
const MAGNITUDES: [&str; 7] = ["mann", "man", "senn", "sen", "oku", "tyou", "chou"];

/// 負の値になりやすい、かなで打つ単位
const SIGNED_COUNTERS: [&str; 12] = [
    "do",
    "enn",
    "en",
    "%",
    "pa-sento",
    "pa-sennto",
    "pointo",
    "poinnto",
    "tenn",
    "ten",
    "kenn",
    "ken",
];

/// 「ガー」「モー」で終わるカタカナ語の、「-」の前までのローマ字。「-100円」が続いても長音にする
const KATAKANA_ENDINGS: [&str; 7] = [
    "buroga", "finga", "finnga", "binega", "debaga", "esukimo", "eskimo",
];
/// 語の先頭から打ったときだけ、カタカナ語とみなすもの。「将来が」「期待が」「受信が」と紛らわしい
const KATAKANA_WORDS: [&str; 16] = [
    "taiga", "shuga", "syuga", "toriga", "hanga", "hannga", "singa", "sinnga", "shinga", "shinnga",
    "jaga", "zyaga", "ringa", "rinnga", "reiga", "raiga",
];

/// 助詞の「が」「も」のあとの「-」を負号とみなせるか。`tail` は「-」のあと。
///
/// 「ハンバーガー3個」「タイガー5」と紛らわしいので、負の値になりやすい単位が続くときだけにする
fn is_minus_after_ga(head: &str, tail: &str) -> bool {
    let is_particle = ["ga", "mo"].iter().any(|particle| {
        head.strip_suffix(particle)
            .is_some_and(|it| it.ends_with(['a', 'i', 'u', 'e', 'o', 'n']))
    });
    let is_katakana = KATAKANA_ENDINGS.iter().any(|it| head.ends_with(it))
        || (KATAKANA_WORDS.iter())
            .filter_map(|it| head.strip_suffix(it))
            .any(|it| !it.ends_with(|c: char| c.is_ascii_alphabetic()));
    if !starts_with_digit(tail.strip_prefix('.').unwrap_or(tail)) {
        return false;
    }
    let unit = tail.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ','));
    let unit = (MAGNITUDES.iter())
        .find_map(|it| unit.strip_prefix(it))
        .unwrap_or(unit);
    // 「-5m」。「-3mai」(3 枚) の「m」は単位ではない
    let is_short_unit = (AMBIGUOUS_UNITS.iter())
        .filter_map(|it| unit.strip_prefix(it))
        .any(|it| !it.starts_with(|c: char| c.is_ascii_alphabetic()));
    is_particle
        && !is_katakana
        && (is_short_unit
            || unit.starts_with(|c: char| c.is_ascii_uppercase())
            || (UNITS.iter().chain(&SIGNED_COUNTERS)).any(|it| unit.starts_with(it)))
}

/// 数のあとの単位まで含めて終わっているか。「-10mV」「5do」
fn ends_with_quantity(head: &str) -> bool {
    // 「-2m/s」「-2km/h」
    let head = (head.rsplit_once('/'))
        .filter(|(_, per)| PER_UNITS.contains(per))
        .map_or(head, |(it, _)| it);
    // 「-1.5V」のような大文字は、すべて単位とみなす
    let without_uppercase = head.trim_end_matches(|c: char| c.is_ascii_uppercase());
    let ends_with_number = |head: &str| {
        let is_digit = ends_with_digit(head);
        is_digit
            || (MAGNITUDES.iter())
                .filter_map(|it| head.strip_suffix(it))
                .any(ends_with_digit)
    };
    ends_with_number(without_uppercase)
        || (UNITS.iter().chain(&AMBIGUOUS_UNITS).chain(&SIGNED_COUNTERS))
            .filter_map(|it| head.strip_suffix(it))
            .any(ends_with_number)
}

/// 続く「-」を長音ではなく負号とみなせるところかどうか。
///
/// 「コーヒー3杯」「スーパー3階」と違い、助詞の「は」「を」のあとに長音は来ない
fn can_precede_minus(head: &str) -> bool {
    if head.is_empty() || head.ends_with(['(', '[', '=', '<', '>', '*', '+', ':', '~', ',']) {
        return true;
    }
    // 「気温は-5度」。「sha」「two」は別のかな
    let is_particle = ["ha", "wo"].iter().any(|particle| {
        head.strip_suffix(particle).is_some_and(|it| {
            it.ends_with(|c: char| {
                matches!(c, 'a' | 'i' | 'u' | 'e' | 'o' | 'n') || c.is_ascii_digit()
            })
        })
    });
    // 「-5から-1まで」。「カラー1」と違い、数のあとにある
    let after_number = head.strip_suffix("kara").is_some_and(ends_with_quantity);
    is_particle || after_number
}

#[derive(Debug)]
pub struct RomKanConverter {
    romkan_pattern: Regex,
    romkan_map: HashMap<String, String>,
}

impl RomKanConverter {
    pub fn new(mapping_name: &str) -> anyhow::Result<RomKanConverter> {
        Self::new_with_styles(
            mapping_name,
            PunctuationStyle::TableDefault,
            SymbolStyle::TableDefault,
        )
    }

    /// 句読点・記号スタイルでテーブルの該当キーを上書きして読み込む。
    /// スタイルが `TableDefault` の場合はテーブル既定のまま（従来の挙動）。
    pub fn new_with_styles(
        mapping_name: &str,
        punctuation_style: PunctuationStyle,
        symbol_style: SymbolStyle,
    ) -> anyhow::Result<RomKanConverter> {
        let mut romkan_map = load_romkan_map(mapping_name)?;
        // スタイルで上書きするのは、テーブル側でも句読点・記号として
        // 割り当てられているキー（または未割り当てのキー）だけにする。
        // JIS かな入力（romkan/kana.json）のように `.`=`る`、`/`=`め`、
        // `]`=`む`、`[`=`゜`（半濁点）と文字キーに割り当てられている場合は、
        // かな入力の割り当てを維持して上書きしない。
        fn apply_style(
            romkan_map: &mut HashMap<String, String>,
            key: &str,
            value: &str,
            style_values: &[&str],
        ) {
            match romkan_map.get(key) {
                Some(existing) if style_values.contains(&existing.as_str()) => {
                    romkan_map.insert(key.to_string(), value.to_string());
                }
                Some(_) => {}
                None => {
                    // 未割り当てでも、より長いキーの接頭辞になっている場合は
                    // その入力方式のシーケンスを壊さないよう追加しない。
                    let is_prefix = romkan_map
                        .keys()
                        .any(|k| k.len() > key.len() && k.starts_with(key));
                    if !is_prefix {
                        romkan_map.insert(key.to_string(), value.to_string());
                    }
                }
            }
        }
        if let Some((comma, period)) = punctuation_style.mapping() {
            apply_style(&mut romkan_map, ",", comma, &[",", "、"]);
            apply_style(&mut romkan_map, ".", period, &[".", "。"]);
        }
        if let Some((open, close, slash)) = symbol_style.mapping() {
            apply_style(&mut romkan_map, "[", open, &["[", "「"]);
            apply_style(&mut romkan_map, "]", close, &["]", "」"]);
            apply_style(&mut romkan_map, "/", slash, &["/", "・"]);
        }

        let mut romas = Vec::from_iter(romkan_map.keys());
        // 長いキーから一致させるようにする。
        romas.sort_by_key(|a| std::cmp::Reverse(a.len()));
        let mut pattern = String::from("(");
        for x in romas {
            pattern += &regex::escape(x);
            pattern += "|";
        }
        pattern += ".)";

        let romkan_pattern = Regex::new(&pattern).unwrap();

        Ok(RomKanConverter {
            romkan_pattern,
            romkan_map,
        })
    }

    pub fn default_mapping() -> anyhow::Result<RomKanConverter> {
        Self::new(&detect_resource_path("romkan", "default.json")?)
    }
}

impl RomKanConverter {
    pub fn to_hiragana(&self, src: &str) -> String {
        let mut result = String::new();
        let mut start = 0;
        for range in self.literals(src) {
            result += &self.convert(&src[start..range.start]);
            result += &src[range.clone()];
            start = range.end;
        }
        result + &self.convert(&src[start..])
    }

    fn convert(&self, src: &str) -> String {
        let src = self.normalize(src);
        let retval = self.romkan_pattern.replace_all(&src, |caps: &Captures| {
            let rom = caps.get(1).unwrap().as_str();
            (self.romkan_map.get(rom)).map_or_else(|| rom.to_string(), |it| it.to_string())
        });
        retval.into_owned()
    }

    /// 表のキーと比べられる形にする。文字の位置は変わらない。
    ///
    /// 「nn」を「n'」とみなすのは、「n'」だけが「ん」に割り当てられている表のため。AZIK のように「nn」が
    /// ある表や、かな入力のように「n」が別のかなの表では、そのままにする。
    fn normalize(&self, src: &str) -> String {
        let src = src.to_ascii_lowercase();
        if self.romkan_map.contains_key("n'") && !self.romkan_map.contains_key("nn") {
            src.replace("nn", "n'")
        } else {
            src
        }
    }

    /// かなにせず、打ったとおりに残す範囲。数字に付いた記号、単位、指数の「e」など
    /// (`docs/adr/0029-keep-letters-and-minus-with-numbers.md`)
    pub(crate) fn literals(&self, src: &str) -> Vec<Range<usize>> {
        let formulas = if self.is_romaji() {
            formulas(src, &|text| {
                self.romkan_map.iter().any(|(key, kana)| {
                    // 「zj」は「↓」
                    key.len() > 1
                        && kana.starts_with(|c| ('ぁ'..='ん').contains(&c))
                        && key.starts_with(|c: char| c.is_ascii_lowercase())
                        && text.starts_with(key.as_str())
                })
            })
        } else {
            vec![]
        };
        let mut ranges = vec![];
        let mut start = 0;
        while let Some(c) = src[start..].chars().next() {
            let is_in_formula = formulas.iter().any(|it| it.contains(&start));
            let len = self.literal_len(src, start, is_in_formula);
            if len > 0 {
                ranges.push(start..start + len);
            }
            start += len.max(c.len_utf8());
        }
        ranges
    }

    fn literal_len(&self, src: &str, position: usize, is_in_formula: bool) -> usize {
        // かな入力では、数字もかなのキー
        if !is_in_formula && !src.contains(|c: char| c.is_ascii_digit() && !self.is_mapped(c)) {
            return 0;
        }
        let (head, rest) = src.split_at(position);
        let Some(c) = rest.chars().next() else {
            return 0;
        };
        let tail = &rest[c.len_utf8()..];
        // 「x-1」「x/2」の「x」のあとか
        let is_after_variable = self.is_romaji()
            && head.chars().next_back().is_some_and(|c| {
                c.is_ascii_lowercase() && is_variable(&head[..head.len() - 1], c, rest)
            });
        let is_literal = match c {
            'a'..='z' | 'A'..='Z' if is_in_formula => true,
            '-' if is_in_formula && self.is_symbol("-", "ー") => true,
            '/' if is_in_formula && self.is_symbol("/", "・") => true,
            '-' if self.is_symbol("-", "ー") => {
                let is_fraction = tail.strip_prefix('.').is_some_and(starts_with_digit);
                // 「1-」のように、続きがまだないときも、打ったとおりにする
                (ends_with_digit(head) && (starts_with_digit(tail) || tail.is_empty()))
                    || (can_precede_minus(head) && (starts_with_digit(tail) || is_fraction))
                    || is_minus_after_ga(head, tail)
                    || is_after_variable
            }
            '.' if self.is_symbol(".", "。") => {
                let before_sign = head.strip_suffix(['-', '+']).unwrap_or(head);
                (starts_with_digit(tail)
                    && (is_in_formula
                        // 「x=1/.5」は式に含まれる
                        || ends_with_digit(head)
                        || can_precede_minus(before_sign)
                        // 「気温が-.5度」
                        || (head.ends_with('-') && is_minus_after_ga(before_sign, rest))))
                    // 「1.準備」のような、先頭の番号
                    || (!head.is_empty()
                        && head.bytes().all(|it| it.is_ascii_digit())
                        && tail.starts_with(|it: char| it.is_ascii_alphabetic()))
            }
            ',' if self.is_symbol(",", "、") => ends_with_digit(head) && starts_with_digit(tail),
            '/' if self.is_symbol("/", "・") => {
                (ends_with_digit(head) && starts_with_digit(tail)) || is_after_variable
            }
            // AZIK では「:」で長音を入れる
            ':' if self.is_symbol(":", "ー") => ends_with_digit(head) && starts_with_digit(tail),
            // 「A4」「PS5」
            'A'..='Z' if self.is_romaji() && uppercase_code_len(rest) > 0 => true,
            'a'..='z' if self.is_romaji() && is_variable(head, c, tail) => true,
            'a'..='z' | 'A'..='Z' if self.is_romaji() => return self.literal_letters(head, rest),
            _ => false,
        };
        is_literal as usize
    }

    /// 数字に続く `rest` のうち、英字のまま残す長さ
    fn literal_letters(&self, head: &str, rest: &str) -> usize {
        let is_percent = head.strip_suffix('%').is_some_and(ends_with_digit);
        if is_percent
            && rest
                .get(..3)
                .is_some_and(|it| it.eq_ignore_ascii_case("off"))
        {
            // 「10%offu」は「オッフ」を打っている途中かもしれない
            return if rest[3..].starts_with('u') { 0 } else { 3 };
        }
        if !is_percent && !ends_with_digit(head) {
            return 0;
        }
        // 「6.02e23」「1e+10」
        if let Some(exponent) = rest.strip_prefix(['e', 'E'])
            && self.romkan_map.get("e").is_some_and(|kana| kana == "え")
        {
            let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
            if starts_with_digit(digits) {
                return rest.len() - digits.len();
            }
        }
        // 「1st」「2nd」。「2ndesu」(2 んです) のように、続きがあるときは英字にしない
        let value = &head[head.trim_end_matches(|c: char| c.is_ascii_digit()).len()..];
        let suffix = match value.as_bytes() {
            [.., b'1', _] => "th",
            [.., b'1'] => "st",
            [.., b'2'] => "nd",
            [.., b'3'] => "rd",
            _ => "th",
        };
        if (rest.strip_prefix(suffix))
            .is_some_and(|it| !it.starts_with(|c: char| c.is_ascii_alphabetic()))
            // AZIK の「nd」は「ねん」
            && !self.romkan_map.contains_key(suffix)
        {
            return suffix.len();
        }
        // 「64bit」。「64bitto」は「64 ビット」
        if let Some(next) = rest.strip_prefix("bit")
            && !next.starts_with('t')
            && !self.romkan_map.contains_key("bt")
            && can_follow_unit(next)
        {
            return 3;
        }
        let unit = self.unit_len(rest);
        // 「10km/h」「5m/s」
        if self.is_symbol("/", "・") {
            let numerator = match unit {
                0 if rest.starts_with("mm/") => 2,
                0 if rest.starts_with(['g', 'm', 'l']) => 1,
                _ => unit,
            };
            if numerator > 0
                && let Some(per) = rest[numerator..].strip_prefix('/')
                && let Some(len) = PER_UNITS
                    .iter()
                    .filter(|it| per.strip_prefix(**it).is_some_and(can_follow_unit))
                    .map(|it| it.len())
                    .max()
            {
                return numerator + 1 + len;
            }
        }
        // 「500gijou」(500g 以上)。「gi」を「ぎ」にしない。「dai1gijou」は「第1議場」
        let number = head.trim_end_matches(|c: char| c.is_ascii_digit());
        if unit == 0
            && !number.ends_with("dai")
            && let Some(unit) = (AMBIGUOUS_UNITS.iter()).find(|it| {
                rest.strip_prefix(**it)
                    .is_some_and(starts_with_word_joined_to_unit)
            })
        {
            return unit.len();
        }
        unit
    }

    /// 「kg」「mA」のような単位や、「3D」「2FA」のように大文字で打った部分の長さ
    fn unit_len(&self, rest: &str) -> usize {
        let has_key = |unit: &str| {
            self.romkan_map
                .keys()
                .any(|key| key.starts_with(&unit[..2]))
        };
        // 「3mgurai」は「3m」「ぐらい」で、「3mg」ではない
        if (rest.get(1..)).is_some_and(|it| it.starts_with("gurai") || it.starts_with("goto")) {
            return 0;
        }
        // 「1mgatarinai」は「1m」「が足りない」。「1mgaru」「1mgatari」は「1mg」のまま
        if let Some(next) = rest.strip_prefix("mga")
            && !starts_with_verb_without_a(next)
            && !starts_with_word_joined_to_unit(&rest[2..])
        {
            return 0;
        }
        let unit = (UNITS.iter())
            .filter(|unit| rest.starts_with(**unit))
            // AZIK の「km」は「かも」
            .filter(|unit| unit.contains(|c: char| c.is_ascii_uppercase()) || !has_key(unit))
            .filter(|unit| !unit.ends_with('a') || can_follow_unit(&rest[unit.len()..]))
            .map(|unit| unit.len())
            .max();
        unit.unwrap_or_else(|| {
            rest.find(|c: char| !c.is_ascii_uppercase())
                .unwrap_or(rest.len())
        })
    }

    fn is_mapped(&self, c: char) -> bool {
        self.romkan_map.contains_key(c.to_string().as_str())
    }

    /// `key` が、標準の表のとおりの記号に割り当てられているかどうか。かな入力では、かなのキー
    fn is_symbol(&self, key: &str, kana: &str) -> bool {
        self.romkan_map.get(key).is_some_and(|it| it == kana)
    }

    /// 大文字で始まり、全体を英字のまま入力するローマ字かどうか。
    ///
    /// 「IME」や「Android」はそのまま入力し、「A4saizu」は「A4」のあとをかなにする。
    /// 「K8s」「I18n」のように、母音がなければかなではない。
    /// 「iPhone」のように、2 文字目から大文字のものも、そのまま入力する。
    pub fn is_latin_input(&self, src: &str) -> bool {
        let code_len = uppercase_code_len(src);
        let is_code_with_kana = code_len > 0
            && self.is_romaji()
            && src[code_len..]
                .split(|c: char| !c.is_ascii_lowercase())
                .next()
                .is_some_and(|it| it.contains(['a', 'i', 'u', 'e', 'o']));
        (src.starts_with(|c: char| c.is_ascii_uppercase()) && !is_code_with_kana)
            || (self.is_romaji() && starts_with_product_name(src))
    }

    /// `src` の末尾の文字を、かなにせずに残しているかどうか
    fn ends_with_literal(&self, src: &str) -> bool {
        self.literals(src)
            .last()
            .is_some_and(|it| it.end == src.len())
    }

    /// 末尾の `n` や `ny` のように、次の入力で「な」や「にゃ」に変わるかもしれない部分を切り離す。
    ///
    /// `hogen` は `("hoge", "n")` に、「ん」に決まっている `hogenn` は `("hogenn", "")` になる。
    /// `n` を「ん」に割り当てていない表（かな入力など）では切り離さない。
    pub fn split_pending_n<'a>(&self, src: &'a str) -> (&'a str, &'a str) {
        if self.romkan_map.get("n").is_none_or(|kana| kana != "ん") {
            return (src, "");
        }
        // 「10km/min」の「n」
        if self.ends_with_literal(src) {
            return (src, "");
        }
        let lower = self.normalize(src);
        let tokens: Vec<_> = self
            .romkan_pattern
            .find_iter(&lower)
            .map(|it| it.as_str())
            .collect();
        let pending = match tokens.as_slice() {
            [.., "n"] => 1,
            [.., "n", "y"] => 2,
            _ => 0,
        };
        src.split_at(src.len() - pending)
    }

    /// 入力の途中のローマ字から、読みの先頭としてありうるひらがなをすべて返す。
    ///
    /// `ose` は `おせ` だけ、`osew` は `おせわ` や `おせを` などになる。末尾の `n` も、`な` などに
    /// 変わりうるものとして扱う。続きがひらがなにならない入力では空になる。
    pub fn possible_prefixes(&self, src: &str) -> Vec<String> {
        if self.ends_with_literal(src) {
            return vec![self.to_hiragana(src)];
        }
        let (fixed, pending_n) = self.split_pending_n(src);
        let kana = self.to_hiragana(fixed) + pending_n;
        let fixed_kana = kana.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let pending = kana[fixed_kana.len()..].to_ascii_lowercase();
        if pending.is_empty() {
            return vec![kana];
        }
        let mut prefixes: Vec<String> = self
            .romkan_map
            .iter()
            .filter(|(romaji, _)| romaji.starts_with(&pending))
            .map(|(_, next)| fixed_kana.to_string() + next)
            .collect();
        prefixes.sort();
        prefixes.dedup();
        prefixes
    }

    /// 子音と母音を組み合わせるローマ字入力の表かどうか。かな入力や漢字直接入力では `false` になる
    pub(crate) fn is_romaji(&self) -> bool {
        self.romkan_map.get("ka").is_some_and(|kana| kana == "か")
    }

    /// かなにならずに残るローマ字のうち、最初のものの位置を返す。
    ///
    /// `arigtaou` は「ありgたおう」になるので 3 を返す。`arig` の `g` のように、続きを打てば
    /// かなになるかもしれない末尾の文字は、残ったものとして扱わない。
    pub fn find_unconverted(&self, src: &str) -> Option<usize> {
        let lower = self.normalize(src);
        let literals = self.literals(src);
        self.romkan_pattern
            .find_iter(&lower)
            .filter(|it| !literals.iter().any(|literal| literal.contains(&it.start())))
            .filter(|it| {
                it.as_str().starts_with(|c: char| c.is_ascii_alphabetic())
                    && !self.romkan_map.contains_key(it.as_str())
            })
            .map(|it| it.start())
            .find(|start| {
                let rest = &lower[*start..];
                !self.romkan_map.keys().any(|key| key.starts_with(rest))
            })
    }

    pub fn remove_last_char(&self, src: &str) -> String {
        if self.is_latin_input(src) || self.ends_with_literal(src) {
            let mut chars = src.chars();
            chars.next_back();
            return chars.as_str().to_string();
        }
        // 末尾だけを見て探すと、AZIK の「bka」(びんあ) の「ka」のように、前のかなの一部まで消してしまう
        let start = self.literals(src).last().map_or(0, |it| it.end);
        let lower = self.normalize(&src[start..]);
        let last = self.romkan_pattern.find_iter(&lower).last();
        let end = last.map_or(src.len(), |it| start + it.start());
        src[..end].to_string()
    }
}

/// 「iPhone」「iOS」「eBay」のように、小文字の i か e に大文字の子音が続く名前で始まるか
fn starts_with_product_name(src: &str) -> bool {
    src.strip_prefix(['i', 'e']).is_some_and(|rest| {
        rest.starts_with(|c: char| c.is_ascii_uppercase() && !"AIUEO".contains(c))
            || rest.starts_with("OS")
    })
}

#[cfg(test)]
mod tests {
    use log::LevelFilter;

    use super::*;

    #[test]
    fn test_to_hiragana_simple() -> anyhow::Result<()> {
        let converter = RomKanConverter::default_mapping()?;
        assert_eq!(converter.to_hiragana("aiu"), "あいう");
        Ok(())
    }

    #[test]
    fn test_possible_prefixes() -> anyhow::Result<()> {
        let converter = RomKanConverter::default_mapping()?;
        assert_eq!(converter.possible_prefixes("ose"), ["おせ"]);
        assert_eq!(converter.possible_prefixes("osenn"), ["おせん"]);

        let has = |src: &str, kana: &str| {
            let prefixes = converter.possible_prefixes(src);
            prefixes.iter().any(|it| it == kana)
        };
        assert!(has("osew", "おせわ"));
        assert!(!has("osew", "おせか"));
        assert!(has("kaigin", "かいぎの"));
        assert!(has("kaigin", "かいぎん"));
        assert!(has("kiny", "きにゅ"));
        assert!(!has("kiny", "きの"));
        assert!(has("yak", "やく"));
        assert!(has("yakk", "やっか"));
        assert!(has("yaky", "やきゅ"));
        assert!(converter.possible_prefixes("osewq").is_empty());
        Ok(())
    }

    #[test]
    fn test_to_hiragana() -> anyhow::Result<()> {
        let data = [
            ("a", "あ"),
            ("ba", "ば"),
            ("hi", "ひ"),
            ("wahaha", "わはは"),
            ("thi", "てぃ"),
            ("better", "べってr"),
            ("[", "「"),
            ("]", "」"),
            ("wo", "を"),
            ("du", "づ"),
            ("we", "うぇ"),
            ("di", "ぢ"),
            ("fu", "ふ"),
            ("ti", "ち"),
            ("wi", "うぃ"),
            ("we", "うぇ"),
            ("wo", "を"),
            ("z,", "‥"),
            ("z.", "…"),
            ("/", "・"),
            ("z/", "・"),
            ("z[", "『"),
            ("z]", "』"),
            ("du", "づ"),
            ("di", "ぢ"),
            ("fu", "ふ"),
            ("ti", "ち"),
            ("wi", "うぃ"),
            ("we", "うぇ"),
            ("wo", "を"),
            ("sorenawww", "それなwww"),
            ("komitthi", "こみってぃ"),
            ("ddha", "っでゃ"),
            ("zzye", "っじぇ"),
            ("tanni", "たんい"),
        ];
        let converter = RomKanConverter::default_mapping()?;
        for (rom, kana) in data {
            assert_eq!(converter.to_hiragana(rom), kana);
        }
        Ok(())
    }

    /// 数字の前の「-」は長音にしない
    #[test]
    fn test_hyphen_in_numbers() -> anyhow::Result<()> {
        let data = [
            ("03-1234-5678", "03-1234-5678"),
            ("2026-12-31", "2026-12-31"),
            ("1-2-3", "1-2-3"),
            ("10-20nin", "10-20にん"),
            ("basho3-4gou", "ばしょ3-4ごう"),
            ("-5do", "-5ど"),
            // 長音
            ("ra-menn", "らーめん"),
            ("2-", "2-"),
            ("2-ru", "2ーる"),
            ("3ra-menn", "3らーめん"),
            ("1-ru", "1ーる"),
            ("ko-su2", "こーす2"),
            ("ru-to66", "るーと66"),
            ("ke-ki2ko", "けーき2こ"),
            ("mane-3", "まねー3"),
            ("-", "ー"),
            ("1--2", "1ーー2"),
        ];
        for table in ["default", "atok", "azik"] {
            let converter = RomKanConverter::new(&format!("../romkan/{table}.json"))?;
            for (src, expected) in data {
                // AZIK は「nn」などの割り当てが違うので、数字だけの入力を比べる
                if table != "azik" || !src.contains(|c: char| c.is_ascii_alphabetic()) {
                    assert_eq!(converter.to_hiragana(src), expected, "{table} {src}");
                }
            }
        }

        // かな入力の数字と「-」は、かなのキー
        let kana = RomKanConverter::new("../romkan/kana.json")?;
        assert_eq!(kana.to_hiragana("3-3"), "あほあ");
        Ok(())
    }

    #[test]
    fn test_find_unconverted() -> anyhow::Result<()> {
        let converter = RomKanConverter::default_mapping()?;
        for (src, expected) in [
            ("arigtaou", Some(3)),
            ("arigatou", None),
            // 続きを打てば、かなになる
            ("arig", None),
            ("ariky", None),
            ("arikk", None),
            ("arigt", Some(3)),
            // 位置は、nn があってもずれない
            ("tannigtu", Some(5)),
            ("sorenawww", Some(6)),
            ("1.5", None),
        ] {
            assert_eq!(converter.find_unconverted(src), expected, "{src}");
        }
        Ok(())
    }

    #[test]
    fn test_split_pending_n() -> anyhow::Result<()> {
        let converter = RomKanConverter::default_mapping()?;
        for (src, expected) in [
            ("hogen", ("hoge", "n")),
            ("hogeN", ("hoge", "N")),
            ("meny", ("me", "ny")),
            ("n", ("", "n")),
            // 「んn」。3 つ目の n は、まだ「な」になるかもしれない
            ("honnn", ("honn", "n")),
            ("hogenn", ("hogenn", "")),
            ("hogena", ("hogena", "")),
            // 「ん」のあとに子音が続いたら、「ん」に決まる
            ("kanj", ("kanj", "")),
            ("sorenawww", ("sorenawww", "")),
            ("", ("", "")),
        ] {
            assert_eq!(converter.split_pending_n(src), expected, "{src}");
        }

        // かな入力の n は「み」
        let kana = RomKanConverter::new("../romkan/kana.json")?;
        assert_eq!(kana.split_pending_n("n"), ("n", ""));
        Ok(())
    }

    #[test]
    fn remove_last_char() -> anyhow::Result<()> {
        let _ = env_logger::builder()
            .filter_level(LevelFilter::Info)
            .try_init();

        let cases: Vec<(&str, &str)> = vec![
            ("aka", "a"),
            ("sona", "so"),
            ("son", "so"),
            ("sonn", "so"),
            ("sonnna", "sonn"),
            ("sozh", "so"),
        ];
        let romkan = RomKanConverter::default_mapping()?;
        for (src, expected) in cases {
            let got = romkan.remove_last_char(src);
            assert_eq!(got, expected);
        }
        Ok(())
    }

    #[test]
    fn test_atok() -> anyhow::Result<()> {
        let _ = env_logger::builder()
            .filter_level(LevelFilter::Info)
            .try_init();

        let converter = RomKanConverter::new("../romkan/atok.json")?;
        assert_eq!(converter.to_hiragana("aiu"), "あいう");
        // zya が null で上書きされて消えてる
        assert_eq!(converter.to_hiragana("zya"), "zや");
        // 追加したぶんが効いてる
        assert_eq!(converter.to_hiragana("tso"), "つぉ");
        Ok(())
    }

    #[test]
    fn test_punctuation_and_symbol_styles() -> anyhow::Result<()> {
        let path = detect_resource_path("romkan", "default.json")?;
        let converter = RomKanConverter::new(&path)?;
        assert_eq!(converter.to_hiragana(",./[]"), "、。・「」");

        let cases = [
            (
                PunctuationStyle::Japanese,
                SymbolStyle::Japanese,
                "、。・「」",
            ),
            (PunctuationStyle::Western, SymbolStyle::Western, ",./[]"),
            (
                PunctuationStyle::JapaneseCommaWesternPeriod,
                SymbolStyle::JapaneseBracketWesternSlash,
                "、./「」",
            ),
            (
                PunctuationStyle::WesternCommaJapanesePeriod,
                SymbolStyle::WesternBracketJapaneseSlash,
                ",。・[]",
            ),
        ];
        for (punctuation, symbol, expected) in cases {
            let converter = RomKanConverter::new_with_styles(&path, punctuation, symbol)?;
            assert_eq!(converter.to_hiragana(",./[]"), expected);
            // 通常のかな変換には影響しない。
            assert_eq!(converter.to_hiragana("aiu"), "あいう");
        }
        Ok(())
    }

    /// 助詞や「(」のあとの「-」は負号にする。長音と紛らわしいところでは、今までどおり長音にする
    #[test]
    fn test_minus_in_sentence() -> anyhow::Result<()> {
        let converter = RomKanConverter::default_mapping()?;
        for (src, expected) in [
            ("kionnha-5do", "きおんは-5ど"),
            ("sagakuwo-500ennni", "さがくを-500えんに"),
            ("-5kara-1made", "-5から-1まで"),
            ("-5dokara-1do", "-5どから-1ど"),
            ("(-3)", "(-3)"),
            ("x=-3", "x=-3"),
            ("kionnha-.5do", "きおんは-.5ど"),
            ("ko-hi-3hai", "こーひー3はい"),
            ("su-pa-3kai", "すーぱー3かい"),
            ("kara-3", "からー3"),
            ("hannba-ga-3ko", "はんばーがー3こ"),
            ("sha-3", "しゃー3"),
            ("ha-3", "はー3"),
            ("ha-to3", "はーと3"),
        ] {
            assert_eq!(converter.to_hiragana(src), expected, "{src}");
        }
        Ok(())
    }

    /// 数字に付いた単位、指数、大文字を英字のまま残す
    #[test]
    fn test_letters_after_number() -> anyhow::Result<()> {
        let converter = RomKanConverter::default_mapping()?;
        for (src, expected) in [
            ("6.02e23", "6.02e23"),
            ("1e+10", "1e+10"),
            ("1.2e-3", "1.2e-3"),
            ("6.02E23", "6.02E23"),
            ("100enn", "100えん"),
            ("3e", "3え"),
            ("3he", "3へ"),
            ("3kmaruita", "3kmあるいた"),
            ("10kgyaseta", "10kgやせた"),
            ("2000kcalno", "2000kcalの"),
            ("A4saizu", "A4さいず"),
            ("kamihaB5de", "かみはB5で"),
            ("PS5wo", "PS5を"),
            ("Kyou3ji", "きょう3じ"),
            ("3kai", "3かい"),
            ("3kyaku", "3きゃく"),
            ("3gatsu", "3がつ"),
            ("10mann", "10まん"),
            ("5mAwo", "5mAを"),
            ("1GBno", "1GBの"),
            ("2FA", "2FA"),
            ("3LDKni", "3LDKに"),
            ("30%OFFno", "30%OFFの"),
            ("10%off", "10%off"),
            ("10%ofu", "10%おふ"),
            ("10km/hdesu", "10km/hです"),
            ("5m/s", "5m/s"),
            ("10mg/kg", "10mg/kg"),
            ("10km/hgurai", "10km/hぐらい"),
            ("10km/hayai", "10km・はやい"),
            ("10kai/hi", "10かい・ひ"),
            ("10kmz/h", "10km・h"),
            ("kg", "kg"),
            ("3mgurai", "3mぐらい"),
            ("10mgoto", "10mごと"),
            // 「m」のあとの「が」と「mg」
            ("1mgatarinai", "1mがたりない"),
            ("100mgahasireru", "100mがはしれる"),
            ("1mgwo", "1mgを"),
            ("500mgga", "500mgが"),
            ("1mgaru", "1mgある"),
            ("100mgarebajuubunn", "100mgあればじゅうぶん"),
            ("10mgataeru", "10mgあたえる"),
            ("5mgawaseru", "5mgあわせる"),
            ("10mgagemasu", "10mgあげます"),
            ("10mgagenai", "10mgあげない"),
            ("10mgagatta", "10mgあがった"),
            ("10mgamaru", "10mgあまる"),
            ("1mgagennkai", "1mがげんかい"),
            ("1mgamarude", "1mがまるで"),
            ("100mgari-do", "100mがりーど"),
            ("100mgarekidai", "100mがれきだい"),
            ("100mgari", "100mgあり"),
            ("10mgarunndesu", "10mgあるんです"),
            ("10mgaruiha", "10mgあるいは"),
            ("100mgaru-to", "100mがるーと"),
            ("100mgaruikei", "100mがるいけい"),
            ("100mgarimasu", "100mgあります"),
            ("1mgatari", "1mgあたり"),
            // 母音で始まる語の前の単位
            ("500gijou", "500gいじょう"),
            ("5mmika", "5mmいか"),
            ("5mikasa", "5みかさ"),
            ("500ga", "500が"),
            ("1miri", "1みり"),
            ("10giga", "10ぎが"),
            ("60km/hmimann", "60km/hみまん"),
            ("5mm/h", "5mm/h"),
            ("10mman", "10mまん"),
            // 式の変数
            ("x=10kg", "x=10kg"),
            ("y=x+1", "y=x+1"),
            ("x=-.5", "x=-.5"),
            ("x<=10", "x<=10"),
            ("x=1+y", "x=1+y"),
            ("x=2*y", "x=2*y"),
            ("x=1-y", "x=1-y"),
            ("x=1+a", "x=1+a"),
            ("x=1+ka", "x=1+か"),
            ("x=1+ynotoki", "x=1+yのとき"),
            ("x=1+ydesu", "x=1+yです"),
            ("x=1+anotoki", "x=1+aのとき"),
            ("x=1/ydesu", "x=1/yです"),
            ("x=1+yigainotoki", "x=1+yいがいのとき"),
            ("x=1+ynandesu", "x=1+yなんです"),
            ("x=1+ytteiu", "x=1+yっていう"),
            ("x=1-yigai", "x=1-yいがい"),
            ("x=2yigai", "x=2yいがい"),
            ("x=1+xigai", "x=1+xいがい"),
            ("x=1/(-2*y)", "x=1/(-2*y)"),
            ("x=1/(2)", "x=1/(2)"),
            ("x=1/.5", "x=1/.5"),
            ("x=1-.5", "x=1-.5"),
            ("x=1/-.25", "x=1/-.25"),
            ("x=1+y.", "x=1+y。"),
            (".5=x", ".5=x"),
            ("50kg=x", "50kg=x"),
            ("5%<x", "5%<x"),
            ("f(1e3)=1", "f(1e3)=1"),
            ("x=1,000+y", "x=1,000+y"),
            ("x=1--5", "x=1--5"),
            ("x=1+-y", "x=1+-y"),
            ("x=1/|y|", "x=1/|y|"),
            ("2(x+1)=y", "2(x+1)=y"),
            ("f((x+1)(x-1))=1", "f((x+1)(x-1))=1"),
            ("x=1/(-2)", "x=1/(-2)"),
            ("x=1-(-2)", "x=1-(-2)"),
            ("x=-(y-1)", "x=-(y-1)"),
            ("-x-1=y", "-x-1=y"),
            ("x=3kg", "x=3kg"),
            ("x=1+kigai", "x=1+きがい"),
            ("x=1+zjanai", "x=1+zじゃない"),
            ("x=2kjanai", "x=2kじゃない"),
            ("x=2adesu", "x=2aです"),
            ("a=-b", "a=-b"),
            ("x=a-b", "x=a-b"),
            ("f(x,y)=x-y", "f(x、y)=x-y"),
            ("suki=ai", "すき=あい"),
            ("namae=a-to", "なまえ=あーと"),
            ("x=2xijou", "x=2xいじょう"),
            ("x=3kmmade", "x=3kmまで"),
            ("x=5cmijou", "x=5cmいじょう"),
            ("1-y=x", "1-y=x"),
            ("1/y=x", "1/y=x"),
            ("2*y=x", "2*y=x"),
            ("1+y=x", "1+y=x"),
            ("1-y=xnotoki", "1-y=xのとき"),
            ("y=(x+1)*a", "y=(x+1)*a"),
            ("a-3=b", "a-3=b"),
            ("f(x)=x-1", "f(x)=x-1"),
            ("y=f(x)+1", "y=f(x)+1"),
            ("x=2y-1", "x=2y-1"),
            ("kotae=3-a", "こたえ=3-a"),
            ("x=3ika", "x=3いか"),
            ("x=3kai", "x=3かい"),
            ("x=1+sato-", "x=1+さとー"),
            ("namae=a-to3", "なまえ=あーと3"),
            ("namae=a-3", "なまえ=あー3"),
            ("10mgamarukedo", "10mgあまるけど"),
            ("10mgamarunndesu", "10mgあまるんです"),
            ("1mgamarui", "1mがまるい"),
            ("10mgamarutame", "10mgあまるため"),
            ("x=1+ika", "x=1+いか"),
            ("basho=1-a,2-b", "ばしょ=1-a、2-b"),
            ("heya=3-a-2", "へや=3-a-2"),
            ("pa-n=100enn", "ぱーん=100えん"),
            ("x-n=3", "x-n=3"),
            ("x!=3", "x!=3"),
            ("y=x-1", "y=x-1"),
            ("x+y=10", "x+y=10"),
            ("x=y=1", "x=y=1"),
            ("a-i", "あーい"),
            ("a/i", "あ・い"),
            ("y=x/2", "y=x/2"),
            ("x/y=2", "x/y=2"),
            ("dai1gijou", "だい1ぎじょう"),
            ("ataiha,y=-1", "あたいは、y=-1"),
            ("x-1", "x-1"),
            ("a-3", "あー3"),
            ("x+1", "x+1"),
            // 「が」のあとの負号
            ("kionnga-5do", "きおんが-5ど"),
            ("sagakuga-500enn", "さがくが-500えん"),
            ("riekiga-3mannenn", "りえきが-3まんえん"),
            ("hanba-ga-3ko", "はんばーがー3こ"),
            ("hanba-ga-300enn", "はんばーがー300えん"),
            ("taiga-5do", "たいがー5ど"),
            ("kionnga-5", "きおんがー5"),
            ("hanga-100enn", "はんがー100えん"),
            ("buroga-500enn", "ぶろがー500えん"),
            ("esukimo-100enn", "えすきもー100えん"),
            ("shouraiga-5%", "しょうらいが-5%"),
            ("iraiga-3kenn", "いらいが-3けん"),
            ("taihannga-5%", "たいはんが-5%"),
            ("kouhannga-5%", "こうはんが-5%"),
            ("sukoaga-3tenn", "すこあが-3てん"),
            ("kionnga-.5do", "きおんが-.5ど"),
            ("kionnmo-.5do", "きおんも-.5ど"),
            ("dennatuga-1.5V", "でんあつが-1.5V"),
            ("-1.5Vkara-0.5V", "-1.5Vから-0.5V"),
            ("-2m/skara-1m/s", "-2m/sから-1m/s"),
            ("-2km/hkara-1km/h", "-2km/hから-1km/h"),
            ("sokudoga-2m/s", "そくどが-2m/s"),
            ("-10mannennkara-5mannenn", "-10まんえんから-5まんえん"),
            ("-10pa-sentokara-5pa-sento", "-10ぱーせんとから-5ぱーせんと"),
            ("zougennga-3kenn", "ぞうげんが-3けん"),
            ("hyoukouga-5m", "ひょうこうが-5m"),
            ("taiga-3mai", "たいがー3まい"),
            // 範囲の終わりの負号
            ("-10mVkara-5mV", "-10mVから-5mV"),
            ("-5mkara-1m", "-5mから-1m"),
            ("kara-1", "からー1"),
            ("3kgurai", "3kぐらい"),
            ("64bitno", "64bitの"),
            ("64bitto", "64びっと"),
            ("2nd", "2nd"),
            ("2ndesu", "2んです"),
            ("11th", "11th"),
            ("10tho", "10てょ"),
        ] {
            assert_eq!(converter.to_hiragana(src), expected, "{src}");
        }
        assert_eq!(converter.remove_last_char("5mA"), "5m");
        assert_eq!(converter.remove_last_char("3km"), "3k");
        assert_eq!(converter.remove_last_char("1e5"), "1e");
        assert_eq!(converter.split_pending_n("10km/min"), ("10km/min", ""));

        for (src, expected) in [
            ("IME", true),
            ("Android", true),
            ("A4", true),
            ("H2O", true),
            ("A4s", true),
            ("A4sa", false),
            ("I18n", true),
            ("K8s", true),
            ("a4", false),
            ("iPhone15", true),
            ("iOS", true),
            ("eBay", true),
            ("iE", false),
            ("kYou", false),
        ] {
            assert_eq!(converter.is_latin_input(src), expected, "{src}");
        }

        // かな入力では、大文字は小さいかなや「っ」
        assert!(!RomKanConverter::new("../romkan/kana.json")?.is_latin_input("iZ"));

        // AZIK の「km」は「かも」、かな入力の数字はかな
        let azik = RomKanConverter::new("../romkan/azik.json")?;
        for (src, expected) in [
            ("3km", "3かも"),
            ("2022nd", "2022ねん"),
            ("10th", "10つう"),
            ("3bit", "3びt"),
        ] {
            assert_eq!(azik.to_hiragana(src), expected, "{src}");
        }
        assert_eq!(azik.to_hiragana("10:30"), "10:30");
        let kana = RomKanConverter::new("../romkan/kana.json")?;
        assert_eq!(kana.to_hiragana("3e-3"), "あいほあ");
        Ok(())
    }

    /// 数字にはさまれた「/」は、日付や分数として半角のままにする
    #[test]
    fn test_slash_in_numbers() -> anyhow::Result<()> {
        let path = detect_resource_path("romkan", "default.json")?;
        for style in [SymbolStyle::TableDefault, SymbolStyle::Japanese] {
            let converter =
                RomKanConverter::new_with_styles(&path, PunctuationStyle::TableDefault, style)?;
            for (src, expected) in [
                ("12/31", "12/31"),
                ("2027/1/1ni", "2027/1/1に"),
                ("1/2", "1/2"),
                // 中黒
                ("a/i", "あ・い"),
                ("1/", "1・"),
                ("1/ringo", "1・りんご"),
                ("/2", "・2"),
                ("1z/2", "1・2"),
            ] {
                assert_eq!(converter.to_hiragana(src), expected, "{style:?} {src}");
            }
        }
        Ok(())
    }

    /// 数字にはさまれた「.」「,」は、小数点や桁区切りとして半角のままにする
    #[test]
    fn test_decimal_point_and_thousands_separator() -> anyhow::Result<()> {
        let path = detect_resource_path("romkan", "default.json")?;
        let cases = [
            ("3.14", "3.14", "3.14"),
            ("2,798enn", "2,798えん", "2,798えん"),
            ("2,3niti", "2,3にち", "2,3にち"),
            ("1,234,567.8", "1,234,567.8", "1,234,567.8"),
            // 句読点
            ("1.", "1。", "1."),
            ("1,", "1、", "1,"),
            ("desu.1", "です。1", "です.1"),
            ("1.desu.", "1.です。", "1.です."),
            ("mein3.ringo", "めいん3。りんご", "めいん3.りんご"),
            ("a.5", "あ。5", "あ.5"),
            (".", "。", "."),
            // 0 を省いた小数と、先頭の番号
            (".5", ".5", ".5"),
            ("-.5", "-.5", "-.5"),
            ("1.ringo", "1.りんご", "1.りんご"),
            ("1..2", "1。。2", "1..2"),
        ];
        for (src, japanese, western) in cases {
            for (style, expected) in [
                (PunctuationStyle::TableDefault, japanese),
                (PunctuationStyle::Japanese, japanese),
                (PunctuationStyle::Western, western),
            ] {
                let converter =
                    RomKanConverter::new_with_styles(&path, style, SymbolStyle::TableDefault)?;
                assert_eq!(converter.to_hiragana(src), expected, "{style:?} {src}");
            }
        }

        // かな入力の「.」は、かなのキー
        let kana = RomKanConverter::new("../romkan/kana.json")?;
        assert_eq!(kana.to_hiragana("3.3"), "あるあ");
        Ok(())
    }

    #[test]
    fn test_styles_do_not_overwrite_kana_input() -> anyhow::Result<()> {
        // JIS かな入力では `.`=`る`、`/`=`め`、`]`=`む`、`[`=`゜`（半濁点）
        // という文字キーの割り当てを、句読点・記号スタイルで上書きしない。
        for (punctuation, symbol) in [
            (PunctuationStyle::Japanese, SymbolStyle::Japanese),
            (PunctuationStyle::Western, SymbolStyle::Western),
        ] {
            let converter =
                RomKanConverter::new_with_styles("../romkan/kana.json", punctuation, symbol)?;
            assert_eq!(converter.to_hiragana("./]["), "るめむ゜");
            // 半濁点の後置シーケンスも維持される。
            assert_eq!(converter.to_hiragana("f["), "ぱ");
            // 通常のかな入力にも影響しない。
            assert_eq!(converter.to_hiragana("3e"), "あい");
        }
        Ok(())
    }

    #[test]
    fn test_azik() -> anyhow::Result<()> {
        let _ = env_logger::builder()
            .filter_level(LevelFilter::Info)
            .try_init();

        let converter = RomKanConverter::new("../romkan/azik.json")?;
        assert_eq!(converter.to_hiragana("dn"), "だん");
        assert_eq!(converter.to_hiragana("kannzi"), "かんじ");
        assert_eq!(converter.to_hiragana("100enn"), "100えん");
        let kana = RomKanConverter::new("../romkan/kana.json")?;
        assert_eq!(kana.to_hiragana("nn"), "みみ");
        // 「n'」だけがある表では、「nn」も「ん」にする
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("custom.json");
        std::fs::write(&path, r#"{"mapping": {"a": "あ", "na": "な", "n'": "ん"}}"#)?;
        let custom = RomKanConverter::new(path.to_str().unwrap())?;
        assert_eq!(custom.to_hiragana("anna"), "あんあ");
        assert_eq!(custom.find_unconverted("anna"), None);
        Ok(())
    }

    /// 末尾の 1 文字だけを消し、前の文字を崩さない
    #[test]
    fn test_remove_last_char_keeps_previous_kana() -> anyhow::Result<()> {
        let path = detect_resource_path("romkan", "azik.json")?;
        let azik = RomKanConverter::new(&path)?;
        // 「bk」は「びん」。「ka」を消して「b」を残してはいけない
        assert_eq!(azik.to_hiragana("bka"), "びんあ");
        assert_eq!(azik.remove_last_char("bka"), "bk");

        // 「nn」は「ん」なので、2 文字まとめて消す
        assert_eq!(azik.to_hiragana("kann"), "かん");
        assert_eq!(azik.remove_last_char("kann"), "ka");

        // 「nn」は「ん」なので、「na」を消して「n」を残してはいけない
        let default = RomKanConverter::default_mapping()?;
        assert_eq!(default.to_hiragana("honna"), "ほんあ");
        assert_eq!(default.remove_last_char("honna"), "honn");

        // 英字のまま入力しているときは、「ご」とはみなさず 1 文字ずつ消す
        assert_eq!(default.remove_last_char("Go"), "G");
        assert_eq!(default.remove_last_char("iPhone"), "iPhon");
        // 「A4」のあとは、かなとして消す
        assert_eq!(default.remove_last_char("A4saizu"), "A4sai");
        Ok(())
    }
}

/// どんな入力でも成り立つはずの性質を、ランダムな入力で確かめる
#[cfg(test)]
mod random_tests {
    use std::sync::LazyLock;

    use proptest::prelude::*;
    use proptest::sample::select;

    use super::*;

    static TABLES: LazyLock<Vec<(&str, RomKanConverter)>> = LazyLock::new(|| {
        ["default", "azik", "atok", "kana", "tut"]
            .map(|name| {
                let path = format!("{}/../romkan/{name}.json", env!("CARGO_MANIFEST_DIR"));
                (name, RomKanConverter::new(&path).unwrap())
            })
            .into()
    });

    fn table() -> impl Strategy<Value = &'static (&'static str, RomKanConverter)> {
        (0..TABLES.len()).prop_map(|index| &TABLES[index])
    }

    fn romaji_table() -> impl Strategy<Value = &'static (&'static str, RomKanConverter)> {
        let tables: Vec<_> = TABLES.iter().filter(|it| it.1.is_romaji()).collect();
        select(tables)
    }

    /// 単位や式の規則にかかりやすい文字の並び
    fn typed() -> impl Strategy<Value = String> {
        let word = select(
            &[
                "ka", "nn", "n", "sha", "tte", "ga", "ha", "kara", "kg", "mm", "km/h", "mA", "x",
                "=", "<", "ann", "1", "20", "300", "-", ".", ",", "/", ":", "(", ")", "+", "%",
                "A", "PS", "i", "e", "th", "bit", "'", "[", " ",
            ][..],
        );
        prop_oneof![
            3 => prop::collection::vec(word, 0..8).prop_map(|it| it.concat()),
            1 => "[ -~]{0,12}",
            1 => "[a-z0-9あ漢ー😀]{0,8}",
        ]
    }

    fn digits(text: &str) -> String {
        text.chars().filter(char::is_ascii_digit).collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

        /// 打った数字は、増えも減りもせず、順番も変わらない
        #[test]
        fn random_input_keeps_digits((name, romkan) in romaji_table(), src in typed()) {
            prop_assert_eq!(digits(&romkan.to_hiragana(&src)), digits(&src), "{} {}", name, src);
        }

        /// 語にはさまれた数は、桁区切りや小数点も含めて、打ったとおりに残る
        #[test]
        fn random_number_is_kept_as_typed(
            (name, romkan) in romaji_table(),
            before in "|(ka|no|shi|sann|tte){1,3}",
            number in "[1-9][0-9]{0,2}(,[0-9]{3}){0,2}(\\.[0-9]{1,3})?|[0-9]{1,2}[:/-][0-9]{1,2}",
            after in "|(no|wo|kara|tte|ko|nn){1,2}",
        ) {
            let src = format!("{before}{number}{after}");
            let hiragana = romkan.to_hiragana(&src);
            prop_assert!(hiragana.contains(&number), "{} {} {}", name, src, hiragana);
        }

        /// かなになるローマ字をつなげると、それぞれのかなをつなげたものになる
        #[test]
        fn random_syllables_are_converted_one_by_one(
            (name, romkan) in romaji_table(),
            indexes in prop::collection::vec(any::<prop::sample::Index>(), 0..8),
        ) {
            let mut syllables: Vec<_> = (romkan.romkan_map.iter())
                .filter(|(romaji, _)| romaji.bytes().all(|c| c.is_ascii_lowercase()))
                // 「nn」や「nyo」のように、つなげると別の読み方になるものを除く
                .filter(|(romaji, _)| romaji.ends_with(is_vowel) && *romaji != "n")
                .collect();
            syllables.sort();
            let chosen: Vec<_> = indexes.iter().map(|it| *it.get(&syllables)).collect();
            let romaji: String = chosen.iter().map(|it| it.0.as_str()).collect();
            let kana: String = chosen.iter().map(|it| it.1.as_str()).collect();
            prop_assert_eq!(romkan.to_hiragana(&romaji), kana, "{} {}", name, romaji);
        }

        /// BackSpace は末尾だけを消し、続ければ必ず空になる
        #[test]
        fn random_backspace_removes_only_the_end((name, romkan) in table(), src in typed()) {
            let mut rest = src.clone();
            while !rest.is_empty() {
                let next = romkan.remove_last_char(&rest);
                prop_assert!(next.len() < rest.len() && rest.starts_with(&next),
                    "{} {} {} {}", name, src, rest, next);
                rest = next;
            }
        }

        /// BackSpace で消えるのは、表示しているかなの末尾だけで、残りのかなは変わらない
        #[test]
        fn random_backspace_keeps_the_rest(
            (name, romkan) in romaji_table(),
            src in "([a-z]{1,2}|ka|kya|sha|nn|tsu|tta|-){1,6}",
        ) {
            let shown = romkan.to_hiragana(&src);
            let rest = romkan.to_hiragana(&romkan.remove_last_char(&src));
            prop_assert!(shown.starts_with(&rest) && shown != rest, "{} {} {} {}", name, src, shown, rest);
        }

        /// 英字のまま表示しているときの BackSpace は、かなになる並びでも 1 文字だけ消す
        #[test]
        fn random_backspace_in_latin_input(
            (name, romkan) in romaji_table(),
            src in "[A-Z]([a-z]{0,4}|[ksthmgrn][aiueo]|[A-Z0-9]){1,3}|(i|e)[BCDFGKPT][a-z]{1,5}",
        ) {
            // 「Aka」のように、2 文字目からがかなになるものを除く
            if romkan.is_latin_input(&src) {
                prop_assert_eq!(romkan.remove_last_char(&src), &src[..src.len() - 1], "{} {}", name, src);
            }
        }

        /// ほかの関数も、どんな入力でも落ちず、結果が入力と食い違わない
        #[test]
        fn random_input_is_split_consistently((name, romkan) in table(), src in typed()) {
            let (fixed, pending) = romkan.split_pending_n(&src);
            prop_assert_eq!(format!("{fixed}{pending}"), src.clone());
            romkan.is_latin_input(&src);
            romkan.possible_prefixes(&src);
            if let Some(position) = romkan.find_unconverted(&src) {
                prop_assert!(src.get(position..).is_some_and(|it| !it.is_empty()),
                    "{} {} {}", name, src, position);
            }
        }
    }
}
