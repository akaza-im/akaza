use anyhow::{Context, Result};
use log::info;
use rustc_hash::FxHashMap;

use crate::lm::base::SystemBigramLM;
use crate::lm::model_metadata::ModelMetadata;
use crate::lm::pair_costs::{PairCosts, PairCostsBuilder};

/// 旧形式の trie でデフォルトコストを格納しているキー
const LEGACY_DEFAULT_COST_KEY: &str = "__DEFAULT_EDGE_COST__";

/**
 * bigram 言語モデル。
 * unigram の生成のときに得られた単語IDを利用することで、圧縮している。
 * ファイル形式は `ngram_table` を参照。
 */
#[derive(Default)]
pub struct MarisaSystemBigramLMBuilder {
    costs: PairCostsBuilder,
}

impl MarisaSystemBigramLMBuilder {
    pub fn add(&mut self, word_id1: i32, word_id2: i32, score: f32) {
        self.costs.add(word_id1, word_id2, score);
    }

    pub fn set_default_edge_cost(&mut self, score: f32) -> &mut Self {
        self.costs.default_cost = Some(score);
        self
    }

    pub fn set_metadata(&mut self, metadata: ModelMetadata) -> &mut Self {
        self.costs.metadata = metadata;
        self
    }

    fn default_edge_cost(&self) -> Result<f32> {
        self.costs
            .default_cost
            .context("default edge cost is not set")
    }

    pub fn build(&mut self) -> Result<MarisaSystemBigramLM> {
        let default_edge_cost = self.default_edge_cost()?;
        Ok(MarisaSystemBigramLM {
            costs: self.costs.build(default_edge_cost)?,
            default_edge_cost,
        })
    }

    pub fn save(&mut self, ofname: &str) -> Result<()> {
        self.costs.save(self.default_edge_cost()?, ofname)
    }
}

pub struct MarisaSystemBigramLM {
    costs: PairCosts,
    default_edge_cost: f32,
}

impl MarisaSystemBigramLM {
    pub fn load(filename: &str) -> Result<MarisaSystemBigramLM> {
        info!("Loading system-bigram: {}", filename);
        let costs = PairCosts::open(filename)?;
        let default_edge_cost = costs
            .default_cost(LEGACY_DEFAULT_COST_KEY)
            .context("Cannot read default cost from bigram model")?;
        info!("Loaded {} entries from {}", costs.len(), filename);

        Ok(MarisaSystemBigramLM {
            costs,
            default_edge_cost,
        })
    }

    pub fn num_keys(&self) -> usize {
        self.costs.len()
    }

    /// bigram に (word_id1, word_id2) のエントリが含まれているか検索する。
    /// @return Some(score) if found, None otherwise.
    pub fn lookup(&self, word_id1: i32, word_id2: i32) -> Option<f32> {
        self.get_edge_cost(word_id1, word_id2)
    }

    pub fn metadata(&self) -> ModelMetadata {
        self.costs.metadata()
    }
}

impl SystemBigramLM for MarisaSystemBigramLM {
    fn get_default_edge_cost(&self) -> f32 {
        self.default_edge_cost
    }

    /**
     * edge cost を得る。
     * この ID は、unigram の trie でふられたもの。
     */
    fn get_edge_cost(&self, word_id1: i32, word_id2: i32) -> Option<f32> {
        self.costs.get(word_id1, word_id2)
    }

    fn as_hash_map(&self) -> FxHashMap<(i32, i32), f32> {
        let mut map: FxHashMap<(i32, i32), f32> = FxHashMap::default();
        self.costs.for_each(|word_id1, word_id2, cost| {
            map.insert((word_id1, word_id2), cost);
        });
        map
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lm::pair_costs::tests::save_legacy_model;
    use tempfile::NamedTempFile;

    #[test]
    fn build_and_load() -> anyhow::Result<()> {
        let mut builder = MarisaSystemBigramLMBuilder::default();
        builder.set_default_edge_cost(20_f32);
        builder.add(4649, 5963, 5.11_f32);
        let system_bigram_lm = builder.build()?;
        let got_score = system_bigram_lm.get_edge_cost(4649, 5963).unwrap();
        assert!(5.0 < got_score && got_score < 5.12);

        let map = system_bigram_lm.as_hash_map();
        assert!(map.contains_key(&(4649, 5963)));
        let g = *map.get(&(4649, 5963)).unwrap();
        assert!(5.10_f32 < g && g < 5.12_f32);

        Ok(())
    }

    #[test]
    fn save_and_load_roundtrip() -> anyhow::Result<()> {
        let mut builder = MarisaSystemBigramLMBuilder::default();
        builder.set_default_edge_cost(14.3);
        builder.add(100, 200, 3.5);
        builder.add(100, 300, 7.25);
        builder.add(500, 600, 1.0);

        let tmpfile = NamedTempFile::new()?;
        let path = tmpfile.path().to_str().unwrap().to_string();
        builder.save(&path)?;

        let lm = MarisaSystemBigramLM::load(&path)?;

        // default edge cost
        assert!((lm.get_default_edge_cost() - 14.3).abs() < 0.01);

        // lookup
        let c1 = lm.get_edge_cost(100, 200).unwrap();
        assert!(3.4 < c1 && c1 < 3.6, "got {c1}");

        let c2 = lm.get_edge_cost(100, 300).unwrap();
        assert!(7.2 < c2 && c2 < 7.3, "got {c2}");

        let c3 = lm.get_edge_cost(500, 600).unwrap();
        assert!(0.9 < c3 && c3 < 1.1, "got {c3}");

        // miss
        assert!(lm.get_edge_cost(999, 888).is_none());

        // as_hash_map
        let map = lm.as_hash_map();
        assert_eq!(map.len(), 3);
        assert!(map.contains_key(&(100, 200)));

        Ok(())
    }

    #[test]
    fn load_legacy_model() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("bigram.model");
        let path = path.to_str().unwrap();
        save_legacy_model(
            path,
            &[(100, 200, 3.5)],
            Some((LEGACY_DEFAULT_COST_KEY, 14.3)),
        );

        let lm = MarisaSystemBigramLM::load(path)?;
        assert_eq!(lm.get_default_edge_cost(), 14.3);
        assert_eq!(lm.get_edge_cost(100, 200), Some(3.5));

        // デフォルトコストがないモデルはエラー
        save_legacy_model(path, &[(100, 200, 3.5)], None);
        assert!(MarisaSystemBigramLM::load(path).is_err());
        Ok(())
    }
}
