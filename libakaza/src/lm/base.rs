use rustc_hash::FxHashMap;

pub trait SystemBigramLM {
    fn get_default_edge_cost(&self) -> f32;
    fn get_edge_cost(&self, word_id1: i32, word_id2: i32) -> Option<f32>;
    fn as_hash_map(&self) -> FxHashMap<(i32, i32), f32>;
}

pub trait SystemUnigramLM {
    fn get_cost(&self, wordcnt: u32) -> f32;

    fn find(&self, word: &str) -> Option<(i32, f32)>;
    fn as_hash_map(&self) -> FxHashMap<String, (i32, f32)>;

    /// `prefix` で始まるすべての語。順序は不定
    fn find_by_prefix(&self, prefix: &str) -> Vec<(String, (i32, f32))> {
        let mut words = Vec::from_iter(self.as_hash_map());
        words.retain(|(word, _)| word.starts_with(prefix));
        words
    }
}

pub trait SystemSkipBigramLM {
    /// skip-bigram コストを返す（w_{i-2} と w_i のペア）。
    /// 見つからなければ None。
    fn get_skip_cost(&self, word_id1: i32, word_id2: i32) -> Option<f32>;

    /// ペアが見つからなかった場合のデフォルトコスト。
    fn get_default_skip_cost(&self) -> f32;
    /// どのペアのコストもこれより小さくならない、という値。わからなければ `None`
    fn min_skip_cost(&self) -> Option<f32> {
        None
    }
}
