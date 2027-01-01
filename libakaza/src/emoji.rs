//! `:eyes` のようなショートコードから絵文字を探す。設計は docs/adr/0021 を参照。

/// `:` だけを入力したときに出すもの
const COMMON: &[&str] = &[
    "+1",
    "pray",
    "eyes",
    "tada",
    "joy",
    "smile",
    "sob",
    "heart",
    "thinking",
    "clap",
    "bow",
    "ok_hand",
    "muscle",
    "sweat_smile",
    "white_check_mark",
    "fire",
    "rocket",
    "sparkles",
    "raised_hands",
    "wave",
];

/// 入力の末尾にある、絵文字を探す指示
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmojiQuery<'a> {
    /// `:` より前の入力
    pub head: &'a str,
    /// `:` から後ろの、入力したとおりの文字列
    pub typed: &'a str,
    /// 探す言葉。`:` だけを入力したときは空
    pub keyword: &'a str,
    /// `:eyes:` のように、ショートコードを `:` で閉じているか
    pub closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmojiMatch {
    pub emoji: &'static str,
    pub shortcode: &'static str,
}

impl<'a> EmojiQuery<'a> {
    /// ローマ字の入力から、絵文字を探す指示を取り出す。なければ `None` を返す。
    pub fn parse(input: &'a str) -> Option<Self> {
        if let Some(body) = input.strip_suffix(':')
            && let Some(query) = Self::parse_open(body)
            && query.is_exact()
        {
            return Some(EmojiQuery {
                typed: &input[query.head.len()..],
                closed: true,
                ..query
            });
        }
        Self::parse_open(input)
    }

    fn parse_open(input: &'a str) -> Option<Self> {
        let (head, keyword) = input.rsplit_once(':')?;
        let is_keyword = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-');
        keyword.chars().all(is_keyword).then(|| EmojiQuery {
            head,
            typed: &input[head.len()..],
            keyword,
            closed: false,
        })
    }

    /// ショートコードを最後まで入力したとみなせるかどうか。
    ///
    /// `:a` は「：あ」、`3:100` は比かもしれないので、含めない
    pub fn is_exact(&self) -> bool {
        let has_letter = self.keyword.contains(|c: char| c.is_ascii_alphabetic());
        self.keyword.len() >= 2
            && (has_letter || self.head.is_empty())
            && emojis::get_by_shortcode(&self.keyword.to_ascii_lowercase()).is_some()
    }

    /// 絵文字を、近いものから `limit` 個まで返す。
    ///
    /// ショートコードの一致、前方一致、ショートコードか英語名に含まれる単語の前方一致の順に並べる
    pub fn search(&self, limit: usize) -> Vec<EmojiMatch> {
        if self.keyword.is_empty() {
            return COMMON
                .iter()
                .filter_map(|shortcode| {
                    let emoji = emojis::get_by_shortcode(shortcode)?.as_str();
                    Some(EmojiMatch { emoji, shortcode })
                })
                .take(limit)
                .collect();
        }
        let keyword = self.keyword.to_ascii_lowercase();
        let mut matches: Vec<_> = emojis::iter()
            .filter_map(|emoji| rank(emoji, &keyword))
            .collect();
        matches.sort_by_key(|(rank, _)| *rank);
        matches.into_iter().map(|(_, it)| it).take(limit).collect()
    }
}

/// `keyword` に当てはまれば、並べる順と、当てはまったショートコードを返す
fn rank(emoji: &'static emojis::Emoji, keyword: &str) -> Option<((u8, usize), EmojiMatch)> {
    let has_word = |text: &str| {
        text.split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word.to_ascii_lowercase().starts_with(keyword))
    };
    let by_shortcode = emoji.shortcodes().filter_map(|shortcode| {
        let rank = if shortcode == keyword {
            (0, 0)
        } else if shortcode.starts_with(keyword) {
            (1, shortcode.len())
        } else if has_word(shortcode) {
            (2, 0)
        } else {
            return None;
        };
        Some((rank, shortcode))
    });
    let (rank, shortcode) = by_shortcode.min().or_else(|| {
        let shortcode = emoji.shortcode()?;
        has_word(emoji.name()).then_some(((3, 0), shortcode))
    })?;
    let emoji = emoji.as_str();
    Some((rank, EmojiMatch { emoji, shortcode }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(input: &str) -> Vec<&'static str> {
        let query = EmojiQuery::parse(input).unwrap();
        query.search(10).into_iter().map(|it| it.emoji).collect()
    }

    #[test]
    fn test_parse() {
        let query = EmojiQuery::parse("ryoukai:eyes").unwrap();
        assert_eq!(
            (query.head, query.typed, query.keyword, query.closed),
            ("ryoukai", ":eyes", "eyes", false)
        );
        let query = EmojiQuery::parse("ryoukai:eyes:").unwrap();
        assert_eq!(
            (query.head, query.typed, query.keyword, query.closed),
            ("ryoukai", ":eyes:", "eyes", true)
        );
        // ショートコードでなければ、新しい `:` とみなす
        let query = EmojiQuery::parse(":nani:").unwrap();
        assert_eq!((query.head, query.keyword), (":nani", ""));

        assert_eq!(EmojiQuery::parse("eyes"), None);
        assert_eq!(EmojiQuery::parse(":eyes,"), None);
        assert_eq!(EmojiQuery::parse("http://"), None);
    }

    #[test]
    fn test_is_exact() {
        let is_exact = |input| EmojiQuery::parse(input).unwrap().is_exact();
        for input in [":eyes", ":+1", ":100", ":EYES", "ryoukai:eyes"] {
            assert!(is_exact(input), "{input}");
        }
        for input in [":", ":a", ":eye_", "3:100"] {
            assert!(!is_exact(input), "{input}");
        }
    }

    #[test]
    fn test_search() {
        assert_eq!(search(":eyes")[0], "👀");
        assert_eq!(search(":thumbsup")[0], "👍");
        // 前方一致は、短いものから
        assert_eq!(search(":eye")[1], "👀");
        // 途中の単語でも探せる
        assert!(search(":tears").contains(&"😂"));
        assert!(search(":zzzz").is_empty());
    }

    /// 一覧に書いたショートコードが、すべて辞書にあること
    #[test]
    fn test_common() {
        let query = EmojiQuery::parse(":").unwrap();
        assert_eq!(query.search(100).len(), COMMON.len());
    }
}
