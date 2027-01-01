use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;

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

#[derive(Debug)]
pub struct RomKanConverter {
    romkan_pattern: Regex,
    romkan_map: HashMap<String, String>,
    last_char_pattern: Regex,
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
        let last_char_pattern = Regex::new(&(pattern + "$")).unwrap();

        Ok(RomKanConverter {
            romkan_pattern,
            romkan_map,
            last_char_pattern,
        })
    }

    pub fn default_mapping() -> anyhow::Result<RomKanConverter> {
        Self::new(&detect_resource_path("romkan", "default.json")?)
    }
}

impl RomKanConverter {
    pub fn to_hiragana(&self, src: &str) -> String {
        let src = src.to_ascii_lowercase();
        let src = src.replace("nn", "n'"); // replace nn as n'.
        let retval = self.romkan_pattern.replace_all(&src, |caps: &Captures| {
            let matched = caps.get(1).unwrap();
            let rom = matched.as_str();
            if self.is_part_of_number(&src, matched.start(), rom) {
                rom.to_string()
            } else if let Some(e) = self.romkan_map.get(rom) {
                e.to_string()
            } else {
                rom.to_string()
            }
        });
        retval.into_owned()
    }

    /// `src` の `position` にある記号 `key` が、「03-1234」「3.14」「2,798」「12/31」のような、数字の一部かどうか。
    ///
    /// 数字にはさまれているか、「-5度」のように先頭の「-」に数字が続くときだけ、数字の一部とみなす。
    /// かな入力のように、数字や記号をほかの文字に割り当てている表では `false` になる。
    fn is_part_of_number(&self, src: &str, position: usize, key: &str) -> bool {
        let symbol = match key {
            "-" => "ー",
            "." => "。",
            "," => "、",
            "/" => "・",
            _ => return false,
        };
        let is_digit =
            |c: char| c.is_ascii_digit() && !self.romkan_map.contains_key(c.to_string().as_str());
        let (head, tail) = (&src[..position], &src[position + 1..]);
        self.romkan_map.get(key).is_some_and(|kana| kana == symbol)
            && (head.ends_with(is_digit) || (head.is_empty() && key == "-"))
            && tail.starts_with(is_digit)
    }

    /// 末尾の `n` や `ny` のように、次の入力で「な」や「にゃ」に変わるかもしれない部分を切り離す。
    ///
    /// `hogen` は `("hoge", "n")` に、「ん」に決まっている `hogenn` は `("hogenn", "")` になる。
    /// `n` を「ん」に割り当てていない表（かな入力など）では切り離さない。
    pub fn split_pending_n<'a>(&self, src: &'a str) -> (&'a str, &'a str) {
        if self.romkan_map.get("n").is_none_or(|kana| kana != "ん") {
            return (src, "");
        }
        let lower = src.to_ascii_lowercase().replace("nn", "n'");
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
        let lower = src.to_ascii_lowercase().replace("nn", "n'");
        self.romkan_pattern
            .find_iter(&lower)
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
        self.last_char_pattern.replace(src, "").to_string()
    }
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
            ("2-", "2ー"),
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
            ("1.ringo", "1。りんご", "1.りんご"),
            ("desu.1", "です。1", "です.1"),
            (".5", "。5", ".5"),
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
        Ok(())
    }
}
