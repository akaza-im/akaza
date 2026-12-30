//! 分かち書きの辞書 (ipadic) が決めた読みを、実際の使われ方に近づける。
//!
//! 分かち書きは、同じ表記には決まって同じ読みを返すことが多い。
//! そのまま数えると「金/かね」のような読みが集計に 1 回も出てこず、
//! かな漢字変換の候補として選ばれなくなる。

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};

use anyhow::{Context, bail};

/// 読みの候補と、その割合の累積 (最後が 1.0)
type Readings = Vec<(String, f64)>;

/// 複数の読みがある語について、読みごとの割合を持つ表
#[derive(Default)]
pub struct ReadingTable {
    /// 表記 → (品詞, 読みの割合)
    map: HashMap<String, Vec<(String, Readings)>>,
}

impl ReadingTable {
    /// `表記 \t 品詞 \t 読み \t 割合` の形のファイルを読む。`#` で始まる行はコメント。
    /// 品詞は、分かち書きの辞書の素性を品詞から活用形までつないだもの。
    pub fn load(path: &str) -> anyhow::Result<Self> {
        let file = File::open(path).with_context(|| format!("Cannot open {path}"))?;
        Self::parse(BufReader::new(file)).with_context(|| format!("Invalid reading table: {path}"))
    }

    fn parse(reader: impl BufRead) -> anyhow::Result<Self> {
        let mut map: HashMap<String, Vec<(String, Readings)>> = HashMap::new();
        for line in reader.lines() {
            let line = line?;
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            let [surface, pos, yomi, share] = cols[..] else {
                bail!("Expected 4 columns: {line:?}");
            };
            let share: f64 = share.parse().with_context(|| line.clone())?;
            if !(share > 0.0 && share <= 1.0) {
                bail!("Share is out of range: {line:?}");
            }
            let entries = map.entry(surface.to_string()).or_default();
            let reading = (yomi.to_string(), share);
            match entries.iter_mut().find(|(id, _)| id == pos) {
                Some((_, readings)) => readings.push(reading),
                None => entries.push((pos.to_string(), vec![reading])),
            }
        }
        for (_, readings) in map.values_mut().flatten() {
            let total: f64 = readings.iter().map(|(_, share)| share).sum();
            let mut acc = 0.0;
            for (_, share) in readings.iter_mut() {
                acc += *share / total;
                *share = acc;
            }
        }
        Ok(ReadingTable { map })
    }

    /// 語の読みを、表の割合に従って選ぶ。表にない語は None。
    ///
    /// 乱数の代わりに文と語の位置から決めるので、何度実行しても同じ結果になる。
    pub fn choose(
        &self,
        surface: &str,
        feature: &str,
        sentence: &str,
        position: usize,
    ) -> Option<&str> {
        let (_, readings) = self.map.get(surface)?.iter().find(|(pos, _)| {
            feature
                .strip_prefix(pos.as_str())
                .is_some_and(|rest| rest.starts_with(','))
        })?;
        let p = unit_hash(sentence, position);
        readings
            .iter()
            .find(|(_, acc)| p < *acc)
            .or(readings.last())
            .map(|(yomi, _)| yomi.as_str())
    }
}

/// 文と位置から 0 以上 1 未満の値を作る (FNV-1a と、偏りをならす仕上げ)
fn unit_hash(sentence: &str, position: usize) -> f64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in sentence.bytes().chain((position as u64).to_le_bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51afd7ed558ccd);
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ceb9fe1a85ec53);
    h ^= h >> 33;
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// 音読みの助数詞。直前の数字で読みが変わるもの。
/// 「組 (くみ)」「皿 (さら)」のような訓読みの助数詞は「ひとくみ」のように別の変わり方をするので入れない。
const COUNTERS: &[&str] = &[
    "回", "回目", "階", "個", "箇所", "か所", "カ所", "ヶ所", "ヵ所", "ケ所", "か月", "カ月",
    "ヶ月", "ヵ月", "ケ月", "か国", "カ国", "ヶ国", "ヵ国", "件", "軒", "機", "曲", "句", "局",
    "種", "種類", "冊", "歳", "才", "週", "週間", "周", "周年", "世紀", "世帯", "戦", "隻", "足",
    "着", "頭", "点", "通", "丁", "丁目", "等", "体", "本", "匹", "杯", "発", "泊", "歩", "分",
    "分間", "票", "編", "片",
];

/// 漢数字 1 文字と助数詞をつなげたときの読みを返す。変わらないときは None。
///
/// ipadic は「一」「回」を別々に読むので、つなげると「いちかい」になってしまう。
/// `after_numeral` は、直前にも数字があるか (「十二日」の「二日」など)。
pub fn numeral_reading(
    numeral: &str,
    counter: &str,
    counter_yomi: &str,
    after_numeral: bool,
) -> Option<String> {
    if let "日" | "日間" = counter {
        // 「一日」は「いちにち」と「ついたち」のどちらもあるので変えない。
        // 「十二日」「二十日」「二三日」では、「四日」だけが「よっか」のまま
        let day = match numeral {
            "四" => "よっか",
            _ if after_numeral => return None,
            "二" => "ふつか",
            "三" => "みっか",
            "五" => "いつか",
            "六" => "むいか",
            "七" => "なのか",
            "八" => "ようか",
            "九" => "ここのか",
            "十" => "とおか",
            _ => return None,
        };
        let suffix = if counter == "日間" { "かん" } else { "" };
        return Some(format!("{day}{suffix}"));
    }
    let irregular = match (numeral, counter) {
        // 「十一人」は「じゅういちにん」
        ("一" | "二", "人") if after_numeral => return None,
        ("一", "人") => Some("ひとり"),
        ("二", "人") => Some("ふたり"),
        ("四", "人") => Some("よにん"),
        ("四", "時") => Some("よじ"),
        ("四", "時間") => Some("よじかん"),
        ("四", "時半") => Some("よじはん"),
        ("四", "円") => Some("よえん"),
        ("四", "年生") => Some("よねんせい"),
        ("四", "年") => Some("よねん"),
        ("四", "年間") => Some("よねんかん"),
        ("七", "時") => Some("しちじ"),
        ("七", "時半") => Some("しちじはん"),
        ("九", "時") => Some("くじ"),
        ("九", "時半") => Some("くじはん"),
        ("九", "時間") => Some("くじかん"),
        _ => None,
    };
    if irregular.is_some() {
        return irregular.map(str::to_string);
    }
    if !COUNTERS.contains(&counter) {
        return None;
    }
    let first = counter_yomi.chars().next()?;
    let rest = &counter_yomi[first.len_utf8()..];
    let is_k = "かきくけこ".contains(first);
    let is_st = "さしすせそたちつてと".contains(first);
    let p_row = match first {
        'は' => Some('ぱ'),
        'ひ' => Some('ぴ'),
        'ふ' => Some('ぷ'),
        'へ' => Some('ぺ'),
        'ほ' => Some('ぽ'),
        _ => None,
    };
    let sokuon = match numeral {
        "一" if is_k || is_st || p_row.is_some() => "いっ",
        "六" if is_k || p_row.is_some() => "ろっ",
        "八" if is_k || is_st || p_row.is_some() => "はっ",
        "十" if is_k || is_st || p_row.is_some() => "じゅっ",
        "百" if is_k || p_row.is_some() => "ひゃっ",
        "三" | "何" => {
            let voiced = match counter {
                "本" => "ぼん".to_string(),
                "匹" => "びき".to_string(),
                "杯" => "ばい".to_string(),
                "階" => "がい".to_string(),
                "軒" => "げん".to_string(),
                "足" => "ぞく".to_string(),
                "分" | "分間" | "泊" | "発" | "票" | "編" | "歩" => {
                    format!("{}{rest}", p_row?)
                }
                _ => return None,
            };
            let head = if numeral == "三" { "さん" } else { "なん" };
            return Some(format!("{head}{voiced}"));
        }
        _ => return None,
    };
    Some(format!("{sokuon}{}{rest}", p_row.unwrap_or(first)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_numeral_reading() {
        let f = |n, c, y| numeral_reading(n, c, y, false);
        let after = |n, c, y| numeral_reading(n, c, y, true);
        assert_eq!(f("一", "回", "かい").as_deref(), Some("いっかい"));
        assert_eq!(f("一", "本", "ほん").as_deref(), Some("いっぽん"));
        assert_eq!(f("一", "冊", "さつ").as_deref(), Some("いっさつ"));
        assert_eq!(f("三", "本", "ほん").as_deref(), Some("さんぼん"));
        assert_eq!(f("六", "回", "かい").as_deref(), Some("ろっかい"));
        assert_eq!(f("六", "冊", "さつ"), None);
        assert_eq!(f("一", "人", "にん").as_deref(), Some("ひとり"));
        assert_eq!(f("二", "人", "にん").as_deref(), Some("ふたり"));
        assert_eq!(f("四", "人", "にん").as_deref(), Some("よにん"));
        assert_eq!(f("三", "階", "かい").as_deref(), Some("さんがい"));
        assert_eq!(f("三", "分", "ふん").as_deref(), Some("さんぷん"));
        assert_eq!(f("何", "本", "ほん").as_deref(), Some("なんぼん"));
        assert_eq!(f("何", "回", "かい"), None);
        assert_eq!(f("三", "人", "にん"), None);
        assert_eq!(f("一", "年", "ねん"), None);
        assert_eq!(f("一", "組", "くみ"), None);
        assert_eq!(f("三", "歩", "ほ").as_deref(), Some("さんぽ"));
        assert_eq!(f("四", "円", "えん").as_deref(), Some("よえん"));
        assert_eq!(f("四", "年生", "ねんせい").as_deref(), Some("よねんせい"));
        assert_eq!(f("七", "時", "じ").as_deref(), Some("しちじ"));
        assert_eq!(f("二", "日", "にち").as_deref(), Some("ふつか"));
        assert_eq!(f("十", "日間", "にちかん").as_deref(), Some("とおかかん"));
        assert_eq!(f("一", "日", "にち"), None);
        assert_eq!(after("二", "日", "にち"), None);
        assert_eq!(after("四", "日", "にち").as_deref(), Some("よっか"));
        assert_eq!(after("一", "人", "にん"), None);
        assert_eq!(after("四", "人", "にん").as_deref(), Some("よにん"));
    }

    #[test]
    fn test_reading_table() -> anyhow::Result<()> {
        let table = ReadingTable::parse(
            "# comment\n金\t名詞,一般\tきん\t0.6\n金\t名詞,一般\tかね\t0.4\n".as_bytes(),
        )?;
        let mut kane = 0;
        for i in 0..10000 {
            let s = format!("文{i}");
            let got = table
                .choose("金", "名詞,一般,*,*,*,*,金,キン,キン", &s, 0)
                .unwrap();
            assert_eq!(
                table.choose("金", "名詞,一般,*,*,*,*,金,キン,キン", &s, 0),
                Some(got)
            );
            kane += usize::from(got == "かね");
        }
        assert!((3800..4200).contains(&kane), "{kane}");
        assert_eq!(
            table.choose("金", "名詞,固有名詞,人名,姓,*,*,金,キム,キム", "文", 0),
            None
        );
        assert!(ReadingTable::parse("金\t名詞,一般\tきん\n".as_bytes()).is_err());
        Ok(())
    }
}
