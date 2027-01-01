use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::cost::calc_cost;
use crate::lm::base::SystemSkipBigramLM;
use crate::lm::on_memory::word_stats;

pub struct OnMemorySystemSkipBigramLM {
    // (word_id, word_id) -> 件数
    map: Rc<RefCell<FxHashMap<(i32, i32), u32>>>,
    /// 件数の合計。`update` のたびに直すので、学習中も map と一致する。
    total: Cell<u64>,
}

impl OnMemorySystemSkipBigramLM {
    pub fn new(map: Rc<RefCell<FxHashMap<(i32, i32), u32>>>) -> Self {
        let total = map.borrow().values().map(|cnt| u64::from(*cnt)).sum();
        OnMemorySystemSkipBigramLM {
            map,
            total: Cell::new(total),
        }
    }

    pub fn update(&self, word_id1: i32, word_id2: i32, cnt: u32) {
        let old = self
            .map
            .borrow_mut()
            .insert((word_id1, word_id2), cnt)
            .unwrap_or(0);
        self.total
            .set(self.total.get() - u64::from(old) + u64::from(cnt));
    }

    /// 今の map の (total_words, unique_words)。
    ///
    /// コストの計算には、学習中も保存時もこの値を使う。
    pub fn word_stats(&self) -> (u32, u32) {
        word_stats(self.total.get(), self.map.borrow().len())
    }

    pub fn get_skip_cnt(&self, word_id1: i32, word_id2: i32) -> Option<u32> {
        self.map.borrow().get(&(word_id1, word_id2)).copied()
    }

    pub fn as_hash_map(&self) -> FxHashMap<(i32, i32), f32> {
        let (total_words, unique_words) = self.word_stats();
        self.map
            .borrow()
            .iter()
            .map(|((id1, id2), cnt)| ((*id1, *id2), calc_cost(*cnt, total_words, unique_words)))
            .collect()
    }
}

impl SystemSkipBigramLM for OnMemorySystemSkipBigramLM {
    fn get_skip_cost(&self, word_id1: i32, word_id2: i32) -> Option<f32> {
        let (total_words, unique_words) = self.word_stats();
        self.map
            .borrow()
            .get(&(word_id1, word_id2))
            .map(|cnt| calc_cost(*cnt, total_words, unique_words))
    }

    fn get_default_skip_cost(&self) -> f32 {
        let (total_words, unique_words) = self.word_stats();
        calc_cost(0, total_words, unique_words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn costs_follow_updates() {
        let map = Rc::new(RefCell::new(FxHashMap::from_iter([
            ((1, 2), 3),
            ((2, 3), 7),
        ])));
        let lm = OnMemorySystemSkipBigramLM::new(map);
        assert_eq!(lm.word_stats(), (10, 2));

        // 件数を増やす
        lm.update(1, 2, 8);
        assert_eq!(lm.word_stats(), (15, 2));
        // 新しい並びが増える
        lm.update(3, 4, 5);
        assert_eq!(lm.word_stats(), (20, 3));

        assert!((lm.get_skip_cost(2, 3).unwrap() - calc_cost(7, 20, 3)).abs() < 1e-6);
        assert!((lm.as_hash_map()[&(1, 2)] - calc_cost(8, 20, 3)).abs() < 1e-6);
        assert!((lm.get_default_skip_cost() - calc_cost(0, 20, 3)).abs() < 1e-6);
    }
}
