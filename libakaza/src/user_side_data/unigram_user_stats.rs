use rustc_hash::FxHashMap;

use crate::cost::calc_cost;
use crate::graph::candidate::Candidate;
use crate::numeric_counter::normalize_counter_key_for_user_stats;

#[derive(Default)]
pub(crate) struct UniGramUserStats {
    /// ユニーク単語数
    unique_words: u32,
    // C
    /// 総単語出現数
    total_words: u32,
    // V
    /// その単語の出現頻度。「漢字/かな」がキー。
    pub(crate) word_count: FxHashMap<String, u32>,
}

impl UniGramUserStats {
    pub(crate) fn new(
        unique_words: u32,
        total_words: u32,
        word_count: FxHashMap<String, u32>,
    ) -> UniGramUserStats {
        UniGramUserStats {
            unique_words,
            total_words,
            word_count,
        }
    }

    /**
     * ノードコストを計算する。
     */
    pub(crate) fn get_cost(&self, key: &str) -> Option<f32> {
        if let Some(count) = self.word_count.get(key) {
            return Some(calc_cost(*count, self.total_words, self.unique_words));
        }
        let normalized_key = normalize_counter_key_for_user_stats(key)?;
        let count = self.word_count.get(&normalized_key)?;
        Some(calc_cost(*count, self.total_words, self.unique_words))
    }

    /// `keys` の単語を忘れる。消したものがあれば `true` を返す
    pub(crate) fn forget(&mut self, keys: &[String]) -> bool {
        let mut found = false;
        for key in keys {
            if let Some(count) = self.word_count.remove(key) {
                self.unique_words -= 1;
                self.total_words -= count;
                found = true;
            }
        }
        found
    }

    pub(crate) fn record_entries(&mut self, candidates: &[Candidate]) {
        for candidate in candidates {
            let raw_key = candidate.key();
            let key = normalize_counter_key_for_user_stats(&raw_key).unwrap_or(raw_key);
            if let Some(i) = self.word_count.get(&key) {
                self.word_count.insert(key, i + 1);
            } else {
                self.word_count.insert(key, 1);
                self.unique_words += 1;
            }
            self.total_words += 1;
        }
    }
}
