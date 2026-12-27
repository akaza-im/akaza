use crate::graph::candidate::Candidate;

/// 覚えておく語句の数。超えたら、最後に使ったのが古いものから忘れる
const MAX_PHRASES: usize = 5000;
/// 覚える語句の読みの長さ。短いと打鍵がほとんど減らず、長い文は同じものを打ち直すことが少ない
const YOMI_LEN: std::ops::RangeInclusive<usize> = 4..=40;

/// 確定した語句の履歴。読みの途中から、続きを予測するために使う。
///
/// bigram の学習データをたどっても語句は組み立てられるが、確定したことのない並びが混ざるので、
/// 確定した並びのまま覚える (`docs/adr/0018-predict-from-phrase-history.md`)。
#[derive(Default)]
pub(crate) struct PhraseHistory {
    /// 最後に使ったのが古い順
    phrases: Vec<Phrase>,
}

struct Phrase {
    yomi: String,
    words: Vec<Candidate>,
    count: u32,
}

impl Phrase {
    /// 予測に使わない語句なら `None`
    fn new(words: &[Candidate], count: u32) -> Option<Self> {
        let yomi: String = words.iter().map(|it| it.yomi.as_str()).collect();
        // 英数字を含む語句は、番号や URL のように、覚えても役に立たず、残したくないものが多い
        let has_ascii = yomi.contains(|c: char| c.is_ascii_alphanumeric());
        // 保存するときの区切り文字のタブのほか、端末に確定すると誤動作につながる文字も除く
        let has_control = words.iter().any(|it| it.surface.contains(char::is_control));
        if has_ascii || has_control || !YOMI_LEN.contains(&yomi.chars().count()) {
            return None;
        }
        let words = words
            .iter()
            .map(|it| Candidate::new(&it.yomi, &it.surface, 0.0))
            .collect();
        Some(Phrase { yomi, words, count })
    }

    fn is_same(&self, words: &[Candidate]) -> bool {
        self.words.len() == words.len() && self.words.iter().zip(words).all(|(a, b)| is_same(a, b))
    }
}

fn is_same(a: &Candidate, b: &Candidate) -> bool {
    a.surface == b.surface && a.yomi == b.yomi
}

/// 句読点や括弧のように、語句の区切りになる単語かどうか
fn is_symbol(word: &Candidate) -> bool {
    !word.yomi.contains(char::is_alphanumeric)
}

impl PhraseHistory {
    /// 保存した内容から作る。`entries` は [`Self::entries`] の形式
    pub(crate) fn new(entries: Vec<(String, u32)>) -> Self {
        let parse = |(key, count): (String, u32)| {
            let words: Option<Vec<_>> = key
                .split('\t')
                .map(|word| word.rsplit_once('/'))
                .map(|it| it.map(|(surface, yomi)| Candidate::new(yomi, surface, 0.0)))
                .collect();
            Phrase::new(&words?, count)
        };
        let mut history = PhraseHistory {
            phrases: entries.into_iter().filter_map(parse).collect(),
        };
        history.forget_excess();
        history
    }

    /// 保存する内容。`表記/読み` をタブでつないだものと回数を、最後に使ったのが古い順に並べる
    pub(crate) fn entries(&self) -> Vec<(String, u32)> {
        let key = |phrase: &Phrase| {
            let keys: Vec<_> = phrase.words.iter().map(Candidate::key).collect();
            keys.join("\t")
        };
        self.phrases.iter().map(|it| (key(it), it.count)).collect()
    }

    /// 確定した単語の並びを、句読点などで区切って覚える。覚えたものがあれば `true` を返す
    pub(crate) fn record(&mut self, words: &[Candidate]) -> bool {
        let mut recorded = false;
        for words in words.split(is_symbol) {
            let old = self.phrases.iter().position(|it| it.is_same(words));
            let count = old.map_or(0, |index| self.phrases.remove(index).count);
            if let Some(phrase) = Phrase::new(words, count.saturating_add(1)) {
                self.phrases.push(phrase);
                recorded = true;
            }
        }
        self.forget_excess();
        recorded
    }

    fn forget_excess(&mut self) {
        let excess = self.phrases.len().saturating_sub(MAX_PHRASES);
        self.phrases.drain(..excess);
    }

    /// 読みが `prefixes` のどれかで始まる語句を、よく使う順に `limit` 個まで返す。
    ///
    /// 回数が同じなら、最近使ったものを先にする。読みが `prefixes` と同じ語句は返さない。
    pub(crate) fn predict(&self, prefixes: &[String], limit: usize) -> Vec<Vec<Candidate>> {
        let mut found: Vec<&Phrase> = self
            .phrases
            .iter()
            .rev()
            .filter(|it| !prefixes.contains(&it.yomi))
            .filter(|it| prefixes.iter().any(|prefix| it.yomi.starts_with(prefix)))
            .collect();
        found.sort_by_key(|it| std::cmp::Reverse(it.count));
        let words = found.into_iter().take(limit).map(|it| it.words.clone());
        words.collect()
    }

    /// 語句を忘れる。覚えていなければ `false` を返す
    pub(crate) fn forget(&mut self, words: &[Candidate]) -> bool {
        self.remove_if(|it| it.is_same(words))
    }

    /// 単語を含む語句をすべて忘れる。忘れたものがあれば `true` を返す
    pub(crate) fn forget_word(&mut self, word: &Candidate) -> bool {
        self.remove_if(|it| it.words.iter().any(|it| is_same(it, word)))
    }

    fn remove_if(&mut self, matches: impl Fn(&Phrase) -> bool) -> bool {
        let len = self.phrases.len();
        self.phrases.retain(|it| !matches(it));
        self.phrases.len() != len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `表記/読み` を空白で区切って書く
    fn words(text: &str) -> Vec<Candidate> {
        let word = |it: &str| {
            let (surface, yomi) = it.split_once('/').unwrap();
            Candidate::new(yomi, surface, 1.0)
        };
        text.split(' ').map(word).collect()
    }

    fn predict(history: &PhraseHistory, prefixes: &[&str]) -> Vec<String> {
        let prefixes: Vec<_> = prefixes.iter().map(|it| it.to_string()).collect();
        let surface = |it: Vec<Candidate>| it.into_iter().map(|it| it.surface).collect();
        let phrases = history.predict(&prefixes, 3);
        phrases.into_iter().map(surface).collect()
    }

    const OSEWA: &str = "お世話/おせわ に/に なって/なって おり/おり ます/ます";

    #[test]
    fn predicts_by_prefix() {
        let mut history = PhraseHistory::default();
        assert!(history.record(&words(OSEWA)));
        assert_eq!(predict(&history, &["おせ"]), ["お世話になっております"]);
        // 単語の途中でも、単語をまたいでもよい
        assert_eq!(
            predict(&history, &["おせわにな"]),
            ["お世話になっております"]
        );
        assert!(predict(&history, &["おそ"]).is_empty());
        assert!(predict(&history, &[]).is_empty());
        assert!(
            predict(&history, &["おせわになっております"]).is_empty(),
            "打ち終わっていれば、続きはない"
        );
    }

    #[test]
    fn orders_by_count_then_recency() {
        let mut history = PhraseHistory::default();
        for text in [
            "大阪/おおさか",
            "大晦日/おおみそか",
            "大晦日/おおみそか",
            "大騒ぎ/おおさわぎ",
            "大通り/おおどおり",
        ] {
            history.record(&words(text));
        }
        assert_eq!(predict(&history, &["おお"]), ["大晦日", "大通り", "大騒ぎ"]);
        assert_eq!(
            predict(&history, &["おおさ", "おおど"]),
            ["大通り", "大騒ぎ", "大阪"]
        );
    }

    #[test]
    fn splits_at_symbols() {
        let mut history = PhraseHistory::default();
        history.record(&words(
            "お疲れ様/おつかれさま です/です 。/。 会議/かいぎ の/の 件/けん 、/、",
        ));
        assert_eq!(predict(&history, &["おつ"]), ["お疲れ様です"]);
        assert_eq!(predict(&history, &["かい"]), ["会議の件"]);
    }

    #[test]
    fn ignores_unsuitable_phrases() {
        let mut history = PhraseHistory::default();
        let long = "長い/ながい ".repeat(14);
        for text in [
            "記者/きしゃ",
            "暗証/あんしょう 番号/ばんごう 1234/1234",
            "GitHub/GitHub",
            "。/。",
            long.trim(),
        ] {
            assert!(!history.record(&words(text)), "{text}");
        }
        assert!(!history.record(&[]));
        assert!(!history.record(&[Candidate::new("せいぎょもじ", "制御\u{1b}[2J文字", 0.0)]));
        assert!(history.phrases.is_empty());
    }

    #[test]
    fn forgets_old_phrases() {
        let mut history = PhraseHistory::default();
        history.record(&words("最初/さいしょ の/の"));
        history.record(&words("二番目/にばんめ"));
        for i in 0..MAX_PHRASES - 2 {
            history.record(&[Candidate::new("おなじよみ", &format!("表記{i}"), 0.0)]);
        }
        // 使い直したものは残る
        history.record(&words("最初/さいしょ の/の"));
        history.record(&words("最後/さいごの"));
        assert_eq!(history.phrases.len(), MAX_PHRASES);
        assert_eq!(predict(&history, &["さいし"]), ["最初の"]);
        assert!(predict(&history, &["にば"]).is_empty());

        // 上限を超えるファイルを読み込んでも、新しいものだけを残す
        let mut entries = vec![("二番目/にばんめ".to_string(), 1)];
        entries.extend(history.entries());
        let restored = PhraseHistory::new(entries);
        assert_eq!(restored.phrases.len(), MAX_PHRASES);
        assert!(predict(&restored, &["にば"]).is_empty());
    }

    #[test]
    fn forgets_phrases() {
        let mut history = PhraseHistory::default();
        history.record(&words(OSEWA));
        history.record(&words("お世話/おせわ を/を する/する"));
        history.record(&words("汚染/おせん 水/すい"));

        assert!(!history.forget(&words("お世話/おせわ")));
        assert!(history.forget(&words(OSEWA)));
        assert_eq!(predict(&history, &["おせ"]), ["汚染水", "お世話をする"]);

        assert!(history.forget_word(&words("お世話/おせわ")[0]));
        assert!(!history.forget_word(&words("お世話/おせわ")[0]));
        assert_eq!(predict(&history, &["おせ"]), ["汚染水"]);
    }

    #[test]
    fn restores_from_entries() {
        let mut history = PhraseHistory::default();
        history.record(&words("大阪/おおさか"));
        history.record(&words(OSEWA));
        history.record(&words("大騒ぎ/おおさわぎ"));
        let mut entries = history.entries();
        assert_eq!(entries[1].1, 1);

        entries.push(("壊れたデータ".to_string(), 1));
        let restored = PhraseHistory::new(entries);
        assert_eq!(restored.entries(), history.entries());
        assert_eq!(predict(&restored, &["おお"]), ["大騒ぎ", "大阪"]);
    }
}
