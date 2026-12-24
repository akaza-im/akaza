use rustc_hash::FxHashMap;

use crate::cost::calc_cost;
use crate::graph::candidate::Candidate;
use crate::graph::word_node::BOS_TOKEN_KEY;
use crate::left_context::LeftContext;
use crate::numeric_counter::normalize_counter_key_for_user_stats;
use crate::user_side_data::pair_index::{PairIndex, PairWord};

#[derive(Default)]
pub(crate) struct SkipBigramUserStats {
    /// ユニーク単語数
    unique_words: u32,
    /// 総単語出現数
    total_words: u32,
    /// skip-bigram の出現頻度。"surface1/kana1\tsurface2/kana2" がキー。
    pub(crate) word_count: FxHashMap<String, u32>,
    /// `word_count` を番号で引くための索引
    index: PairIndex,
}

impl SkipBigramUserStats {
    pub(crate) fn new(
        unique_words: u32,
        total_words: u32,
        word_count: FxHashMap<String, u32>,
    ) -> SkipBigramUserStats {
        SkipBigramUserStats {
            unique_words,
            total_words,
            index: PairIndex::new(&word_count),
            word_count,
        }
    }

    /// skip-bigram のエッジコストを計算する。
    pub(crate) fn get_cost(&self, word1: PairWord, word2: PairWord) -> Option<f32> {
        let count = self.index.count(word1, word2)?;
        Some(calc_cost(count, self.total_words, self.unique_words))
    }

    /// `get_cost` に渡す番号を引く。`key` は `表記/読み`
    pub(crate) fn word(&self, key: &str) -> PairWord {
        self.index.word(key)
    }

    fn record_pair(&mut self, key1: &str, key2: &str) {
        let key = format!("{}\t{}", key1, key2);
        let count = self.word_count.get(&key).copied().unwrap_or(0) + 1;
        if count == 1 {
            self.unique_words += 1;
        }
        self.index.set(&key, count);
        self.word_count.insert(key, count);
        self.total_words += 1;
    }

    /// `keys` の単語を含むペアをすべて忘れる。消したものがあれば `true` を返す
    pub(crate) fn forget(&mut self, keys: &[String]) -> bool {
        let (unique, total) = self.index.remove_pairs_of(keys, &mut self.word_count);
        self.unique_words -= unique;
        self.total_words -= total;
        unique > 0
    }

    /// 直前に確定した単語からの skip-bigram ペアを記録する。
    pub(crate) fn record_context(&mut self, context: &LeftContext, candidates: &[Candidate]) {
        if let (Some(before), Some(first)) = (context.second_last(), candidates.first()) {
            self.record_candidates(before, first);
        }
        if let (Some(prev), Some(second)) = (context.last(), candidates.get(1)) {
            self.record_candidates(prev, second);
        }
    }

    fn record_candidates(&mut self, word1: &Candidate, word2: &Candidate) {
        let key = |word: &Candidate| {
            let key = word.key();
            normalize_counter_key_for_user_stats(&key).unwrap_or(key)
        };
        self.record_pair(&key(word1), &key(word2));
    }

    /// candidates から skip-bigram ペア (i-2, i) を記録する。
    /// BOS を仮想的な位置 -1 として扱い、BOS→candidates[1] も記録する。
    pub(crate) fn record_entries(&mut self, candidates: &[Candidate]) {
        // BOS → candidates[1] (BOS が位置 -1、candidates[0] が位置 0、candidates[1] が位置 1)
        if candidates.len() >= 2 {
            let key2 = normalize_counter_key_for_user_stats(&candidates[1].key())
                .unwrap_or(candidates[1].key());
            self.record_pair(BOS_TOKEN_KEY, &key2);
        }

        // 通常の skip-bigram (i-2, i)
        for i in 2..candidates.len() {
            let key1 = normalize_counter_key_for_user_stats(&candidates[i - 2].key())
                .unwrap_or(candidates[i - 2].key());
            let key2 = normalize_counter_key_for_user_stats(&candidates[i].key())
                .unwrap_or(candidates[i].key());
            self.record_pair(&key1, &key2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bos_skip_bigram_with_two_candidates() {
        let mut stats = SkipBigramUserStats::default();
        // 2語: BOS→candidates[1] の skip-bigram が記録される
        stats.record_entries(&[
            Candidate::new("わたし", "私", 0.0),
            Candidate::new("は", "は", 0.0),
        ]);

        assert_eq!(stats.word_count.get("__BOS__/__BOS__\tは/は"), Some(&1));
        assert_eq!(stats.total_words, 1);
    }

    #[test]
    fn test_bos_skip_bigram_with_three_candidates() {
        let mut stats = SkipBigramUserStats::default();
        // 3語: BOS→candidates[1] と candidates[0]→candidates[2]
        stats.record_entries(&[
            Candidate::new("きょう", "今日", 0.0),
            Candidate::new("は", "は", 0.0),
            Candidate::new("いい", "良い", 0.0),
        ]);

        // BOS → は (skip-bigram)
        assert_eq!(stats.word_count.get("__BOS__/__BOS__\tは/は"), Some(&1));
        // 今日 → 良い (通常 skip-bigram)
        assert_eq!(stats.word_count.get("今日/きょう\t良い/いい"), Some(&1));
        assert_eq!(stats.total_words, 2);
    }

    #[test]
    fn test_single_candidate_no_skip_bigram() {
        let mut stats = SkipBigramUserStats::default();
        // 1語では skip-bigram は記録されない
        stats.record_entries(&[Candidate::new("ごかん", "互換", 0.0)]);
        assert_eq!(stats.total_words, 0);
    }

    #[test]
    fn test_empty_candidates() {
        let mut stats = SkipBigramUserStats::default();
        stats.record_entries(&[]);
        assert_eq!(stats.total_words, 0);
    }

    #[test]
    fn test_get_cost_empty_returns_none() {
        // 空マップでは（数字キーであっても）即 None を返す。
        let stats = SkipBigramUserStats::default();
        assert_eq!(
            stats.get_cost(stats.word("私/わたし"), stats.word("本/ほん")),
            None
        );
        assert_eq!(
            stats.get_cost(stats.word("1日/1にち"), stats.word("後/ご")),
            None
        );
    }

    #[test]
    fn test_get_cost_hit_after_record() {
        let mut stats = SkipBigramUserStats::default();
        stats.record_entries(&[
            Candidate::new("きょう", "今日", 0.0),
            Candidate::new("は", "は", 0.0),
            Candidate::new("いい", "良い", 0.0),
        ]);
        // 今日 → 良い の skip-bigram が記録されているのでコストが返る。
        assert!(
            stats
                .get_cost(stats.word("今日/きょう"), stats.word("良い/いい"))
                .is_some()
        );
        // 未登録ペアは None。
        assert_eq!(
            stats.get_cost(stats.word("今日/きょう"), stats.word("悪い/わるい")),
            None
        );
    }
}
