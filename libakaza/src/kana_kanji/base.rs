use crate::lm::base::SystemUnigramLM;
use crate::lm::word_lookup::find_word;

/// 辞書の候補と、言語モデルでの単語 ID とコスト
#[derive(Debug, Clone, PartialEq)]
pub struct ScoredSurface {
    pub surface: String,
    /// 言語モデルにない候補は `None`
    pub word_id_and_score: Option<(i32, f32)>,
}

pub trait KanaKanjiDict {
    fn get(&self, kana: &str) -> Option<Vec<String>>;

    /// 候補を、`lm` での単語 ID とコストを付けて返す。
    fn get_scored(&self, kana: &str, lm: &dyn SystemUnigramLM) -> Vec<ScoredSurface> {
        let surfaces = self.get(kana).unwrap_or_default().into_iter();
        surfaces
            .map(|surface| ScoredSurface {
                word_id_and_score: find_word(lm, &surface, kana),
                surface,
            })
            .collect()
    }

    /// 1 つの候補の、`lm` での単語 ID とコストを返す。辞書にない候補でもよい。
    fn find_score(
        &self,
        kana: &str,
        surface: &str,
        lm: &dyn SystemUnigramLM,
    ) -> Option<(i32, f32)> {
        find_word(lm, surface, kana)
    }
}
