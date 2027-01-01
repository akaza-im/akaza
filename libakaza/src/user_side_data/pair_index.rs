use rustc_hash::FxHashMap;

use crate::numeric_counter::normalize_counter_key_for_user_stats;

/// 学習した単語ペアを番号で引くための索引。
///
/// ビタビは、前後の単語のすべての組み合わせについて学習データを引く。組み合わせごとに文字列の
/// キーを作ると変換時間の大半を占めるので、単語ごとに 1 回だけ番号を引いておき
/// ([`PairIndex::word`])、組み合わせは番号で引く ([`PairIndex::count`])。
#[derive(Default)]
pub(crate) struct PairIndex {
    word_ids: FxHashMap<String, u32>,
    counts: FxHashMap<(u32, u32), u32>,
}

/// 索引での単語の番号。学習データに現れない単語は `None`
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PairWord {
    id: Option<u32>,
    /// 数字を `<NUM>` に正規化したキーの番号。正規化しても変わらない単語では `id` と同じ
    normalized_id: Option<u32>,
    is_normalized: bool,
}

impl PairWord {
    /// 学習データに現れるか
    pub(crate) fn is_known(&self) -> bool {
        self.id.is_some() || self.normalized_id.is_some()
    }
}

impl PairIndex {
    /// `単語1\t単語2` をキーとする出現回数から作る。
    pub(crate) fn new(word_count: &FxHashMap<String, u32>) -> Self {
        let mut index = Self::default();
        for (key, count) in word_count {
            index.set(key, *count);
        }
        index
    }

    pub(crate) fn set(&mut self, key: &str, count: u32) {
        let Some((word1, word2)) = key.split_once('\t') else {
            return;
        };
        let pair = (self.intern(word1), self.intern(word2));
        self.counts.insert(pair, count);
    }

    /// どちらかの単語が `words` に含まれるペアを、`word_count` と索引の両方から消す。
    ///
    /// 消したペアの種類の数と、出現回数の合計を返す。
    pub(crate) fn remove_pairs_of(
        &mut self,
        words: &[String],
        word_count: &mut FxHashMap<String, u32>,
    ) -> (u32, u32) {
        let ids: Vec<u32> = words
            .iter()
            .filter_map(|word| self.word_ids.get(word).copied())
            .collect();
        self.counts
            .retain(|(word1, word2), _| !ids.contains(word1) && !ids.contains(word2));

        let mut removed = (0, 0);
        word_count.retain(|key, count| {
            let found = key
                .split('\t')
                .any(|word| words.iter().any(|it| it == word));
            if found {
                removed.0 += 1;
                removed.1 += *count;
            }
            !found
        });
        removed
    }

    fn intern(&mut self, word: &str) -> u32 {
        if let Some(id) = self.word_ids.get(word) {
            return *id;
        }
        let id = self.word_ids.len() as u32;
        self.word_ids.insert(word.to_string(), id);
        id
    }

    /// `表記/読み` 形式のキーに対応する番号を引く。
    pub(crate) fn word(&self, key: &str) -> PairWord {
        if self.word_ids.is_empty() {
            return PairWord::default();
        }
        let id = self.word_ids.get(key).copied();
        match normalize_counter_key_for_user_stats(key) {
            Some(normalized) if normalized != key => PairWord {
                id,
                normalized_id: self.word_ids.get(&normalized).copied(),
                is_normalized: true,
            },
            _ => PairWord {
                id,
                normalized_id: id,
                is_normalized: false,
            },
        }
    }

    /// ペアの出現回数。そのままのキーで見つからなければ、数字を正規化したキーで引く。
    #[inline]
    pub(crate) fn count(&self, word1: PairWord, word2: PairWord) -> Option<u32> {
        let find = |id1: Option<u32>, id2: Option<u32>| self.counts.get(&(id1?, id2?)).copied();
        find(word1.id, word2.id).or_else(|| {
            if !word1.is_normalized && !word2.is_normalized {
                return None;
            }
            find(word1.normalized_id, word2.normalized_id)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_by_word_id() {
        let mut index = PairIndex::new(&FxHashMap::from_iter([
            ("私/わたし\tは/は".to_string(), 2),
            ("<NUM>台/<NUM>だい\tの/の".to_string(), 3),
        ]));
        let count =
            |index: &PairIndex, word1, word2| index.count(index.word(word1), index.word(word2));

        assert_eq!(count(&index, "私/わたし", "は/は"), Some(2));
        assert_eq!(count(&index, "は/は", "私/わたし"), None);
        assert_eq!(count(&index, "僕/ぼく", "は/は"), None);
        // 数字は正規化したキーでも引く。そのままのキーで見つかれば、そちらを優先する
        assert_eq!(count(&index, "5台/5だい", "の/の"), Some(3));
        index.set("5台/5だい\tの/の", 1);
        assert_eq!(count(&index, "5台/5だい", "の/の"), Some(1));
        assert_eq!(count(&index, "6台/6だい", "の/の"), Some(3));
    }
}
