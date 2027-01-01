pub mod on_memory_system_bigram_lm;
pub mod on_memory_system_skip_bigram_lm;
pub mod on_memory_system_unigram_lm;

/// コストの計算に使う (total_words, unique_words)。u32 に収まらない分は u32::MAX にする。
fn word_stats(total: u64, unique: usize) -> (u32, u32) {
    (
        total.try_into().unwrap_or(u32::MAX),
        unique.try_into().unwrap_or(u32::MAX),
    )
}
