use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::cost::calc_cost;
use crate::lm::base::SystemUnigramLM;
use crate::lm::on_memory::word_stats;

pub struct OnMemorySystemUnigramLM {
    // word -> (word_id, 件数)
    map: Rc<RefCell<FxHashMap<String, (i32, u32)>>>,
    /// 件数の合計。`update` のたびに直すので、学習中も map と一致する。
    total: Cell<u64>,
}

impl OnMemorySystemUnigramLM {
    pub fn new(map: Rc<RefCell<FxHashMap<String, (i32, u32)>>>) -> Self {
        let total = map.borrow().values().map(|(_, cnt)| u64::from(*cnt)).sum();
        OnMemorySystemUnigramLM {
            map,
            total: Cell::new(total),
        }
    }

    pub fn update(&self, word: &str, cnt: u32) {
        let mut map = self.map.borrow_mut();
        let Some((_, current)) = map.get_mut(word) else {
            // 登録されてない単語は無視。
            return;
        };
        self.total
            .set(self.total.get() - u64::from(*current) + u64::from(cnt));
        *current = cnt;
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

    /// 今の map の (total_words, unique_words)。
    ///
    /// コストの計算には、学習中も保存時もこの値を使う。
    pub fn word_stats(&self) -> (u32, u32) {
        word_stats(self.total.get(), self.map.borrow().len())
    }
}

impl SystemUnigramLM for OnMemorySystemUnigramLM {
    fn get_cost(&self, wordcnt: u32) -> f32 {
        let (total_words, unique_words) = self.word_stats();
        calc_cost(wordcnt, total_words, unique_words)
    }

    fn find(&self, word: &str) -> Option<(i32, f32)> {
        self.map
            .borrow()
            .get(word)
            .map(|(id, cnt)| (*id, self.get_cost(*cnt)))
    }

    fn as_hash_map(&self) -> FxHashMap<String, (i32, f32)> {
        let (total_words, unique_words) = self.word_stats();
        self.map
            .borrow()
            .iter()
            .map(|(key, (id, cnt))| {
                (
                    key.to_string(),
                    (*id, calc_cost(*cnt, total_words, unique_words)),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_stats_follow_updates() {
        let map = Rc::new(RefCell::new(FxHashMap::from_iter([
            ("私/わたし".to_string(), (0_i32, 3_u32)),
            ("彼/かれ".to_string(), (1_i32, 42_u32)),
        ])));
        let lm = OnMemorySystemUnigramLM::new(map);
        assert_eq!(lm.word_stats(), (45, 2));

        // 件数を変えると、合計と、ほかの語のコストにもすぐ反映される。
        lm.update("私/わたし", 8);
        assert_eq!(lm.word_stats(), (50, 2));
        let (word_id, cost) = lm.find("彼/かれ").unwrap();
        assert_eq!(word_id, 1);
        assert!((cost - calc_cost(42, 50, 2)).abs() < 1e-6);

        // 登録されていない語は無視する。
        lm.update("誰/だれ", 100);
        assert_eq!(lm.word_stats(), (50, 2));
    }

    #[test]
    fn total_words_saturates() {
        let map = Rc::new(RefCell::new(FxHashMap::from_iter([
            ("私/わたし".to_string(), (0_i32, u32::MAX)),
            ("彼/かれ".to_string(), (1_i32, 1_u32)),
        ])));
        let lm = OnMemorySystemUnigramLM::new(map);
        assert_eq!(lm.word_stats(), (u32::MAX, 2));
        lm.update("私/わたし", 1);
        assert_eq!(lm.word_stats(), (2, 2));
    }

    #[test]
    fn for_each_count_yields_borrowed_keys_and_counts() {
        let map = Rc::new(RefCell::new(FxHashMap::from_iter([
            ("私/わたし".to_string(), (0_i32, 3_u32)),
            ("彼/かれ".to_string(), (1_i32, 42_u32)),
        ])));
        let lm = OnMemorySystemUnigramLM::new(map);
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
