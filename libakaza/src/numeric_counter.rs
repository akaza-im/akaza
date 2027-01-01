#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumericPrefix {
    pub value: i64,
    pub ascii_digits: String,
    pub consumed_len: usize,
}

struct CounterDef {
    canonical: &'static str,
    aliases: &'static [&'static str],
    surfaces: &'static [&'static str],
}

const COUNTER_DEFS: &[CounterDef] = &[
    // 「3分の1」のような分数。「分」だけでは「3文」に負けるので、「の」まで含める
    CounterDef {
        canonical: "ぶんの",
        aliases: &["ぶんの"],
        surfaces: &["分の"],
    },
    CounterDef {
        canonical: "ひき",
        aliases: &["ひき", "びき", "ぴき"],
        surfaces: &["匹"],
    },
    CounterDef {
        canonical: "にん",
        aliases: &["にん"],
        surfaces: &["人"],
    },
    CounterDef {
        canonical: "ほん",
        aliases: &["ほん", "ぼん", "ぽん"],
        surfaces: &["本"],
    },
    CounterDef {
        canonical: "まい",
        aliases: &["まい"],
        surfaces: &["枚"],
    },
    CounterDef {
        canonical: "だい",
        aliases: &["だい"],
        surfaces: &["台"],
    },
    CounterDef {
        canonical: "かい",
        aliases: &["かい"],
        surfaces: &["回", "階"],
    },
    CounterDef {
        canonical: "かいめ",
        aliases: &["かいめ"],
        surfaces: &["回目"],
    },
    CounterDef {
        canonical: "こ",
        aliases: &["こ"],
        surfaces: &["個"],
    },
    CounterDef {
        canonical: "さつ",
        aliases: &["さつ"],
        surfaces: &["冊"],
    },
    CounterDef {
        canonical: "とう",
        aliases: &["とう"],
        surfaces: &["頭", "棟"],
    },
    CounterDef {
        canonical: "わ",
        aliases: &["わ"],
        surfaces: &["羽"],
    },
    CounterDef {
        canonical: "ちゃく",
        aliases: &["ちゃく"],
        surfaces: &["着"],
    },
    CounterDef {
        canonical: "けん",
        aliases: &["けん", "げん"],
        surfaces: &["件", "軒"],
    },
    CounterDef {
        canonical: "しゅう",
        aliases: &["しゅう"],
        surfaces: &["週"],
    },
    CounterDef {
        canonical: "しゅうかん",
        aliases: &["しゅうかん"],
        surfaces: &["週間"],
    },
    CounterDef {
        canonical: "ねん",
        aliases: &["ねん"],
        surfaces: &["年"],
    },
    CounterDef {
        canonical: "かげつ",
        aliases: &["かげつ"],
        surfaces: &["か月", "ヶ月", "箇月"],
    },
    CounterDef {
        canonical: "かげつかん",
        aliases: &["かげつかん"],
        surfaces: &["ヶ月間", "か月間"],
    },
    CounterDef {
        canonical: "かげつご",
        aliases: &["かげつご"],
        surfaces: &["ヶ月後", "か月後"],
    },
    CounterDef {
        canonical: "にち",
        aliases: &["にち"],
        surfaces: &["日"],
    },
    CounterDef {
        canonical: "じ",
        aliases: &["じ"],
        surfaces: &["時"],
    },
    CounterDef {
        canonical: "ふん",
        aliases: &["ふん", "ぷん"],
        surfaces: &["分"],
    },
    CounterDef {
        canonical: "びょう",
        aliases: &["びょう"],
        surfaces: &["秒"],
    },
    CounterDef {
        canonical: "さい",
        aliases: &["さい"],
        surfaces: &["歳", "才"],
    },
    CounterDef {
        canonical: "ど",
        aliases: &["ど"],
        surfaces: &["度"],
    },
    CounterDef {
        canonical: "ばん",
        aliases: &["ばん"],
        surfaces: &["番"],
    },
    CounterDef {
        canonical: "えん",
        aliases: &["えん"],
        surfaces: &["円"],
    },
    CounterDef {
        canonical: "じかん",
        aliases: &["じかん"],
        surfaces: &["時間"],
    },
    CounterDef {
        canonical: "にちかん",
        aliases: &["にちかん"],
        surfaces: &["日間"],
    },
    CounterDef {
        canonical: "はい",
        aliases: &["はい", "ぱい"],
        surfaces: &["杯", "敗"],
    },
    CounterDef {
        canonical: "ばい",
        aliases: &["ばい"],
        surfaces: &["倍", "杯"],
    },
    CounterDef {
        canonical: "きょく",
        aliases: &["きょく"],
        surfaces: &["曲", "局"],
    },
    CounterDef {
        canonical: "もん",
        aliases: &["もん"],
        surfaces: &["問"],
    },
    CounterDef {
        canonical: "めい",
        aliases: &["めい"],
        surfaces: &["名"],
    },
    CounterDef {
        canonical: "てん",
        aliases: &["てん"],
        surfaces: &["点"],
    },
    CounterDef {
        canonical: "ひょう",
        aliases: &["ひょう"],
        surfaces: &["票"],
    },
    CounterDef {
        canonical: "つう",
        aliases: &["つう"],
        surfaces: &["通"],
    },
    CounterDef {
        canonical: "しょく",
        aliases: &["しょく"],
        surfaces: &["食"],
    },
    CounterDef {
        canonical: "わり",
        aliases: &["わり"],
        surfaces: &["割"],
    },
    CounterDef {
        canonical: "はく",
        aliases: &["はく", "ぱく"],
        surfaces: &["泊"],
    },
    CounterDef {
        canonical: "はつ",
        aliases: &["はつ", "ぱつ"],
        surfaces: &["発"],
    },
    CounterDef {
        canonical: "りょう",
        aliases: &["りょう"],
        surfaces: &["両"],
    },
    CounterDef {
        canonical: "くみ",
        aliases: &["くみ"],
        surfaces: &["組"],
    },
    CounterDef {
        canonical: "つぶ",
        aliases: &["つぶ"],
        surfaces: &["粒"],
    },
    CounterDef {
        canonical: "きろ",
        aliases: &["きろ"],
        surfaces: &["キロ"],
    },
    CounterDef {
        canonical: "ぎょう",
        aliases: &["ぎょう"],
        surfaces: &["行"],
    },
    CounterDef {
        canonical: "ぎょうめ",
        aliases: &["ぎょうめ"],
        surfaces: &["行目"],
    },
    CounterDef {
        canonical: "ぶんめ",
        aliases: &["ぶんめ"],
        surfaces: &["分目"],
    },
    CounterDef {
        canonical: "ぱーせんと",
        aliases: &["ぱーせんと"],
        surfaces: &["%"],
    },
    CounterDef {
        canonical: "かぶ",
        aliases: &["かぶ"],
        surfaces: &["株"],
    },
    CounterDef {
        canonical: "せき",
        aliases: &["せき"],
        surfaces: &["隻"],
    },
];

/// 読みが決まった数にだけ続く語や、言語モデルに別の読みで入っている語。
pub struct NumberWord {
    pub yomi: &'static str,
    pub surface: &'static str,
    /// 言語モデルのコストを借りる語
    pub lm_key: &'static str,
    /// 「3か」(みっか) のように、日を「か」と読む数のときだけ使う
    is_day: bool,
}

const fn day(yomi: &'static str, surface: &'static str, lm_key: &'static str) -> NumberWord {
    NumberWord {
        yomi,
        surface,
        lm_key,
        is_day: true,
    }
}

const NUMBER_WORDS: &[NumberWord] = &[
    day("か", "日", "<NUM>日/<NUM>にち"),
    day("かかん", "日間", "<NUM>日間/<NUM>にちかん"),
    day("かめ", "日目", "<NUM>日目/<NUM>にちめ"),
    day("かご", "日後", "<NUM>日後/<NUM>にちご"),
    // 「日前」は 1 語では入っていないので、「日後」と同じとみなす
    day("かまえ", "日前", "<NUM>日後/<NUM>にちご"),
    // 「ひとつ目」は入っているが、「1つ目」は入っていない。意味の近い「番目」と同じとみなす
    NumberWord {
        yomi: "つめ",
        surface: "つ目",
        lm_key: "<NUM>番目/<NUM>ばんめ",
        is_day: false,
    },
    // 言語モデルでは「せき」と読んでいる
    NumberWord {
        yomi: "ごく",
        surface: "石",
        lm_key: "<NUM>石/<NUM>せき",
        is_day: false,
    },
    NumberWord {
        yomi: "しな",
        surface: "品",
        lm_key: "<NUM>品/<NUM>ひん",
        is_day: false,
    },
    NumberWord {
        yomi: "とうしょう",
        surface: "等賞",
        lm_key: "<NUM>等賞/<NUM>とうしょう",
        is_day: false,
    },
    // 「百均」は言語モデルにないので、上の「等賞」と同じくらい珍しいとみなす
    NumberWord {
        yomi: "きん",
        surface: "均",
        lm_key: "<NUM>等賞/<NUM>とうしょう",
        is_day: false,
    },
    // 「3階」は「さんがい」と読む
    NumberWord {
        yomi: "がい",
        surface: "階",
        lm_key: "<NUM>階/<NUM>かい",
        is_day: false,
    },
    NumberWord {
        yomi: "かこくご",
        surface: "カ国語",
        lm_key: "<NUM>カ国/<NUM>かこく",
        is_day: false,
    },
    // 「1万」に続く「ぽ」だけでは「歩」にならない
    NumberWord {
        yomi: "まんぽ",
        surface: "万歩",
        lm_key: "<NUM>歩/<NUM>ほ",
        is_day: false,
    },
];

/// 「二、三日」のような、隣り合う 2 つの数の読み
const NEIGHBOR_NUMBERS: [(&str, &str, &str); 11] = [
    ("にさん", "二、三", "2、3"),
    ("さんよん", "三、四", "3、4"),
    ("さんよ", "三、四", "3、4"),
    ("さんし", "三、四", "3、4"),
    ("しご", "四、五", "4、5"),
    ("ごろく", "五、六", "5、6"),
    ("ろくしち", "六、七", "6、7"),
    ("ろくなな", "六、七", "6、7"),
    ("しちはち", "七、八", "7、8"),
    ("ななはち", "七、八", "7、8"),
    ("はっく", "八、九", "8、9"),
];

/// おおよその数を表す語。「二、三日」「五、六十人」
pub struct ApproximateNumber {
    /// 読みの長さ
    pub len: usize,
    pub surfaces: Vec<String>,
    /// 言語モデルのコストを借りる語
    pub lm_keys: Vec<String>,
}

/// `yomi` の先頭から、「にさんにち」(二、三日) のような、おおよその数を表す語を探す。
///
/// 「23日」は「にじゅうさんにち」と読むので、かなで打った「にさんにち」は「23日」にしない。
/// `head` は `yomi` の前の読み。「週に3回」「これまでに3回」の「に」のような、助詞かもしれない
/// 場所では探さない。
pub fn parse_approximate_numbers(head: &str, yomi: &str) -> Vec<ApproximateNumber> {
    let is_start = head.is_empty()
        || head.ends_with(['は', 'を', 'が', 'も', 'の', 'で', '、', '。'])
        || ["あと", "やく", "ここ", "まだ", "もう"]
            .iter()
            .any(|it| head.ends_with(it));
    if !is_start || head.ends_with("まで") {
        return vec![];
    }
    let mut result = vec![];
    for (number, kanji, digits) in &NEIGHBOR_NUMBERS {
        let Some(rest) = yomi.strip_prefix(number) else {
            continue;
        };
        for (scale, scale_kanji) in [
            ("", ""),
            ("じゅう", "十"),
            ("じゅっ", "十"),
            ("ひゃく", "百"),
            ("びゃく", "百"),
            ("せん", "千"),
            ("ぜん", "千"),
            ("まん", "万"),
        ] {
            let Some(rest) = rest.strip_prefix(scale) else {
                continue;
            };
            // 「二、三年生」は「二、三年」+「せい」より長いので、別に作る
            if rest.starts_with("ねんせい") {
                let digits = scale.is_empty().then(|| format!("{digits}年生"));
                result.push(ApproximateNumber {
                    len: yomi.len() - rest.len() + "ねんせい".len(),
                    surfaces: std::iter::once(format!("{kanji}{scale_kanji}年生"))
                        .chain(digits)
                        .collect(),
                    lm_keys: vec!["<NUM>年生/<NUM>ねんせい".to_string()],
                });
                continue;
            }
            for alias in counter_yomi_aliases() {
                let Some(next) = rest.strip_prefix(alias) else {
                    continue;
                };
                let is_word = match *alias {
                    // 「2、3個」「2、3度」。「のに賛同」「誤動作」などと区別する
                    "こ" | "ど" => {
                        next.is_empty()
                            || next.starts_with(['の', 'を', 'は', 'も', 'し', 'か'])
                            || ["あり", "くだ"].iter().any(|it| next.starts_with(it))
                    }
                    // 「会議」「会社」「会場」
                    "かい"
                        if ["ぎ", "しゃ", "じょう"]
                            .iter()
                            .any(|it| next.starts_with(it)) =>
                    {
                        false
                    }
                    // 「三姉妹」「サンシモン」「語録集」
                    "まい" | "もん" if *number == "さんし" && scale.is_empty() => false,
                    "しゅう" if *number == "ごろく" && scale.is_empty() => false,
                    _ => alias.chars().count() >= MIN_COUNTER_LEN_FOR_KANA_NUMERIC,
                };
                let Some(canonical) = normalize_counter_yomi(alias).filter(|_| is_word) else {
                    continue;
                };
                let counters = counter_surfaces_for(canonical).unwrap_or_default();
                result.push(ApproximateNumber {
                    len: yomi.len() - next.len(),
                    surfaces: (counters.iter())
                        .flat_map(|it| {
                            let digits = scale.is_empty().then(|| format!("{digits}{it}"));
                            std::iter::once(format!("{kanji}{scale_kanji}{it}")).chain(digits)
                        })
                        .collect(),
                    lm_keys: (counters.iter())
                        .map(|it| format!("<NUM>{it}/<NUM>{canonical}"))
                        .collect(),
                });
            }
        }
    }
    result
}

/// 算用数字の `value` に続けられる語
pub fn number_words(value: i64) -> impl Iterator<Item = &'static NumberWord> {
    let has_day_reading = matches!(value, 2..=10 | 20) || value % 10 == 4;
    // 「444家族」のような大きな数で、日付にならない「444日」を出さない
    (NUMBER_WORDS.iter())
        .filter(move |it| match it.yomi {
            "きん" => value == 100,
            "がい" => value % 10 == 3,
            _ => true,
        })
        .filter(move |it| !it.is_day || (has_day_reading && (it.yomi != "か" || value <= 31)))
}

/// COUNTER_DEFS から全エイリアスを集約した配列を返す。
/// 手動同期の不整合を防ぐため、COUNTER_DEFS を唯一の情報源とする。
fn collect_counter_yomi_aliases() -> Vec<&'static str> {
    let mut aliases = Vec::new();
    for def in COUNTER_DEFS {
        for alias in def.aliases {
            if !aliases.contains(alias) {
                aliases.push(alias);
            }
        }
    }
    aliases
}

const KANA_THOUSANDS: [(&str, i64); 10] = [
    ("きゅうせん", 9000),
    ("はっせん", 8000),
    ("ななせん", 7000),
    ("ろくせん", 6000),
    ("ごせん", 5000),
    ("よんせん", 4000),
    ("さんぜん", 3000),
    ("にせん", 2000),
    ("いっせん", 1000),
    ("せん", 1000),
];

const KANA_HUNDREDS: [(&str, i64); 19] = [
    ("きゅうひゃく", 900),
    ("きゅうひゃっ", 900),
    ("はっぴゃく", 800),
    ("はっぴゃっ", 800),
    ("ななひゃく", 700),
    ("ななひゃっ", 700),
    ("ろっぴゃく", 600),
    ("ろっぴゃっ", 600),
    ("ごひゃく", 500),
    ("ごひゃっ", 500),
    ("よんひゃく", 400),
    ("よんひゃっ", 400),
    ("さんびゃく", 300),
    ("さんびゃっ", 300),
    ("にひゃく", 200),
    ("にひゃっ", 200),
    ("いっぴゃく", 100),
    ("ひゃく", 100),
    ("ひゃっ", 100),
];

const KANA_TENS: [(&str, i64); 27] = [
    ("きゅうじゅっ", 90),
    ("はちじゅっ", 80),
    ("ななじゅっ", 70),
    ("ろくじゅっ", 60),
    ("ごじゅっ", 50),
    ("よんじゅっ", 40),
    ("さんじゅっ", 30),
    ("にじゅっ", 20),
    ("きゅうじっ", 90),
    ("はちじっ", 80),
    ("ななじっ", 70),
    ("ろくじっ", 60),
    ("ごじっ", 50),
    ("よんじっ", 40),
    ("さんじっ", 30),
    ("にじっ", 20),
    ("きゅうじゅう", 90),
    ("はちじゅう", 80),
    ("ななじゅう", 70),
    ("ろくじゅう", 60),
    ("ごじゅう", 50),
    ("よんじゅう", 40),
    ("さんじゅう", 30),
    ("にじゅう", 20),
    ("いちじゅう", 10),
    ("じゅう", 10),
    ("じゅっ", 10),
];

const KANA_ONES: [(&str, i64); 13] = [
    ("ぜろ", 0),
    ("れい", 0),
    ("きゅう", 9),
    ("はち", 8),
    ("なな", 7),
    ("しち", 7),
    ("ろく", 6),
    ("ご", 5),
    ("よん", 4),
    ("さん", 3),
    ("に", 2),
    ("いち", 1),
    ("いっ", 1),
];

fn fullwidth_to_ascii(ch: char) -> Option<char> {
    if ('０'..='９').contains(&ch) {
        Some(char::from_u32((ch as u32) - ('０' as u32) + ('0' as u32)).unwrap())
    } else {
        None
    }
}

pub fn to_fullwidth_digits(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_digit() {
                char::from_u32((c as u32) - ('0' as u32) + ('０' as u32)).unwrap()
            } else {
                c
            }
        })
        .collect()
}

pub fn to_halfwidth_digits(s: &str) -> String {
    s.chars()
        .map(|c| fullwidth_to_ascii(c).unwrap_or(c))
        .collect()
}

fn kanji_digit_value(ch: char) -> Option<i64> {
    match ch {
        '零' | '〇' => Some(0),
        '一' => Some(1),
        '二' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        _ => None,
    }
}

fn kanji_small_unit_value(ch: char) -> Option<i64> {
    match ch {
        '十' => Some(10),
        '百' => Some(100),
        '千' => Some(1000),
        _ => None,
    }
}

fn kanji_large_unit_value(ch: char) -> Option<i64> {
    match ch {
        '万' => Some(10_i64.pow(4)),
        '億' => Some(10_i64.pow(8)),
        '兆' => Some(10_i64.pow(12)),
        '京' => Some(10_i64.pow(16)),
        _ => None,
    }
}

fn is_kanji_numeral_char(ch: char) -> bool {
    kanji_digit_value(ch).is_some()
        || kanji_small_unit_value(ch).is_some()
        || kanji_large_unit_value(ch).is_some()
}

fn parse_ascii_or_fullwidth_digits_prefix(s: &str) -> Option<NumericPrefix> {
    let mut ascii = String::new();
    let mut end = 0;
    for (idx, ch) in s.char_indices() {
        if ch.is_ascii_digit() {
            ascii.push(ch);
            end = idx + ch.len_utf8();
        } else if let Some(a) = fullwidth_to_ascii(ch) {
            ascii.push(a);
            end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if ascii.is_empty() {
        return None;
    }
    let value = ascii.parse::<i64>().ok()?;
    Some(NumericPrefix {
        value,
        ascii_digits: ascii,
        consumed_len: end,
    })
}

fn parse_kanji_number_exact(s: &str) -> Option<i64> {
    if s.is_empty() {
        return None;
    }
    let chars: Vec<char> = s.chars().collect();
    if chars.iter().any(|ch| !is_kanji_numeral_char(*ch)) {
        return None;
    }

    let has_unit = chars
        .iter()
        .any(|ch| kanji_small_unit_value(*ch).is_some() || kanji_large_unit_value(*ch).is_some());
    if !has_unit {
        let mut value: i64 = 0;
        for ch in chars {
            let d = kanji_digit_value(ch)?;
            value = value.checked_mul(10)?.checked_add(d)?;
        }
        return Some(value);
    }

    let mut total: i128 = 0;
    let mut section: i128 = 0;
    let mut digit: i128 = 0;
    for ch in chars {
        if let Some(d) = kanji_digit_value(ch) {
            digit = i128::from(d);
            continue;
        }
        if let Some(u) = kanji_small_unit_value(ch) {
            let base = if digit == 0 { 1 } else { digit };
            section += base * i128::from(u);
            digit = 0;
            continue;
        }
        if let Some(u) = kanji_large_unit_value(ch) {
            let base = section + digit;
            let block = if base == 0 { 1 } else { base };
            total += block * i128::from(u);
            section = 0;
            digit = 0;
            continue;
        }
        return None;
    }
    total += section + digit;
    i64::try_from(total).ok()
}

fn parse_kanji_number_prefix(s: &str) -> Option<NumericPrefix> {
    let mut end = 0;
    for (idx, ch) in s.char_indices() {
        if is_kanji_numeral_char(ch) {
            end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        return None;
    }

    let mut consumed = end;
    while consumed > 0 {
        let prefix = &s[..consumed];
        if let Some(value) = parse_kanji_number_exact(prefix) {
            return Some(NumericPrefix {
                value,
                ascii_digits: value.to_string(),
                consumed_len: consumed,
            });
        }
        let mut prev = 0;
        for (idx, _) in prefix.char_indices() {
            prev = idx;
        }
        consumed = prev;
    }
    None
}

fn longest_match<'a>(s: &'a str, table: &[(&'a str, i64)]) -> Option<(usize, i64)> {
    let mut best: Option<(usize, i64)> = None;
    for (tok, value) in table {
        if s.starts_with(tok) {
            let len = tok.len();
            if best.map(|(l, _)| len > l).unwrap_or(true) {
                best = Some((len, *value));
            }
        }
    }
    best
}

fn parse_kana_under_10000_exact(s: &str) -> Option<i64> {
    if s.is_empty() {
        return None;
    }
    let mut rest = s;
    let mut value: i64 = 0;
    let mut consumed_any = false;

    for table in [&KANA_THOUSANDS[..], &KANA_HUNDREDS[..], &KANA_TENS[..]] {
        if let Some((len, v)) = longest_match(rest, table) {
            value += v;
            rest = &rest[len..];
            consumed_any = true;
        }
    }
    if let Some((len, v)) = longest_match(rest, &KANA_ONES) {
        value += v;
        rest = &rest[len..];
        consumed_any = true;
    }
    if !rest.is_empty() || !consumed_any {
        return None;
    }
    Some(value)
}

fn parse_kana_number_exact(s: &str) -> Option<i64> {
    if s.is_empty() {
        return None;
    }
    let mut rest = s;
    let mut total: i128 = 0;
    let mut consumed_large = false;
    for (unit_word, unit_value) in [
        ("ちょう", 10_i64.pow(12)),
        ("おく", 10_i64.pow(8)),
        ("まん", 10_i64.pow(4)),
    ] {
        if let Some(pos) = rest.find(unit_word) {
            let block = &rest[..pos];
            let block_value = if block.is_empty() {
                1
            } else {
                parse_kana_under_10000_exact(block)?
            };
            total += i128::from(block_value) * i128::from(unit_value);
            rest = &rest[pos + unit_word.len()..];
            consumed_large = true;
        }
    }

    if !rest.is_empty() {
        total += i128::from(parse_kana_under_10000_exact(rest)?);
    } else if !consumed_large {
        return None;
    }

    i64::try_from(total).ok()
}

/// 小数点のあとの 1 桁ずつの読み。「れい」と「ろく」のように、先に一致したものを使う
const KANA_DIGITS: [(&str, char); 15] = [
    ("きゅう", '9'),
    ("れい", '0'),
    ("ぜろ", '0'),
    ("いち", '1'),
    ("さん", '3'),
    ("よん", '4'),
    ("ろく", '6'),
    ("なな", '7'),
    ("しち", '7'),
    ("はち", '8'),
    ("まる", '0'),
    ("に", '2'),
    ("し", '4'),
    ("ご", '5'),
    ("く", '9'),
];
/// 小数に続く語。「れいてんごう」のような、数ではない読みを小数にしないために確かめる
const WORDS_AFTER_DECIMAL: [&str; 28] = [
    "の",
    "を",
    "は",
    "が",
    "に",
    "で",
    "と",
    "も",
    "や",
    "から",
    "まで",
    "より",
    "くらい",
    "ぐらい",
    "ぱーせんと",
    "びょう",
    "じかん",
    "めーとる",
    "せんち",
    "みり",
    "きろ",
    "ぐらむ",
    "りっとる",
    "ど",
    "ばい",
    "かける",
    "たす",
    "です",
];

/// かなで打った小数
pub struct KanaDecimal {
    /// 読みの長さ
    pub len: usize,
    /// 算用数字の表記
    pub surface: String,
    /// 最後の桁が「に」「し」「く」で、助詞かもしれないかどうか。「れいてんごに」の「0.52」
    pub may_end_with_particle: bool,
}

/// 「れいてんご」(0.5) や「さんてんいちよん」(3.14) のような、かなで打った小数を `yomi` の先頭から探す。
///
/// `head` は `yomi` の前の読み。「3点になった」の「さんてんに」のように、助詞と区別できないものは
/// 小数にしない。「れいてんごに」は、「0.5」と「0.52」の両方を返す。
pub fn parse_kana_decimals(head: &str, yomi: &str) -> Vec<KanaDecimal> {
    let Some((value, digits)) = find_kana_decimal(head, yomi) else {
        return vec![];
    };
    let to_decimal = |digits: &[(&str, char)]| {
        let kana_len: usize = digits.iter().map(|(kana, _)| kana.len()).sum();
        let digits: String = digits.iter().map(|(_, digit)| digit).collect();
        KanaDecimal {
            len: yomi.find("てん").unwrap_or(0) + "てん".len() + kana_len,
            surface: format!("{value}.{digits}"),
            may_end_with_particle: false,
        }
    };
    let is_end =
        |rest: &str| rest.is_empty() || WORDS_AFTER_DECIMAL.iter().any(|it| rest.starts_with(it));
    let mut whole = to_decimal(&digits);
    let is_whole = is_end(&yomi[whole.len..]);
    let mut result = vec![];
    if let [shorter @ .., ("に" | "し" | "く", _)] = digits.as_slice()
        && !shorter.is_empty()
    {
        whole.may_end_with_particle = true;
        let shorter = to_decimal(shorter);
        // 「1.5になる」「1.5くらい」
        if is_whole || is_end(&yomi[shorter.len..]) {
            result.push(shorter);
        }
    }
    if is_whole {
        result.push(whole);
    } else {
        // 「1.5にして」の「ごにし」は 3 桁に読めるが、後ろが「て」なので数にならない。
        // 後ろの語が助詞で始まる桁の境界で、数を終わらせる
        for count in 1..digits.len().saturating_sub(1) {
            let shorter = to_decimal(&digits[..count]);
            if is_end(&yomi[shorter.len..]) {
                result.push(shorter);
            }
        }
    }
    result
}

/// 小数の整数部と、小数部の桁
fn find_kana_decimal(head: &str, yomi: &str) -> Option<(i64, Vec<(&'static str, char)>)> {
    let is_start = head.is_empty()
        || head.ends_with([
            'は', 'が', 'を', 'の', 'に', 'で', 'と', 'や', 'も', '、', '。', '(',
        ])
        || head.ends_with("やく");
    if !is_start {
        return None;
    }
    let (integer, tail) = yomi.split_once("てん")?;
    let value = match integer {
        "れい" | "ぜろ" => 0,
        // 「視点後」「句点後」「発展後」「満点後」「千点後」
        "し" | "く" | "はっ" | "せん" | "まん" | "おく" | "ちょう" => return None,
        "いっ" => 1,
        _ => parse_kana_number_exact(integer)?,
    };

    let mut digits = vec![];
    let mut rest = tail;
    while let Some(&(kana, digit)) = KANA_DIGITS.iter().find(|(kana, _)| rest.starts_with(kana)) {
        digits.push((kana, digit));
        rest = &rest[kana.len()..];
    }
    let is_word = match digits.as_slice() {
        [] => true,
        [("に" | "し" | "く", _)] => value != 0,
        // 「10点ごと」
        [.., ("ご", _)] => rest.starts_with('と'),
        _ => false,
    };
    (!is_word).then_some((value, digits))
}

pub fn parse_numeric_prefix_surface(s: &str) -> Option<NumericPrefix> {
    parse_ascii_or_fullwidth_digits_prefix(s).or_else(|| parse_kanji_number_prefix(s))
}

pub fn parse_numeric_exact_reading(s: &str) -> Option<i64> {
    if let Some(p) = parse_ascii_or_fullwidth_digits_prefix(s)
        && p.consumed_len == s.len()
    {
        return Some(p.value);
    }
    if let Some(p) = parse_kanji_number_prefix(s)
        && p.consumed_len == s.len()
    {
        return Some(p.value);
    }
    parse_kana_number_exact(s)
}

/// 1文字かな数詞（に, し, ご, く）は助詞や一般語と衝突するため除外対象とする。
/// 例: 「にほん」→「2+本」と誤解析するのを防ぐ。
const AMBIGUOUS_SINGLE_CHAR_NUMERALS: &[&str] = &["に", "ご"];

/// 「ご実験」「ご実際」「ご実習」を「50件」「50歳」「50終」にしないため、数として扱わない組み合わせ。
const AMBIGUOUS_NUMERAL_COUNTERS: &[(&str, &str)] =
    &[("ごじっ", "けん"), ("ごじっ", "さい"), ("ごじっ", "しゅう")];

/// かな数詞パスでの助数詞マッチに使う最小文字数。
/// 1文字助数詞（じ=時, ど=度, こ=個, わ=羽）は曖昧性が高すぎるため、
/// かな数詞との組み合わせでは除外する。ASCII/全角数字との組み合わせでは有効。
const MIN_COUNTER_LEN_FOR_KANA_NUMERIC: usize = 2;

/// かなの数 `number` のあとの `rest` が、続きの語があっても助数詞 `counter` で始まると言い切れるか。
///
/// 「ごじゅっ」「ひゃっ」のように詰まる読みは、あとに助数詞が来る。「パーセント」はほかの語にならない。
pub fn is_certain_kana_counter(number: &str, rest: &str, counter: &str) -> bool {
    rest.starts_with(counter)
        && (counter == "ぱーせんと"
            || ["じゅっ", "ひゃっ", "びゃっ", "ぴゃっ"]
                .iter()
                .any(|it| number.ends_with(it)))
}

pub fn parse_kana_numeric_prefix_before_counter(s: &str) -> Option<NumericPrefix> {
    let mut best: Option<NumericPrefix> = None;
    for (split, _) in s.char_indices().skip(1) {
        let prefix = &s[..split];
        let suffix = &s[split..];
        // 助数詞が suffix に完全一致するケースのみマッチする。
        // starts_with だと「じょう」が「じ」(時) にマッチするような誤爆が起きる。
        let matched_counter = counter_yomi_aliases().iter().any(|a| {
            (suffix == *a || is_certain_kana_counter(prefix, suffix, a))
                && a.chars().count() >= MIN_COUNTER_LEN_FOR_KANA_NUMERIC
        });
        if !matched_counter {
            continue;
        }
        // 1文字かな数詞のみの場合は誤爆リスクが高いため除外
        if AMBIGUOUS_SINGLE_CHAR_NUMERALS.contains(&prefix)
            || AMBIGUOUS_NUMERAL_COUNTERS.contains(&(prefix, suffix))
        {
            continue;
        }
        if let Some(value) = parse_kana_number_exact(prefix) {
            best = Some(NumericPrefix {
                value,
                ascii_digits: value.to_string(),
                consumed_len: split,
            });
        }
    }
    best
}

pub fn counter_yomi_aliases() -> &'static [&'static str] {
    use std::sync::OnceLock;
    static ALIASES: OnceLock<Vec<&'static str>> = OnceLock::new();
    ALIASES.get_or_init(collect_counter_yomi_aliases)
}

pub fn normalize_counter_yomi(yomi: &str) -> Option<&'static str> {
    for def in COUNTER_DEFS {
        if def.aliases.contains(&yomi) {
            return Some(def.canonical);
        }
    }
    None
}

pub fn counter_surfaces_for(canonical_yomi: &str) -> Option<&'static [&'static str]> {
    for def in COUNTER_DEFS {
        if def.canonical == canonical_yomi {
            return Some(def.surfaces);
        }
    }
    None
}

/// 助数詞の user 学習を数字に依存しない形で集約するためのキー正規化。
pub fn normalize_counter_key_for_lm(key: &str) -> Option<String> {
    let slash_pos = key.find('/')?;
    let surface = &key[..slash_pos];
    let reading = &key[slash_pos + 1..];

    let surface_prefix = parse_numeric_prefix_surface(surface)?;
    if surface_prefix.consumed_len >= surface.len() {
        return None;
    }
    let surface_suffix = &surface[surface_prefix.consumed_len..];

    let mut canonical_yomi: Option<&'static str> = None;
    for alias in counter_yomi_aliases() {
        if let Some(num_reading) = reading.strip_suffix(alias) {
            if num_reading.is_empty() {
                continue;
            }
            if parse_numeric_exact_reading(num_reading).is_some() {
                canonical_yomi = normalize_counter_yomi(alias);
                if canonical_yomi.is_some() {
                    break;
                }
            }
        }
    }
    let canonical_yomi = canonical_yomi?;

    let allowed_surfaces = counter_surfaces_for(canonical_yomi)?;
    if !allowed_surfaces.contains(&surface_suffix) {
        return None;
    }
    Some(format!("<NUM>{surface_suffix}/<NUM>{canonical_yomi}"))
}

/// ユーザー学習（unigram/bigram/skip-bigram）用の助数詞キー正規化。
///
/// 読みの数字部分が数字（半角/全角）で入力されている場合のみ `<NUM>` 正規化する。
/// 読みがかな数詞（例: "せんだい", "ごかい"）の場合は正規化せず、リテラルのキーで扱う。
///
/// ユーザー統計のコストはシステム LM のコストを上書きするうえ、ユーザーコーパスは
/// 小さいので値が非常に小さく（強く）なる。かな数詞まで `<NUM>` で汎化すると、
/// 「2台/にだい」を一度確定しただけで「せんだい→1000台」「ごかい→5回」のように、
/// 同音の一般語（仙台・誤解）を押しのけて全ての数詞候補が最上位に来てしまう。
/// 数字で入力された読みは数値表記を明示的に望んでいるので、汎化しても競合が起きない。
///
/// 数の表記 (半角、全角、漢数字) の選択も覚えるため、全角と漢数字には別のキーを使う
/// (`docs/adr/0030-learn-number-style.md`)。漢数字をほかの数にも使うのは
/// 2〜10 だけにし、「三年」を選んだあとの「2024ねん」を「二千二十四年」に、「一度」を選んだ
/// あとの「5ど」を「五度」にしない。
pub fn normalize_counter_key_for_user_stats(key: &str) -> Option<String> {
    let slash_pos = key.find('/')?;
    let reading = &key[slash_pos + 1..];
    let first = reading.chars().next()?;
    if !(first.is_ascii_digit() || ('０'..='９').contains(&first)) {
        return None;
    }
    let normalized = normalize_counter_key_for_lm(key)?;
    let style = match key.chars().next()? {
        '0'..='9' => return Some(normalized),
        '０'..='９' => FULLWIDTH_NUMBER,
        _ if (2..=10).contains(&parse_numeric_prefix_surface(&key[..slash_pos])?.value) => {
            KANJI_NUMBER
        }
        _ => return None,
    };
    Some(normalized.replacen("<NUM>", style, 1))
}

/// 学習のキーで、全角の数を表すもの。`<全角>人/<NUM>にん`
const FULLWIDTH_NUMBER: &str = "<全角>";
/// 学習のキーで、漢数字の数を表すもの
const KANJI_NUMBER: &str = "<漢数字>";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_approximate_numbers() {
        for (head, yomi, expected) in [
            ("", "にさんにち", vec!["二、三日", "2、3日"]),
            ("あと", "さんよんかい", vec!["三、四回", "3、4回"]),
            ("", "ごろくじゅうにん", vec!["五、六十人"]),
            ("", "にさんこの", vec!["二、三個", "2、3個"]),
            ("その", "にさんどう", vec![]),
            ("", "にさんねんせいの", vec!["二、三年生", "2、3年生"]),
            ("", "にさんかいの", vec!["二、三回"]),
            ("", "にさんかいじょう", vec![]),
            ("これまで", "にさんかい", vec![]),
            ("で", "にさんかい", vec!["二、三回"]),
            ("", "さんしまい", vec![]),
            ("", "さんしもん", vec![]),
            ("", "さんしにん", vec!["三、四人"]),
            ("", "ごろくしゅう", vec![]),
            ("", "ごろくしゅうかん", vec!["五、六週間"]),
            ("しゅう", "にさんかい", vec![]),
            ("", "さんにち", vec![]),
            ("", "にじゅうさんにち", vec![]),
        ] {
            let got: Vec<_> = (parse_approximate_numbers(head, yomi).into_iter())
                .flat_map(|it| it.surfaces)
                .collect();
            for surface in &expected {
                assert!(got.iter().any(|it| it == surface), "{yomi} {got:?}");
            }
            assert_eq!(got.is_empty(), expected.is_empty(), "{head} {yomi} {got:?}");
        }
    }

    #[test]
    fn test_kana_number_before_certain_counter() {
        for (yomi, expected) in [
            ("ごじゅっきろの", Some(50)),
            ("ひゃっかいめの", Some(100)),
            ("さんじゅっぱーせんとの", Some(30)),
            ("ごじゅうぱーせんとを", Some(50)),
            // ほかの語かもしれないので、続きがあるときは数にしない
            ("はっけんした", None),
            ("じゅうにんの", None),
        ] {
            let got = parse_kana_numeric_prefix_before_counter(yomi).map(|it| it.value);
            assert_eq!(got, expected, "{yomi}");
        }
    }

    #[test]
    fn test_parse_kana_decimals() {
        for (head, yomi, expected) in [
            ("", "れいてんご", Some("0.5")),
            ("", "ぜろてんれいご", Some("0.05")),
            ("", "れいてんごぜろ", Some("0.50")),
            ("", "さんてんいちよん", Some("3.14")),
            ("", "いってんごばい", Some("1.5")),
            ("", "じゅってんご", Some("10.5")),
            ("", "れいてんにの", Some("0.2")),
            ("しりょくは", "いってんにの", None),
            ("しりょくは", "いってんごです", Some("1.5")),
            ("えんしゅうりつは", "さんてんいちよん", Some("3.14")),
            ("", "さんてんに", None),
            ("", "さんてんになった", None),
            ("", "さんてんせっと", None),
            ("", "ひゃくてんまんてん", None),
            ("", "さんてんいか", None),
            ("", "れいてんごう", None),
            ("", "してんご", None),
            ("てい", "れいてんご", None),
            ("", "れいてんごに", Some("0.5")),
            ("", "さんてんいちよんに", Some("3.14")),
            ("", "いってんごになる", Some("1.5")),
            ("", "いってんごくらい", Some("1.5")),
            ("", "いってんごにして", Some("1.5")),
            ("", "いってんごにします", Some("1.5")),
            ("", "さんてんいちよんにして", Some("3.14")),
            ("", "さんてんにします", None),
            ("", "じゅってんごとの", None),
            ("", "まんてんごは", None),
            ("", "せんてんご", None),
        ] {
            let got = parse_kana_decimals(head, yomi);
            let surface = got.first().map(|it| it.surface.as_str());
            assert_eq!(surface, expected, "{head} {yomi}");
            for it in got {
                assert!(yomi.is_char_boundary(it.len), "{yomi}");
            }
        }
        let got = parse_kana_decimals("", "れいてんごに");
        assert_eq!(got[1].surface, "0.52");
        assert!(got[1].may_end_with_particle);
    }

    #[test]
    fn test_parse_numeric_prefix_surface() {
        assert_eq!(
            parse_numeric_prefix_surface("５１６週間"),
            Some(NumericPrefix {
                value: 516,
                ascii_digits: "516".to_string(),
                consumed_len: 9
            })
        );
        assert_eq!(
            parse_numeric_prefix_surface("五百十六週間"),
            Some(NumericPrefix {
                value: 516,
                ascii_digits: "516".to_string(),
                consumed_len: "五百十六".len()
            })
        );
    }

    #[test]
    fn test_normalize_counter_key_for_user_stats() {
        assert_eq!(
            normalize_counter_key_for_user_stats("3週間/3しゅうかん"),
            Some("<NUM>週間/<NUM>しゅうかん".to_string())
        );
        assert_eq!(
            normalize_counter_key_for_user_stats("３台/３だい"),
            Some("<全角>台/<NUM>だい".to_string())
        );
        assert_eq!(
            normalize_counter_key_for_user_stats("三台/3だい"),
            Some("<漢数字>台/<NUM>だい".to_string())
        );
        // 「2024年」を「二千二十四年」にしない。「一度」は数を表すとは限らない
        for key in ["二十五年/25ねん", "一度/1ど"] {
            assert_eq!(normalize_counter_key_for_user_stats(key), None);
        }
        // かな数詞の読みは正規化しない
        assert_eq!(
            normalize_counter_key_for_user_stats("1000台/せんだい"),
            None
        );
        assert_eq!(normalize_counter_key_for_user_stats("5回/ごかい"), None);
        // LM 用の正規化はかな数詞も対象のまま
        assert_eq!(
            normalize_counter_key_for_lm("1000台/せんだい"),
            Some("<NUM>台/<NUM>だい".to_string())
        );
    }

    #[test]
    fn test_parse_kana_numeric_prefix_before_counter() {
        assert_eq!(
            parse_kana_numeric_prefix_before_counter("ひゃくさんびき"),
            Some(NumericPrefix {
                value: 103,
                ascii_digits: "103".to_string(),
                consumed_len: "ひゃくさん".len()
            })
        );
        assert_eq!(
            parse_kana_numeric_prefix_before_counter("さんびき"),
            Some(NumericPrefix {
                value: 3,
                ascii_digits: "3".to_string(),
                consumed_len: "さん".len()
            })
        );
    }

    #[test]
    fn test_parse_numeric_exact_reading() {
        assert_eq!(parse_numeric_exact_reading("516"), Some(516));
        assert_eq!(parse_numeric_exact_reading("５１６"), Some(516));
        assert_eq!(parse_numeric_exact_reading("五百十六"), Some(516));
        assert_eq!(parse_numeric_exact_reading("ごひゃくじゅうろく"), Some(516));
    }

    #[test]
    fn test_normalize_counter_key_for_lm() {
        assert_eq!(
            normalize_counter_key_for_lm("3匹/3びき"),
            Some("<NUM>匹/<NUM>ひき".to_string())
        );
        assert_eq!(
            normalize_counter_key_for_lm("５１６週間/516しゅうかん"),
            Some("<NUM>週間/<NUM>しゅうかん".to_string())
        );
        assert_eq!(
            normalize_counter_key_for_lm("五百十六週間/ごひゃくじゅうろくしゅうかん"),
            Some("<NUM>週間/<NUM>しゅうかん".to_string())
        );
        assert_eq!(
            normalize_counter_key_for_lm("0匹/ぜろひき"),
            Some("<NUM>匹/<NUM>ひき".to_string())
        );
        assert_eq!(
            normalize_counter_key_for_lm("3本/3ぼん"),
            Some("<NUM>本/<NUM>ほん".to_string())
        );
        assert_eq!(
            normalize_counter_key_for_lm("１０分/じゅっぷん"),
            Some("<NUM>分/<NUM>ふん".to_string())
        );
        assert_eq!(
            normalize_counter_key_for_lm("3人/3にん"),
            Some("<NUM>人/<NUM>にん".to_string())
        );
    }

    /// #466 で追加した助数詞（安全に追加可能なものと surfaces 統合）が
    /// LM キー正規化とかな数詞パースの両方で使えることを検証する。
    #[test]
    fn test_counter_defs_added_in_466() {
        for (key, expected) in [
            ("3局/3きょく", "<NUM>局/<NUM>きょく"),
            ("2敗/2はい", "<NUM>敗/<NUM>はい"),
            ("5棟/5とう", "<NUM>棟/<NUM>とう"),
            ("10両/10りょう", "<NUM>両/<NUM>りょう"),
            ("4組/4くみ", "<NUM>組/<NUM>くみ"),
            ("100粒/100つぶ", "<NUM>粒/<NUM>つぶ"),
            ("100株/100かぶ", "<NUM>株/<NUM>かぶ"),
            ("2隻/2せき", "<NUM>隻/<NUM>せき"),
        ] {
            assert_eq!(
                normalize_counter_key_for_lm(key),
                Some(expected.to_string()),
                "key={key}"
            );
        }
        assert_eq!(
            parse_kana_numeric_prefix_before_counter("じゅうりょう"),
            Some(NumericPrefix {
                value: 10,
                ascii_digits: "10".to_string(),
                consumed_len: "じゅう".len()
            })
        );
        assert!(parse_kana_numeric_prefix_before_counter("さんくみ").is_some());
    }

    /// COUNTER_DEFS の全エイリアスが counter_yomi_aliases() に含まれていることを検証する。
    #[test]
    fn test_counter_yomi_aliases_matches_counter_defs() {
        let aliases = counter_yomi_aliases();
        for def in COUNTER_DEFS {
            for alias in def.aliases {
                assert!(
                    aliases.contains(alias),
                    "alias {:?} from COUNTER_DEFS (canonical={:?}) is missing in counter_yomi_aliases()",
                    alias,
                    def.canonical
                );
            }
        }
    }

    /// 1文字かな数詞が助詞・一般語と衝突しないことを検証する。
    /// 「にほん」→「2+本」、「ごにん」→「5+にん」等の誤爆を防ぐ。
    #[test]
    fn test_kana_numeral_no_false_positive_on_common_words() {
        // 「にほん」は「日本」であり「2本」ではない
        assert_eq!(parse_kana_numeric_prefix_before_counter("にほん"), None);
        // 「ごけん」は「語研/ご件」と曖昧だが1文字数詞なのでブロック
        assert_eq!(parse_kana_numeric_prefix_before_counter("ごけん"), None);

        // 「く」「し」は KANA_ONES に含まれないため、そもそも数値として解釈されない
        assert_eq!(parse_kana_numeric_prefix_before_counter("くにん"), None);
        assert_eq!(parse_kana_numeric_prefix_before_counter("しまい"), None);

        // 一方、2文字以上のかな数詞は正しく動作する
        assert!(parse_kana_numeric_prefix_before_counter("さんびき").is_some()); // 3匹
        assert!(parse_kana_numeric_prefix_before_counter("ぜろほん").is_some()); // 0本
        assert!(parse_kana_numeric_prefix_before_counter("じゅっぷん").is_some()); // 10分
        assert!(parse_kana_numeric_prefix_before_counter("さんじっぷん").is_some()); // 30分
        assert_eq!(parse_kana_numeric_prefix_before_counter("ごじっけん"), None); // ご実験
        assert!(parse_kana_numeric_prefix_before_counter("にせんえん").is_some());
        // 2000円
    }

    /// 「く」(9) と「し」(4) はかな数詞パーサーで数値として扱わない。
    /// これらは固定熟語（くがつ, しがつ等）でのみ使われ、
    /// 数の読みとしては「きゅう」「よん」が標準。
    /// 「くちょう」→9兆、「しちょう」→4兆のような誤変換を防ぐ。
    #[test]
    fn test_ku_shi_not_treated_as_numbers() {
        // 「く」「し」は parse_kana_number_exact で数値にならない
        assert_eq!(parse_numeric_exact_reading("くちょう"), None); // 口調/区長であり9兆ではない
        assert_eq!(parse_numeric_exact_reading("くおく"), None); // 9億ではない
        assert_eq!(parse_numeric_exact_reading("くまん"), None); // 9万ではない
        assert_eq!(parse_numeric_exact_reading("しちょう"), None); // 市長/視聴であり4兆ではない
        assert_eq!(parse_numeric_exact_reading("しおく"), None); // 4億ではない
        assert_eq!(parse_numeric_exact_reading("しまん"), None); // 4万ではない
        assert_eq!(parse_numeric_exact_reading("しじゅう"), None); // 始終であり40ではない

        // 「きゅう」「よん」は標準的な読みなので正しく動作する
        assert_eq!(
            parse_numeric_exact_reading("きゅうちょう"),
            Some(9_000_000_000_000)
        );
        assert_eq!(parse_numeric_exact_reading("きゅうおく"), Some(900_000_000));
        assert_eq!(parse_numeric_exact_reading("きゅうまん"), Some(90_000));
        assert_eq!(
            parse_numeric_exact_reading("よんちょう"),
            Some(4_000_000_000_000)
        );
        assert_eq!(parse_numeric_exact_reading("よんおく"), Some(400_000_000));
        assert_eq!(parse_numeric_exact_reading("よんまん"), Some(40_000));
        assert_eq!(parse_numeric_exact_reading("よんじゅう"), Some(40));

        // 「に」「ご」は標準的な読みなので引き続き動作する
        assert_eq!(parse_numeric_exact_reading("にまん"), Some(20_000));
        assert_eq!(parse_numeric_exact_reading("ごまん"), Some(50_000));
        assert_eq!(parse_numeric_exact_reading("におく"), Some(200_000_000));
        assert_eq!(parse_numeric_exact_reading("ごおく"), Some(500_000_000));
    }

    /// 「く」「し」を含む助数詞パターンが数字に変換されないことを検証する。
    #[test]
    fn test_ku_shi_before_counter_not_numeric() {
        // 「くちょうえん」は「口調+円」等であり「9兆円」ではない
        assert_eq!(
            parse_kana_numeric_prefix_before_counter("くちょうえん"),
            None
        );
        // 「しちょうえん」は「市長+円」等であり「4兆円」ではない
        assert_eq!(
            parse_kana_numeric_prefix_before_counter("しちょうえん"),
            None
        );

        // 標準的な読みでは正しく動作する
        assert!(parse_kana_numeric_prefix_before_counter("きゅうちょうえん").is_some()); // 9兆円
        assert!(parse_kana_numeric_prefix_before_counter("よんちょうえん").is_some());
        // 4兆円
    }

    /// 「3分の1」の「分の」は、言語モデルの `<NUM>分の/<NUM>ぶんの` を引く
    #[test]
    fn test_fraction() {
        assert_eq!(counter_surfaces_for("ぶんの"), Some(["分の"].as_slice()));
        assert_eq!(
            normalize_counter_key_for_lm("3分の/3ぶんの"),
            Some("<NUM>分の/<NUM>ぶんの".to_string())
        );
    }

    /// 促音便を含むかな数詞+助数詞が正しくパースされることを検証する。
    /// 例: さんびゃっぴき (300匹), ろっぴゃっぽん (600本)
    #[test]
    fn test_kana_numeric_sokuonbin_hundreds() {
        // さんびゃっぴき = 300匹
        let result = parse_kana_numeric_prefix_before_counter("さんびゃっぴき");
        assert_eq!(
            result,
            Some(NumericPrefix {
                value: 300,
                ascii_digits: "300".to_string(),
                consumed_len: "さんびゃっ".len()
            })
        );

        // ろっぴゃっぴき = 600匹
        let result = parse_kana_numeric_prefix_before_counter("ろっぴゃっぴき");
        assert_eq!(
            result,
            Some(NumericPrefix {
                value: 600,
                ascii_digits: "600".to_string(),
                consumed_len: "ろっぴゃっ".len()
            })
        );

        // はっぴゃっぴき = 800匹
        let result = parse_kana_numeric_prefix_before_counter("はっぴゃっぴき");
        assert_eq!(
            result,
            Some(NumericPrefix {
                value: 800,
                ascii_digits: "800".to_string(),
                consumed_len: "はっぴゃっ".len()
            })
        );

        // にひゃっぴき = 200匹
        assert_eq!(
            parse_kana_numeric_prefix_before_counter("にひゃっぴき"),
            Some(NumericPrefix {
                value: 200,
                ascii_digits: "200".to_string(),
                consumed_len: "にひゃっ".len()
            })
        );

        // よんひゃっぴき = 400匹
        assert_eq!(
            parse_kana_numeric_prefix_before_counter("よんひゃっぴき"),
            Some(NumericPrefix {
                value: 400,
                ascii_digits: "400".to_string(),
                consumed_len: "よんひゃっ".len()
            })
        );

        // ごひゃっぴき = 500匹
        assert_eq!(
            parse_kana_numeric_prefix_before_counter("ごひゃっぴき"),
            Some(NumericPrefix {
                value: 500,
                ascii_digits: "500".to_string(),
                consumed_len: "ごひゃっ".len()
            })
        );

        // ななひゃっぴき = 700匹
        assert_eq!(
            parse_kana_numeric_prefix_before_counter("ななひゃっぴき"),
            Some(NumericPrefix {
                value: 700,
                ascii_digits: "700".to_string(),
                consumed_len: "ななひゃっ".len()
            })
        );

        // きゅうひゃっぴき = 900匹
        assert_eq!(
            parse_kana_numeric_prefix_before_counter("きゅうひゃっぴき"),
            Some(NumericPrefix {
                value: 900,
                ascii_digits: "900".to_string(),
                consumed_len: "きゅうひゃっ".len()
            })
        );
    }
}
