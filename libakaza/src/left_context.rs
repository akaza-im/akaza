use crate::graph::candidate::Candidate;

/// 変換する読みの直前にある単語。直前に確定した内容を覚えておくために使う。
///
/// 覚えるのは、bigram と skip-bigram に必要な末尾の 2 語だけ。
/// 文脈がないときは、これまでどおり文頭から始まるものとして変換する。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeftContext {
    /// 古い順
    words: Vec<Candidate>,
}

const MAX_WORDS: usize = 2;

impl LeftContext {
    pub fn new(words: &[Candidate]) -> Self {
        let mut context = Self::default();
        context.push(words);
        context
    }

    /// 確定した単語を加える。文が終わったら、それまでの文脈を捨てる。
    pub fn push(&mut self, words: &[Candidate]) {
        for word in words {
            if ends_sentence(&word.surface) {
                self.words.clear();
                continue;
            }
            if self.words.len() == MAX_WORDS {
                self.words.remove(0);
            }
            self.words.push(word.clone());
        }
    }

    pub fn clear(&mut self) {
        self.words.clear();
    }

    /// `word` と、それより前の単語を忘れる。
    ///
    /// 途中の単語だけを抜くと、隣り合っていない単語がつながって見えてしまうため。
    pub fn forget(&mut self, word: &Candidate) {
        let is_same = |it: &Candidate| it.surface == word.surface && it.yomi == word.yomi;
        if let Some(pos) = self.words.iter().rposition(is_same) {
            self.words.drain(..=pos);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// 直前の単語
    pub(crate) fn last(&self) -> Option<&Candidate> {
        self.words.last()
    }

    /// 直前の単語の、さらに 1 つ前の単語
    pub(crate) fn second_last(&self) -> Option<&Candidate> {
        self.words.iter().rev().nth(1)
    }
}

fn ends_sentence(surface: &str) -> bool {
    surface == "." || surface.ends_with(['。', '．', '！', '？', '!', '?', '\n'])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(surface: &str) -> Candidate {
        Candidate::new(surface, surface, 0.0)
    }

    #[test]
    fn keeps_last_two_words() {
        let mut context = LeftContext::default();
        assert!(context.is_empty());

        context.push(&[word("私")]);
        assert_eq!(context.last(), Some(&word("私")));
        assert_eq!(context.second_last(), None);

        // 確定をまたいで覚えている
        context.push(&[word("の")]);
        assert_eq!(context.last(), Some(&word("の")));
        assert_eq!(context.second_last(), Some(&word("私")));

        context.push(&[word("名前"), word("は"), word("中野")]);
        assert_eq!(context.last(), Some(&word("中野")));
        assert_eq!(context.second_last(), Some(&word("は")));

        context.clear();
        assert!(context.is_empty());
    }

    #[test]
    fn forgets_word() {
        let context = LeftContext::new(&[word("私"), word("の")]);
        let forget = |surface| {
            let mut context = context.clone();
            context.forget(&word(surface));
            context
        };
        assert_eq!(forget("名前"), context);
        assert_eq!(forget("私"), LeftContext::new(&[word("の")]));
        assert!(forget("の").is_empty());
    }

    #[test]
    fn forgets_at_the_end_of_sentence() {
        for end in ["。", "．", "！", "？", "!", "?", ".", "です。"] {
            let context = LeftContext::new(&[word("中野"), word("です"), word(end)]);
            assert!(context.is_empty(), "{end}");
        }

        // 読点では文が続く
        let context = LeftContext::new(&[word("は"), word("、")]);
        assert_eq!(context.last(), Some(&word("、")));

        // 文の途中から始まる確定でも、最後の文だけを使う
        let context = LeftContext::new(&[word("です"), word("。"), word("次")]);
        assert_eq!(context.last(), Some(&word("次")));
        assert_eq!(context.second_last(), None);
    }
}
