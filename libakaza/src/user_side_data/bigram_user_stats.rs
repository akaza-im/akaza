use rustc_hash::FxHashMap;

use crate::cost::calc_cost;
use crate::graph::candidate::Candidate;
use crate::graph::word_node::{BOS_TOKEN_KEY, EOS_TOKEN_KEY};
use crate::left_context::LeftContext;
use crate::numeric_counter::normalize_counter_key_for_user_stats;
use crate::user_side_data::pair_index::{PairIndex, PairWord};

#[derive(Default)]
pub(crate) struct BiGramUserStats {
    /// ユニーク単語数
    unique_words: u32,
    // C
    /// 総単語出現数
    total_words: u32,
    // V
    /// その単語の出現頻度。「漢字/漢字」がキー。
    pub(crate) word_count: FxHashMap<String, u32>,
    /// `word_count` を番号で引くための索引
    index: PairIndex,
}

impl BiGramUserStats {
    pub(crate) fn new(
        unique_words: u32,
        total_words: u32,
        word_count: FxHashMap<String, u32>,
    ) -> BiGramUserStats {
        BiGramUserStats {
            unique_words,
            total_words,
            index: PairIndex::new(&word_count),
            word_count,
        }
    }

    /**
     * エッジコストを計算する。
     * システム言語モデルのコストよりも安くなるように調整してある。
     */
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

    /// 直前に確定した単語から先頭候補へのつながりを記録する。
    pub(crate) fn record_context(&mut self, context: &LeftContext, candidates: &[Candidate]) {
        if let (Some(prev), Some(first)) = (context.last(), candidates.first()) {
            self.record_candidates(prev, first);
        }
    }

    fn record_candidates(&mut self, word1: &Candidate, word2: &Candidate) {
        let key = |word: &Candidate| {
            let key = word.key();
            normalize_counter_key_for_user_stats(&key).unwrap_or(key)
        };
        self.record_pair(&key(word1), &key(word2));
    }

    pub(crate) fn record_entries(&mut self, candidates: &[Candidate]) {
        if candidates.is_empty() {
            return;
        }

        // BOS → 先頭候補
        let first_key = normalize_counter_key_for_user_stats(&candidates[0].key())
            .unwrap_or(candidates[0].key());
        self.record_pair(BOS_TOKEN_KEY, &first_key);

        // 隣接 bigram
        for i in 1..candidates.len() {
            let key1 = normalize_counter_key_for_user_stats(&candidates[i - 1].key())
                .unwrap_or(candidates[i - 1].key());
            let key2 = normalize_counter_key_for_user_stats(&candidates[i].key())
                .unwrap_or(candidates[i].key());
            self.record_pair(&key1, &key2);
        }

        // 末尾候補 → EOS
        let last_key = normalize_counter_key_for_user_stats(&candidates.last().unwrap().key())
            .unwrap_or(candidates.last().unwrap().key());
        self.record_pair(&last_key, EOS_TOKEN_KEY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_record_bos_eos_single_candidate() {
        let mut stats = BiGramUserStats::default();
        // 1語の確定: BOS→互換→EOS
        stats.record_entries(&[Candidate::new("ごかん", "互換", 0.0)]);

        assert_eq!(
            stats.word_count.get("__BOS__/__BOS__\t互換/ごかん"),
            Some(&1)
        );
        assert_eq!(
            stats.word_count.get("互換/ごかん\t__EOS__/__EOS__"),
            Some(&1)
        );
        assert_eq!(stats.total_words, 2); // BOS→互換, 互換→EOS
        assert_eq!(stats.unique_words, 2);
    }

    #[test]
    fn test_record_bos_eos_multi_candidates() {
        let mut stats = BiGramUserStats::default();
        // 3語の確定: BOS→今日→は→良い→EOS
        stats.record_entries(&[
            Candidate::new("きょう", "今日", 0.0),
            Candidate::new("は", "は", 0.0),
            Candidate::new("いい", "良い", 0.0),
        ]);

        // BOS→今日
        assert_eq!(
            stats.word_count.get("__BOS__/__BOS__\t今日/きょう"),
            Some(&1)
        );
        // 今日→は
        assert_eq!(stats.word_count.get("今日/きょう\tは/は"), Some(&1));
        // は→良い
        assert_eq!(stats.word_count.get("は/は\t良い/いい"), Some(&1));
        // 良い→EOS
        assert_eq!(stats.word_count.get("良い/いい\t__EOS__/__EOS__"), Some(&1));
        assert_eq!(stats.total_words, 4); // BOS→今日, 今日→は, は→良い, 良い→EOS
    }

    #[test]
    fn test_bos_bigram_accumulates() {
        let mut stats = BiGramUserStats::default();
        // 「互換」を3回確定
        for _ in 0..3 {
            stats.record_entries(&[Candidate::new("ごかん", "互換", 0.0)]);
        }

        assert_eq!(
            stats.word_count.get("__BOS__/__BOS__\t互換/ごかん"),
            Some(&3)
        );
        // コスト計算: 3回選択のコスト < 1回選択のコスト
        let cost_3 = stats
            .get_cost(stats.word("__BOS__/__BOS__"), stats.word("互換/ごかん"))
            .unwrap();
        let mut stats2 = BiGramUserStats::default();
        stats2.record_entries(&[Candidate::new("ごかん", "互換", 0.0)]);
        let cost_1 = stats2
            .get_cost(stats2.word("__BOS__/__BOS__"), stats2.word("互換/ごかん"))
            .unwrap();
        assert!(cost_3 < cost_1);
    }

    #[test]
    fn test_bos_bigram_differentiates_candidates() {
        let mut stats = BiGramUserStats::default();
        // 「互換」を5回、「五感」を2回確定
        for _ in 0..5 {
            stats.record_entries(&[Candidate::new("ごかん", "互換", 0.0)]);
        }
        for _ in 0..2 {
            stats.record_entries(&[Candidate::new("ごかん", "五感", 0.0)]);
        }

        let cost_gokan = stats
            .get_cost(stats.word("__BOS__/__BOS__"), stats.word("互換/ごかん"))
            .unwrap();
        let cost_gokan2 = stats
            .get_cost(stats.word("__BOS__/__BOS__"), stats.word("五感/ごかん"))
            .unwrap();
        // 互換(5回) のほうが五感(2回) よりコストが低い
        assert!(
            cost_gokan < cost_gokan2,
            "互換({}) should be cheaper than 五感({})",
            cost_gokan,
            cost_gokan2
        );
    }

    #[test]
    fn test_empty_candidates() {
        let mut stats = BiGramUserStats::default();
        stats.record_entries(&[]);
        assert_eq!(stats.total_words, 0);
        assert_eq!(stats.unique_words, 0);
    }

    #[test]
    fn test_adjacent_bigram_still_works() {
        let mut stats = BiGramUserStats::default();
        stats.record_entries(&[
            Candidate::new("わたし", "私", 0.0),
            Candidate::new("は", "は", 0.0),
        ]);

        // 従来の隣接 bigram も記録されている
        assert_eq!(stats.word_count.get("私/わたし\tは/は"), Some(&1));
        // BOS/EOS も記録されている
        assert_eq!(stats.word_count.get("__BOS__/__BOS__\t私/わたし"), Some(&1));
        assert_eq!(stats.word_count.get("は/は\t__EOS__/__EOS__"), Some(&1));
    }
}
