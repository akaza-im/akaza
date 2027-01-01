use anyhow::Result;
use log::info;

use crate::lm::base::SystemSkipBigramLM;
use crate::lm::model_metadata::ModelMetadata;
use crate::lm::pair_costs::{PairCosts, PairCostsBuilder};

/// 旧形式の trie でデフォルトコストを格納しているキー
const LEGACY_DEFAULT_COST_KEY: &str = "__DEFAULT_SKIP_COST__";

/// モデルにデフォルトコストがない場合の値
const FALLBACK_DEFAULT_SKIP_COST: f32 = 10.0;

/// skip-bigram 言語モデル (w_{i-2} と w_i のペア) のビルダー。
/// ファイル形式は `ngram_table` を参照。
#[derive(Default)]
pub struct MarisaSystemSkipBigramLMBuilder {
    costs: PairCostsBuilder,
}

impl MarisaSystemSkipBigramLMBuilder {
    pub fn add(&mut self, word_id1: i32, word_id2: i32, score: f32) {
        self.costs.add(word_id1, word_id2, score);
    }

    pub fn set_default_skip_cost(&mut self, cost: f32) -> &mut Self {
        self.costs.default_cost = Some(cost);
        self
    }

    pub fn set_metadata(&mut self, metadata: ModelMetadata) -> &mut Self {
        self.costs.metadata = metadata;
        self
    }

    fn default_skip_cost(&self) -> f32 {
        self.costs
            .default_cost
            .unwrap_or(FALLBACK_DEFAULT_SKIP_COST)
    }

    pub fn build(&mut self) -> Result<MarisaSystemSkipBigramLM> {
        let default_skip_cost = self.default_skip_cost();
        Ok(MarisaSystemSkipBigramLM {
            costs: self.costs.build(default_skip_cost)?,
            default_skip_cost,
        })
    }

    pub fn save(&mut self, ofname: &str) -> Result<()> {
        self.costs.save(self.default_skip_cost(), ofname)
    }
}

pub struct MarisaSystemSkipBigramLM {
    costs: PairCosts,
    default_skip_cost: f32,
}

impl MarisaSystemSkipBigramLM {
    pub fn metadata(&self) -> ModelMetadata {
        self.costs.metadata()
    }

    pub fn load(filename: &str) -> Result<MarisaSystemSkipBigramLM> {
        info!("Loading system-skip-bigram: {}", filename);
        let costs = PairCosts::open(filename)?;
        let default_skip_cost = costs
            .default_cost(LEGACY_DEFAULT_COST_KEY)
            .unwrap_or_else(|| {
                info!(
                    "No default skip cost in model, using fallback {}",
                    FALLBACK_DEFAULT_SKIP_COST
                );
                FALLBACK_DEFAULT_SKIP_COST
            });
        info!(
            "Loaded {} entries from {} (default_skip_cost={})",
            costs.len(),
            filename,
            default_skip_cost
        );

        Ok(MarisaSystemSkipBigramLM {
            costs,
            default_skip_cost,
        })
    }
}

impl SystemSkipBigramLM for MarisaSystemSkipBigramLM {
    fn get_skip_cost(&self, word_id1: i32, word_id2: i32) -> Option<f32> {
        self.costs.get(word_id1, word_id2)
    }

    fn get_default_skip_cost(&self) -> f32 {
        self.default_skip_cost
    }

    fn min_skip_cost(&self) -> Option<f32> {
        Some(self.costs.min_cost()?.min(self.default_skip_cost))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lm::pair_costs::tests::save_legacy_model;
    use tempfile::NamedTempFile;

    #[test]
    fn build_and_lookup() -> anyhow::Result<()> {
        let mut builder = MarisaSystemSkipBigramLMBuilder::default();
        builder.add(100, 200, 3.5);
        builder.add(100, 300, 4.0);
        builder.set_default_skip_cost(10.0);
        let lm = builder.build()?;

        let cost = lm.get_skip_cost(100, 200).unwrap();
        assert!(3.4 < cost && cost < 3.6);

        let cost = lm.get_skip_cost(100, 300).unwrap();
        assert!(3.9 < cost && cost < 4.1);

        assert!(lm.get_skip_cost(999, 888).is_none());
        assert!((lm.get_default_skip_cost() - 10.0).abs() < f32::EPSILON);
        Ok(())
    }

    #[test]
    fn save_and_load_roundtrip() -> anyhow::Result<()> {
        let mut builder = MarisaSystemSkipBigramLMBuilder::default();
        builder.set_default_skip_cost(10.0);
        builder.add(100, 200, 3.5);
        builder.add(500, 600, 7.0);

        let tmpfile = NamedTempFile::new()?;
        let path = tmpfile.path().to_str().unwrap().to_string();
        builder.save(&path)?;

        let lm = MarisaSystemSkipBigramLM::load(&path)?;

        assert!((lm.get_default_skip_cost() - 10.0).abs() < 0.01);

        let c1 = lm.get_skip_cost(100, 200).unwrap();
        assert!(3.4 < c1 && c1 < 3.6, "got {c1}");

        let c2 = lm.get_skip_cost(500, 600).unwrap();
        assert!(6.9 < c2 && c2 < 7.1, "got {c2}");

        assert!(lm.get_skip_cost(999, 888).is_none());

        Ok(())
    }

    #[test]
    fn default_cost_fallback() -> anyhow::Result<()> {
        // デフォルトコスト未設定 → フォールバック値 10.0
        let mut builder = MarisaSystemSkipBigramLMBuilder::default();
        builder.add(1, 2, 5.0);
        assert_eq!(builder.build()?.get_default_skip_cost(), 10.0);

        // デフォルトコストを持たない旧形式のモデルも同じ
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("skip_bigram.model");
        let path = path.to_str().unwrap();
        save_legacy_model(path, &[(1, 2, 5.0)], None);
        let lm = MarisaSystemSkipBigramLM::load(path)?;
        assert_eq!(lm.get_default_skip_cost(), 10.0);
        assert_eq!(lm.get_skip_cost(1, 2), Some(5.0));
        Ok(())
    }
}
