use std::cell::RefCell;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::cost::calc_cost;
use crate::lm::base::SystemUnigramLM;

pub struct OnMemorySystemUnigramLM {
    // word -> (word_id, cost)
    map: Rc<RefCell<FxHashMap<String, (i32, u32)>>>,
    pub total_words: u32,
    pub unique_words: u32,
}

impl OnMemorySystemUnigramLM {
    pub fn new(
        map: Rc<RefCell<FxHashMap<String, (i32, u32)>>>,
        total_words: u32,
        unique_words: u32,
    ) -> Self {
        OnMemorySystemUnigramLM {
            map,
            total_words,
            unique_words,
        }
    }

    pub fn update(&self, word: &str, cnt: u32) {
        let Some((word_id, _)) = self.find(word) else {
            // 登録されてない単語は無視。
            return;
        };

        self.map
            .borrow_mut()
            .insert(word.to_string(), (word_id, cnt));
    }

    pub fn reverse_lookup(&self, word_id: i32) -> Option<String> {
        self.map
            .borrow()
            .iter()
            .filter(|(_, (id, _))| *id == word_id)
            .map(|(key, (_, _))| key.clone())
            .next()
    }

    pub fn find_cnt(&self, word: &str) -> Option<(i32, u32)> {
        self.map.borrow().get(word).copied()
    }

    /// 借用したキーと件数を順に渡す。
    ///
    /// 保存時に全語を走査する用途で、`as_hash_map()` の一時マップや
    /// キーごとの再検索なしに済ませるためのもの。
    pub fn for_each_count<F: FnMut(&str, u32)>(&self, mut f: F) {
        for (key, (_, cnt)) in self.map.borrow().iter() {
            f(key, *cnt);
        }
    }

    /// 現在の map の内容から (total_words, unique_words) を再計算する。
    ///
    /// 学習で件数が更新されたり、コーパス中の未知語が追加されたりすると、
    /// 構築時に渡された total_words / unique_words は古くなるため、
    /// 保存時などにこちらで求め直す。
    pub fn word_stats(&self) -> (u32, u32) {
        let map = self.map.borrow();
        let total_words = map
            .values()
            .map(|(_, cnt)| u64::from(*cnt))
            .sum::<u64>()
            .min(u64::from(u32::MAX)) as u32;
        let unique_words = map.len().min(u32::MAX as usize) as u32;
        (total_words, unique_words)
    }
}

impl SystemUnigramLM for OnMemorySystemUnigramLM {
    fn get_cost(&self, wordcnt: u32) -> f32 {
        calc_cost(wordcnt, self.total_words, self.unique_words)
    }

    fn find(&self, word: &str) -> Option<(i32, f32)> {
        self.map
            .borrow()
            .get(word)
            .map(|(id, cnt)| (*id, calc_cost(*cnt, self.total_words, self.unique_words)))
    }

    fn as_hash_map(&self) -> FxHashMap<String, (i32, f32)> {
        self.map
            .borrow()
            .iter()
            .map(|(key, (id, cnt))| {
                (
                    key.to_string(),
                    (*id, calc_cost(*cnt, self.total_words, self.unique_words)),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_stats_recomputes_from_current_map() {
        // 構築時の total_words / unique_words が古い値でも、
        // 現在の map（学習後の件数・追加された語）から再計算される。
        let map = Rc::new(RefCell::new(FxHashMap::from_iter([
            ("私/わたし".to_string(), (0_i32, 3_u32)),
            ("彼/かれ".to_string(), (1_i32, 42_u32)),
        ])));
        let lm = OnMemorySystemUnigramLM::new(map, 999, 999);
        assert_eq!(lm.word_stats(), (45, 2));

        // 学習で件数が変わった場合も追随する。
        lm.update("私/わたし", 8);
        assert_eq!(lm.word_stats(), (50, 2));
    }

    #[test]
    fn for_each_count_yields_borrowed_keys_and_counts() {
        let map = Rc::new(RefCell::new(FxHashMap::from_iter([
            ("私/わたし".to_string(), (0_i32, 3_u32)),
            ("彼/かれ".to_string(), (1_i32, 42_u32)),
        ])));
        let lm = OnMemorySystemUnigramLM::new(map, 999, 999);
        let mut seen = Vec::new();
        lm.for_each_count(|key, cnt| seen.push((key.to_string(), cnt)));
        seen.sort();
        assert_eq!(
            seen,
            vec![
                ("彼/かれ".to_string(), 42_u32),
                ("私/わたし".to_string(), 3_u32),
            ]
        );
    }
}
