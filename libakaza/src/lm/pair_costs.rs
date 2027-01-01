use std::cell::RefCell;

use anyhow::Result;
use log::warn;
use rsmarisa::{Agent, Trie};

use crate::atomic_file::replace_file;
use crate::lm::model_metadata::{ModelMetadata, read_metadata_from_trie};
use crate::lm::ngram_table::{NgramTable, NgramTableBuilder};
use crate::lm::score_file::Scores;

/// bigram / skip-bigram に共通の、単語ペアのコスト表。
pub(crate) enum PairCosts {
    Table(NgramTable),
    /// v2026.1219.0 以前のモデル
    LegacyTrie(LegacyTrie),
}

impl PairCosts {
    /// モデルファイルを開く。形式は中身から判定する。
    pub(crate) fn open(path: &str) -> Result<PairCosts> {
        if NgramTable::is_ngram_table(path)? {
            Ok(PairCosts::Table(NgramTable::open(path)?))
        } else {
            Ok(PairCosts::LegacyTrie(LegacyTrie::open(path)?))
        }
    }

    pub(crate) fn get(&self, word_id1: i32, word_id2: i32) -> Option<f32> {
        match self {
            PairCosts::Table(table) => table.get(word_id1, word_id2),
            PairCosts::LegacyTrie(trie) => trie.get(word_id1, word_id2),
        }
    }

    /// 表にないペアのコスト。`legacy_key` は旧形式の trie でコストを格納しているキー。
    pub(crate) fn default_cost(&self, legacy_key: &str) -> Option<f32> {
        match self {
            PairCosts::Table(table) => Some(table.default_cost()),
            PairCosts::LegacyTrie(trie) => trie.default_cost(legacy_key),
        }
    }

    /// 表にあるコストの下限。旧形式では、全件を調べないとわからないので `None`
    pub(crate) fn min_cost(&self) -> Option<f32> {
        match self {
            PairCosts::Table(table) => Some(table.min_cost()),
            PairCosts::LegacyTrie(_) => None,
        }
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            PairCosts::Table(table) => table.len(),
            PairCosts::LegacyTrie(trie) => trie.trie.num_keys(),
        }
    }

    pub(crate) fn metadata(&self) -> ModelMetadata {
        match self {
            PairCosts::Table(table) => table.metadata(),
            PairCosts::LegacyTrie(trie) => read_metadata_from_trie(&trie.trie),
        }
    }

    pub(crate) fn for_each(&self, mut f: impl FnMut(i32, i32, f32)) {
        match self {
            PairCosts::Table(table) => table.iter().for_each(|(id1, id2, cost)| f(id1, id2, cost)),
            PairCosts::LegacyTrie(trie) => trie.for_each(f),
        }
    }
}

/// bigram / skip-bigram のビルダーに共通の処理。
#[derive(Default)]
pub(crate) struct PairCostsBuilder {
    table: NgramTableBuilder,
    pub(crate) default_cost: Option<f32>,
    pub(crate) metadata: ModelMetadata,
}

impl PairCostsBuilder {
    pub(crate) fn add(&mut self, word_id1: i32, word_id2: i32, cost: f32) {
        self.table.add(word_id1, word_id2, cost);
    }

    pub(crate) fn build(&self, default_cost: f32) -> Result<PairCosts> {
        let bytes = self.table.build(default_cost, &self.metadata)?;
        Ok(PairCosts::Table(NgramTable::from_bytes(bytes)?))
    }

    pub(crate) fn save(&self, default_cost: f32, path: &str) -> Result<()> {
        let bytes = self.table.build(default_cost, &self.metadata)?;
        replace_file(path, |tmp_path| std::fs::write(tmp_path, bytes))
    }
}

/// 旧形式: `[3B word_id1][3B word_id2]` をキーとする marisa-trie と、
/// key_id 順のスコア (`<モデル>.scores`)。読み込みだけに対応する。
pub(crate) struct LegacyTrie {
    trie: Trie,
    scores: Scores,
    /// 検索用 Agent の再利用（毎回のアロケーションを避ける）
    agent: RefCell<Agent>,
}

impl LegacyTrie {
    fn open(path: &str) -> Result<LegacyTrie> {
        let mut trie = Trie::new();
        trie.mmap(path)?;
        trie.validate()?;
        Ok(LegacyTrie {
            trie,
            scores: Scores::mmap(&format!("{path}.scores"))?,
            agent: RefCell::new(Agent::new()),
        })
    }

    fn get(&self, word_id1: i32, word_id2: i32) -> Option<f32> {
        let [a0, a1, a2, _] = word_id1.to_le_bytes();
        let [b0, b1, b2, _] = word_id2.to_le_bytes();
        let key = [a0, a1, a2, b0, b1, b2];

        let mut agent = self.agent.borrow_mut();
        agent.set_query_bytes(&key);
        if !self.trie.lookup(&mut agent) {
            return None;
        }
        let key_id = agent.key().id();
        let score = self.scores.get(key_id);
        if score.is_none() {
            warn!(
                "key_id {} out of bounds (scores len={})",
                key_id,
                self.scores.len()
            );
        }
        score.map(|score| score.to_f32())
    }

    fn default_cost(&self, key: &str) -> Option<f32> {
        let mut agent = Agent::new();
        agent.set_query_str(key);
        if !self.trie.predictive_search(&mut agent) {
            return None;
        }
        let (_, cost) = std::str::from_utf8(agent.key().as_bytes())
            .ok()?
            .split_once('\t')?;
        cost.parse().ok()
    }

    fn for_each(&self, mut f: impl FnMut(i32, i32, f32)) {
        let mut agent = Agent::new();
        agent.set_query_str("");
        while self.trie.predictive_search(&mut agent) {
            if let &[a0, a1, a2, b0, b1, b2] = agent.key().as_bytes()
                && let Some(score) = self.scores.get(agent.key().id())
            {
                f(
                    i32::from_le_bytes([a0, a1, a2, 0]),
                    i32::from_le_bytes([b0, b1, b2, 0]),
                    score.to_f32(),
                );
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use half::f16;
    use rsmarisa::Keyset;

    use super::*;

    /// 旧形式のモデルを書き出す
    pub(crate) fn save_legacy_model(
        path: &str,
        entries: &[(i32, i32, f32)],
        default_cost: Option<(&str, f32)>,
    ) {
        let key = |id1: i32, id2: i32| [&id1.to_le_bytes()[..3], &id2.to_le_bytes()[..3]].concat();
        let mut keyset = Keyset::new();
        for &(id1, id2, _) in entries {
            keyset.push_back_bytes(&key(id1, id2), 1.0).unwrap();
        }
        if let Some((name, cost)) = default_cost {
            keyset.push_back_str(&format!("{name}\t{cost}")).unwrap();
        }
        keyset
            .push_back_str("__AKAZA_DATA_VERSION__\t1.2.3")
            .unwrap();
        let mut trie = Trie::new();
        trie.build(&mut keyset, 0);
        trie.save(path).unwrap();

        let mut scores = vec![f16::ZERO; trie.num_keys()];
        for &(id1, id2, cost) in entries {
            let mut agent = Agent::new();
            let key = key(id1, id2);
            agent.set_query_bytes(&key);
            assert!(trie.lookup(&mut agent));
            scores[agent.key().id()] = f16::from_f32(cost);
        }
        let mut bytes = (scores.len() as u32).to_le_bytes().to_vec();
        bytes.extend(scores.iter().flat_map(|score| score.to_le_bytes()));
        std::fs::write(format!("{path}.scores"), bytes).unwrap();
    }

    #[test]
    fn opens_legacy_model() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("bigram.model");
        let path = path.to_str().unwrap();
        save_legacy_model(path, &[(1, 2, 3.5), (1, 300, 7.25)], Some(("__D__", 14.5)));

        let costs = PairCosts::open(path)?;
        assert!(matches!(costs, PairCosts::LegacyTrie(_)));
        assert_eq!(costs.get(1, 2), Some(3.5));
        assert_eq!(costs.get(1, 300), Some(7.25));
        assert_eq!(costs.get(2, 1), None);
        assert_eq!(costs.default_cost("__D__"), Some(14.5));
        assert_eq!(costs.default_cost("__X__"), None);
        assert_eq!(
            costs.metadata().akaza_data_version.as_deref(),
            Some("1.2.3")
        );
        let mut entries = Vec::new();
        costs.for_each(|id1, id2, cost| entries.push((id1, id2, cost)));
        entries.sort_by_key(|e| (e.0, e.1));
        assert_eq!(entries, [(1, 2, 3.5), (1, 300, 7.25)]);
        Ok(())
    }

    #[test]
    fn open_rejects_unknown_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("bigram.model");
        std::fs::write(&path, "not a model")?;
        assert!(PairCosts::open(path.to_str().unwrap()).is_err());
        Ok(())
    }
}
