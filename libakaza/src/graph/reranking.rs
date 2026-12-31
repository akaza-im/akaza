use serde::{Deserialize, Serialize};

use super::graph_resolver::KBestPath;

/// リランキング重み。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReRankingWeights {
    // unigram_weight は 1.0 固定（基準スケール）
    /// 既知 bigram コストの重み（デフォルト 1.0）
    pub bigram_weight: f32,
    /// トークン長ペナルティの重み（デフォルト 1.0）
    pub length_weight: f32,
    /// 未知 bigram フォールバックコストの重み（デフォルト 1.0）
    pub unknown_bigram_weight: f32,
    /// skip-bigram コストの重み（デフォルト 0.0 = 無効）
    #[serde(default)]
    pub skip_bigram_weight: f32,
    /// 1語候補（BOS/EOS bigram が両方未知）の unk_bi 割引率（デフォルト 1.0 = 割引なし）
    #[serde(default = "default_single_token_unk_discount")]
    pub single_token_unk_discount: f32,
}

fn default_single_token_unk_discount() -> f32 {
    1.0
}

impl Default for ReRankingWeights {
    fn default() -> Self {
        ReRankingWeights {
            bigram_weight: 1.0,
            length_weight: 1.0,
            unknown_bigram_weight: 1.0,
            skip_bigram_weight: 0.2,
            single_token_unk_discount: 1.0,
        }
    }
}

impl ReRankingWeights {
    /// パスの rerank_cost を再計算し、スコア昇順にソートする。
    pub fn rerank(&self, paths: &mut [KBestPath]) {
        for path in paths.iter_mut() {
            path.rerank_cost = self.cost(path);
        }
        paths.sort_by(|a, b| a.rerank_cost.total_cmp(&b.rerank_cost));
    }

    pub(crate) fn cost(&self, path: &KBestPath) -> f32 {
        let unk_weight = if path.token_count == 1 && path.unknown_bigram_count == 2 {
            self.unknown_bigram_weight * self.single_token_unk_discount
        } else {
            self.unknown_bigram_weight
        };
        path.unigram_cost
            + self.bigram_weight * path.bigram_cost
            + unk_weight * path.unknown_bigram_cost
            + self.length_weight * path.token_count as f32
            + self.skip_bigram_weight * path.skip_bigram_cost
    }

    /// bigram のコストの計算式を変える前 (docs/adr/0016) のデフォルト値なら、今のデフォルト値を返す。
    ///
    /// akaza-conf で設定を保存すると、変えていない重みも config.yml に書き込まれる。
    /// 古い計算式に合わせた値がそのまま使われ続けないようにする。
    pub(crate) fn migrate_old_default(self) -> Self {
        let old_default = ReRankingWeights {
            bigram_weight: 1.0,
            length_weight: 2.0,
            unknown_bigram_weight: 1.0,
            skip_bigram_weight: 0.2,
            single_token_unk_discount: 0.5,
        };
        if self == old_default {
            Self::default()
        } else {
            self
        }
    }

    /// デフォルト重みかどうか
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_path(
        viterbi_cost: f32,
        unigram_cost: f32,
        bigram_cost: f32,
        unknown_bigram_cost: f32,
        unknown_bigram_count: u32,
        token_count: u32,
    ) -> KBestPath {
        KBestPath {
            segments: Vec::new(),
            cost: viterbi_cost,
            viterbi_cost,
            unigram_cost,
            bigram_cost,
            unknown_bigram_cost,
            unknown_bigram_count,
            token_count,
            rerank_cost: viterbi_cost,
            word_ids: Vec::new(),
            skip_bigram_cost: 0.0,
        }
    }

    #[test]
    fn test_default_weights_rerank_cost() {
        let weights = ReRankingWeights::default();
        let mut paths = vec![
            make_path(10.0, 3.0, 2.0, 5.0, 1, 3),
            make_path(8.0, 4.0, 1.0, 3.0, 1, 2),
        ];
        weights.rerank(&mut paths);

        // デフォルト重みでは rerank_cost == unigram + 1.0*bigram + 1.0*unknown + 1.0*token
        for path in &paths {
            let expected = path.unigram_cost
                + path.bigram_cost
                + path.unknown_bigram_cost
                + path.token_count as f32;
            assert!(
                (path.rerank_cost - expected).abs() < f32::EPSILON,
                "rerank_cost={} expected={}",
                path.rerank_cost,
                expected
            );
        }
    }

    #[test]
    fn test_custom_weights_change_ranking() {
        let weights = ReRankingWeights {
            bigram_weight: 0.5,
            length_weight: 0.0,
            unknown_bigram_weight: 0.1,
            skip_bigram_weight: 0.0,
            single_token_unk_discount: 1.0, // no discount
        };

        // path A: unigram=3, bigram=2, unknown=10 → 3 + 0.5*2 + 0.1*10 = 5.0
        // path B: unigram=5, bigram=1, unknown=0  → 5 + 0.5*1 + 0.1*0  = 5.5
        let mut paths = vec![
            make_path(15.0, 3.0, 2.0, 10.0, 2, 3),
            make_path(6.0, 5.0, 1.0, 0.0, 0, 2),
        ];
        weights.rerank(&mut paths);

        assert!((paths[0].rerank_cost - 5.0).abs() < f32::EPSILON);
        assert!((paths[1].rerank_cost - 5.5).abs() < f32::EPSILON);
    }

    #[test]
    fn test_length_weight() {
        let weights = ReRankingWeights {
            bigram_weight: 1.0,
            length_weight: 2.0,
            unknown_bigram_weight: 1.0,
            skip_bigram_weight: 0.0,
            single_token_unk_discount: 1.0,
        };

        // path A: unigram=3, bigram=2, unknown=1, tokens=5 → 3+2+1+2*5 = 16
        // path B: unigram=3, bigram=2, unknown=1, tokens=2 → 3+2+1+2*2 = 10
        let mut paths = vec![
            make_path(6.0, 3.0, 2.0, 1.0, 1, 5),
            make_path(6.0, 3.0, 2.0, 1.0, 1, 2),
        ];
        weights.rerank(&mut paths);

        assert!((paths[0].rerank_cost - 10.0).abs() < f32::EPSILON);
        assert!((paths[1].rerank_cost - 16.0).abs() < f32::EPSILON);
    }

    #[test]
    fn test_single_token_unk_discount_applied() {
        let weights = ReRankingWeights {
            bigram_weight: 1.0,
            length_weight: 2.0,
            unknown_bigram_weight: 1.0,
            skip_bigram_weight: 0.0,
            single_token_unk_discount: 0.5,
        };

        // 1語候補: token_count=1, unknown_bigram_count=2 → discount 適用
        // rerank = 1.0 + 1.0*0.0 + (1.0*0.5)*28.0 + 2.0*1 = 17.0
        let mut paths = vec![make_path(29.0, 1.0, 0.0, 28.0, 2, 1)];
        weights.rerank(&mut paths);
        assert!(
            (paths[0].rerank_cost - 17.0).abs() < f32::EPSILON,
            "got {}",
            paths[0].rerank_cost
        );
    }

    #[test]
    fn test_single_token_unk_discount_not_applied_to_multi_token() {
        let weights = ReRankingWeights {
            bigram_weight: 1.0,
            length_weight: 2.0,
            unknown_bigram_weight: 1.0,
            skip_bigram_weight: 0.0,
            single_token_unk_discount: 0.5,
        };

        // 2語候補: token_count=2 → discount 不適用
        // rerank = 3.0 + 1.0*2.0 + 1.0*5.0 + 2.0*2 = 14.0
        let mut paths = vec![make_path(10.0, 3.0, 2.0, 5.0, 1, 2)];
        weights.rerank(&mut paths);
        assert!(
            (paths[0].rerank_cost - 14.0).abs() < f32::EPSILON,
            "got {}",
            paths[0].rerank_cost
        );
    }

    #[test]
    fn test_single_token_discount_changes_ranking() {
        let weights = ReRankingWeights {
            length_weight: 2.0,
            single_token_unk_discount: 0.5,
            ..Default::default()
        }; // discount=0.5

        // 1語候補 (複合語): unigram=-0.25, bigram=0, unk_bi=28.67, tokens=1
        let single = make_path(28.4, -0.25, 0.0, 28.67, 2, 1);
        // 2語候補: unigram=8.33, bigram=10.0, unk_bi=0.0, tokens=2
        let multi = make_path(19.1, 8.33, 10.0, 0.0, 0, 2);

        let mut paths = vec![multi, single];
        weights.rerank(&mut paths);

        // 1語候補が1位になるはず
        assert_eq!(paths[0].token_count, 1);
    }

    #[test]
    fn test_migrate_old_default() {
        let old_default = ReRankingWeights {
            bigram_weight: 1.0,
            length_weight: 2.0,
            unknown_bigram_weight: 1.0,
            skip_bigram_weight: 0.2,
            single_token_unk_discount: 0.5,
        };
        assert!(old_default.clone().migrate_old_default().is_default());

        // ユーザーが変えた値は残す
        let customized = ReRankingWeights {
            length_weight: 2.5,
            ..old_default
        };
        assert_eq!(customized.clone().migrate_old_default(), customized);
    }

    #[test]
    fn test_is_default() {
        assert!(ReRankingWeights::default().is_default());
        assert!(
            !ReRankingWeights {
                bigram_weight: 0.5,
                length_weight: 0.0,
                unknown_bigram_weight: 1.0,
                skip_bigram_weight: 0.0,
                single_token_unk_discount: 0.5,
            }
            .is_default()
        );
    }
}
