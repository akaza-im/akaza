use std::fmt::{Debug, Formatter};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use log::{error, info};

use crate::config::{DictConfig, DictEncoding, DictType, DictUsage, EngineConfig};
use crate::dict::cache_process::CacheProcess;
use crate::dict::lexicon::Lexicon;
use crate::dict::system_dicts::{DictSources, SystemDicts};
use crate::engine::base::HenkanEngine;
use crate::graph::candidate::Candidate;
use crate::graph::graph_builder::GraphBuilder;
use crate::graph::graph_resolver::{GraphResolver, KBestPath};
use crate::graph::lattice_graph::LatticeGraph;
use crate::graph::reranking::ReRankingWeights;
use crate::graph::segmenter::Segmenter;
use crate::kana_kanji::base::KanaKanjiDict;
use crate::left_context::LeftContext;
use crate::lm::base::{SystemBigramLM, SystemSkipBigramLM, SystemUnigramLM};
use crate::lm::system_bigram::MarisaSystemBigramLM;
use crate::lm::system_skip_bigram::MarisaSystemSkipBigramLM;
use crate::lm::system_unigram_lm::MarisaSystemUnigramLM;
use crate::user_side_data::user_data::UserData;

/// バイグラムのビタビベースかな漢字変換エンジンです。
/// 単語バイグラムを採用しています。
pub struct BigramWordViterbiEngine<U: SystemUnigramLM, B: SystemBigramLM, KD: KanaKanjiDict> {
    graph_builder: GraphBuilder<U, B, KD>,
    pub segmenter: Segmenter,
    pub graph_resolver: GraphResolver,
    pub user_data: Arc<Mutex<UserData>>,
    reranking_weights: ReRankingWeights,
    skip_bigram_lm: Option<Rc<MarisaSystemSkipBigramLM>>,
    /// convert() で評価する k-best パス数（config 由来）
    convert_k: usize,
}

impl<U: SystemUnigramLM, B: SystemBigramLM, KD: KanaKanjiDict> Debug
    for BigramWordViterbiEngine<U, B, KD>
{
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_fmt(format_args!("BigramWordViterbiEngine"))
    }
}

impl<U: SystemUnigramLM, B: SystemBigramLM, KD: KanaKanjiDict> HenkanEngine
    for BigramWordViterbiEngine<U, B, KD>
{
    fn learn(&mut self, candidates: &[Candidate]) {
        self.learn_with_context(candidates, &LeftContext::default());
    }

    fn learn_with_context(&mut self, candidates: &[Candidate], context: &LeftContext) {
        match self.user_data.lock() {
            Ok(mut user_data) => user_data.record_entries_with_context(candidates, context),
            Err(e) => error!("learn: failed to lock user_data: {}", e),
        }
    }

    fn forget(&mut self, word: &Candidate) -> bool {
        match self.user_data.lock() {
            Ok(mut user_data) => user_data.forget(word),
            Err(e) => {
                error!("forget: failed to lock user_data: {}", e);
                false
            }
        }
    }

    fn learn_phrase(&mut self, words: &[Candidate]) {
        match self.user_data.lock() {
            Ok(mut user_data) => user_data.record_phrase(words),
            Err(e) => error!("learn_phrase: failed to lock user_data: {}", e),
        }
    }

    fn predict(&self, prefixes: &[String], limit: usize) -> Vec<Vec<Candidate>> {
        match self.user_data.lock() {
            Ok(user_data) => user_data.predict(prefixes, limit),
            Err(e) => {
                error!("predict: failed to lock user_data: {}", e);
                vec![]
            }
        }
    }

    fn forget_phrase(&mut self, words: &[Candidate]) -> bool {
        match self.user_data.lock() {
            Ok(mut user_data) => user_data.forget_phrase(words),
            Err(e) => {
                error!("forget_phrase: failed to lock user_data: {}", e);
                false
            }
        }
    }

    fn convert(
        &self,
        yomi: &str,
        force_ranges: Option<&[Range<usize>]>,
    ) -> Result<Vec<Vec<Candidate>>> {
        // リランキングを適用するため、k-best で複数パスを取得してリランキング
        // k は config 由来（convert_k）。大きいほど候補は増えるが遅くなる
        let paths = self.convert_k_best(yomi, force_ranges, self.convert_k)?;
        if let Some(best_path) = paths.first() {
            Ok(best_path.segments.clone())
        } else {
            Ok(vec![])
        }
    }

    fn convert_k_best(
        &self,
        yomi: &str,
        force_ranges: Option<&[Range<usize>]>,
        k: usize,
    ) -> Result<Vec<KBestPath>> {
        self.convert_k_best_with_context(yomi, force_ranges, k, &LeftContext::default())
    }

    fn convert_k_best_with_context(
        &self,
        yomi: &str,
        force_ranges: Option<&[Range<usize>]>,
        k: usize,
        context: &LeftContext,
    ) -> Result<Vec<KBestPath>> {
        let segmentation_result = self.segmenter.build(yomi, force_ranges);
        let lattice =
            self.graph_builder
                .construct_with_context(yomi, &segmentation_result, context);
        let mut paths = self.graph_resolver.resolve_k_best(&lattice, k)?;
        // skip-bigram コストは Viterbi DP 内で計算済み（GraphResolver 経由）
        self.reranking_weights.rerank(&mut paths);
        Ok(paths)
    }
}

impl<U: SystemUnigramLM, B: SystemBigramLM, KD: KanaKanjiDict> BigramWordViterbiEngine<U, B, KD> {
    pub fn resolve(&self, lattice: &LatticeGraph<U, B>) -> Result<Vec<Vec<Candidate>>> {
        self.graph_resolver.resolve(lattice)
    }

    pub fn to_lattice(
        &self,
        yomi: &str,
        force_ranges: Option<&[Range<usize>]>,
    ) -> Result<LatticeGraph<U, B>> {
        let segmentation_result = &self.segmenter.build(yomi, force_ranges);
        let lattice = self.graph_builder.construct(yomi, segmentation_result);
        Ok(lattice)
    }
}

pub struct BigramWordViterbiEngineBuilder {
    user_data: Option<Arc<Mutex<UserData>>>,
    config: EngineConfig,
}

impl BigramWordViterbiEngineBuilder {
    pub fn new(config: EngineConfig) -> BigramWordViterbiEngineBuilder {
        BigramWordViterbiEngineBuilder {
            user_data: None,
            config,
        }
    }

    pub fn user_data(&mut self, user_data: Arc<Mutex<UserData>>) -> &mut Self {
        self.user_data = Some(user_data);
        self
    }

    pub fn build(
        &self,
    ) -> Result<BigramWordViterbiEngine<MarisaSystemUnigramLM, MarisaSystemBigramLM, Lexicon>> {
        let model_name = self.config.model.clone();

        let t = std::time::Instant::now();
        let unigram_model = Self::try_load(&model_name, "unigram.model")?;
        let system_unigram_lm = MarisaSystemUnigramLM::load(&unigram_model)?;
        info!("[startup] unigram.model loaded in {:?}", t.elapsed());

        let t = std::time::Instant::now();
        let system_bigram_lm =
            MarisaSystemBigramLM::load(Self::try_load(&model_name, "bigram.model")?.as_str())?;
        info!("[startup] bigram.model loaded in {:?}", t.elapsed());

        let t = std::time::Instant::now();
        let skip_bigram_path = Self::try_load(&model_name, "skip_bigram.model")?;
        let skip_bigram_lm = match MarisaSystemSkipBigramLM::load(&skip_bigram_path) {
            Ok(lm) => {
                info!("Loaded skip-bigram model: {}", skip_bigram_path);
                Some(Rc::new(lm))
            }
            Err(_) if !Path::new(&skip_bigram_path).exists() => {
                info!(
                    "Skip-bigram model not found (optional): {}",
                    skip_bigram_path
                );
                None
            }
            // なくても変換はできるので、精度が落ちることを知らせて続ける。
            // ibus-akaza は既定で error だけを記録するので、warn では気づけない
            Err(err) => {
                error!("Cannot load skip-bigram model. Continue without it: {err:?}");
                None
            }
        };
        info!("[startup] skip_bigram.model loaded in {:?}", t.elapsed());

        let user_data = if let Some(d) = &self.user_data {
            d.clone()
        } else {
            Arc::new(Mutex::new(UserData::default()))
        };

        let t = std::time::Instant::now();
        let sources = self.dict_sources()?;
        let dicts = if self.config.dict_cache {
            SystemDicts::load(&sources)?
        } else {
            SystemDicts::build_in_memory(&sources)?
        };
        info!("[startup] dictionaries ready in {:?}", t.elapsed());

        let segmenter = Segmenter::new(vec![
            Arc::new(Mutex::new(dicts.normal.clone())),
            Arc::new(Mutex::new(dicts.single_term.clone())),
            user_data.lock().unwrap().kana_trie.clone(),
        ]);

        let graph_builder: GraphBuilder<MarisaSystemUnigramLM, MarisaSystemBigramLM, Lexicon> =
            GraphBuilder::new(
                dicts.normal,
                dicts.single_term,
                user_data.clone(),
                Rc::new(system_unigram_lm),
                Rc::new(system_bigram_lm),
            );

        let reranking_weights = self.config.reranking_weights.clone();

        let graph_resolver = GraphResolver::new(
            skip_bigram_lm
                .clone()
                .map(|lm| lm as Rc<dyn SystemSkipBigramLM>),
            reranking_weights.skip_bigram_weight,
        );

        Ok(BigramWordViterbiEngine {
            graph_builder,
            segmenter,
            graph_resolver,
            user_data,
            reranking_weights,
            skip_bigram_lm,
            convert_k: self.config.convert_k,
        })
    }

    /// 辞書キャッシュが古ければ、子プロセスで作り直し始める。終わるのを待たない。
    ///
    /// 終わったあとに [`Self::build`] を呼ぶと、待たずに読み込める。待つ必要がなければ
    /// `None` を返す。
    pub fn start_cache_build(&self) -> Result<Option<CacheProcess>> {
        if !self.config.dict_cache {
            return Ok(None);
        }
        SystemDicts::start_cache_build(&self.dict_sources()?)
    }

    fn dict_sources(&self) -> Result<DictSources> {
        let dicts_for = |usage: DictUsage| -> Vec<DictConfig> {
            let dicts = self.config.dicts.iter();
            dicts.filter(|it| it.usage == usage).cloned().collect()
        };
        let mut normal = dicts_for(DictUsage::Normal);
        normal.push(DictConfig {
            path: Self::try_load(&self.config.model, "SKK-JISYO.akaza")?,
            dict_type: DictType::SKK,
            encoding: DictEncoding::Utf8,
            usage: DictUsage::Normal,
        });
        Ok(DictSources {
            normal,
            single_term: dicts_for(DictUsage::SingleTerm),
            unigram_model: Self::try_load(&self.config.model, "unigram.model")?,
        })
    }

    fn try_load(model_dir: &str, name: &str) -> Result<String> {
        let path = Path::new(model_dir).join(name);
        Ok(path.to_string_lossy().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::graph_builder::GraphBuilder;
    use crate::graph::graph_resolver::GraphResolver;
    use crate::graph::segmenter::Segmenter;
    use crate::graph::word_node::WordNode;
    use crate::kana_kanji::hashmap_vec::HashmapVecKanaKanjiDict;
    use crate::kana_trie::cedarwood_kana_trie::CedarwoodKanaTrie;
    use crate::lm::base::SystemUnigramLM;
    use crate::lm::system_bigram::MarisaSystemBigramLMBuilder;
    use crate::lm::system_unigram_lm::MarisaSystemUnigramLMBuilder;
    use std::collections::HashMap;

    /// convert メソッドでリランキングが適用されることを確認
    #[test]
    fn test_convert_applies_reranking() -> anyhow::Result<()> {
        // リランキングによって順位が逆転するケースを設定
        // "このもでる" → Viterbi では "この/も/出る" が選ばれるが (3トークン)、
        // リランキングでは length_weight により "この/モデル" が選ばれる (2トークン)
        let dict = HashMap::from([
            ("この".to_string(), vec!["この".to_string()]),
            ("も".to_string(), vec!["も".to_string()]),
            ("でる".to_string(), vec!["出る".to_string()]),
            ("もでる".to_string(), vec!["モデル".to_string()]),
        ]);

        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.add("この/この", 1.0);
        unigram_builder.add("も/も", 0.5);
        unigram_builder.add("出る/でる", 1.0);
        unigram_builder.add("モデル/もでる", 1.5);
        unigram_builder.set_total_words(1000);
        unigram_builder.set_unique_words(100);
        let system_unigram_lm = unigram_builder.build()?;

        let unigram_map = system_unigram_lm.as_hash_map();
        let kono_id = unigram_map.get("この/この").unwrap().0;
        let mo_id = unigram_map.get("も/も").unwrap().0;
        let deru_id = unigram_map.get("出る/でる").unwrap().0;
        let model_id = unigram_map.get("モデル/もでる").unwrap().0;

        let mut bigram_builder = MarisaSystemBigramLMBuilder::default();
        bigram_builder.set_default_edge_cost(5.0);
        // "この→も→出る" のバイグラムコスト (Viterbi で選ばれるように低く設定)
        bigram_builder.add(kono_id, mo_id, 1.0);
        bigram_builder.add(mo_id, deru_id, 1.0);
        // "この→モデル" のバイグラムコスト
        bigram_builder.add(kono_id, model_id, 2.0);
        let system_bigram_lm = bigram_builder.build()?;

        // エンジンを構築
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(dict),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(system_unigram_lm),
            Rc::new(system_bigram_lm),
        );

        let kana_trie = CedarwoodKanaTrie::build(vec![
            "この".to_string(),
            "も".to_string(),
            "でる".to_string(),
            "もでる".to_string(),
        ]);

        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph_resolver = GraphResolver::default();

        let engine = BigramWordViterbiEngine {
            graph_builder,
            segmenter,
            graph_resolver,
            user_data: Arc::new(Mutex::new(UserData::default())),
            reranking_weights: ReRankingWeights::default(),
            skip_bigram_lm: None,
            convert_k: 10,
        };

        // convert を呼び出し（リランキング適用済み）
        let result = engine.convert("このもでる", None)?;

        // リランキングにより "この/モデル" が選ばれることを確認
        let text: Vec<String> = result
            .iter()
            .filter_map(|segment| segment.first().map(|c| c.surface.clone()))
            .collect();

        assert_eq!(text.join("/"), "この/モデル");

        Ok(())
    }

    /// 「の」のあとでは「汽車」、「新聞 の」のあとでは skip-bigram により「記者」になるエンジン
    fn engine_for_context() -> Result<
        BigramWordViterbiEngine<impl SystemUnigramLM, impl SystemBigramLM, HashmapVecKanaKanjiDict>,
    > {
        struct SkipBigram {
            pair: (i32, i32),
        }
        impl SystemSkipBigramLM for SkipBigram {
            fn get_skip_cost(&self, word_id1: i32, word_id2: i32) -> Option<f32> {
                ((word_id1, word_id2) == self.pair).then_some(0.0)
            }
            fn get_default_skip_cost(&self) -> f32 {
                5.0
            }
        }

        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.add("新聞/しんぶん", 1.0);
        unigram_builder.add("の/の", 1.0);
        unigram_builder.add("記者/きしゃ", 1.0);
        unigram_builder.add("汽車/きしゃ", 2.0);
        unigram_builder.set_total_words(1000);
        unigram_builder.set_unique_words(100);
        let unigram_lm = unigram_builder.build()?;
        let ids = unigram_lm.as_hash_map();
        let id = |key: &str| ids[key].0;

        let mut bigram_builder = MarisaSystemBigramLMBuilder::default();
        bigram_builder.set_default_edge_cost(5.0);
        bigram_builder.add(id("の/の"), id("汽車/きしゃ"), 1.0);
        let skip_bigram = SkipBigram {
            pair: (id("新聞/しんぶん"), id("記者/きしゃ")),
        };

        let user_data = Arc::new(Mutex::new(UserData::default()));
        let dict = HashMap::from([(
            "きしゃ".to_string(),
            vec!["記者".to_string(), "汽車".to_string()],
        )]);
        let kana_trie = CedarwoodKanaTrie::build(vec!["きしゃ".to_string()]);
        Ok(BigramWordViterbiEngine {
            graph_builder: GraphBuilder::new(
                HashmapVecKanaKanjiDict::new(dict),
                HashmapVecKanaKanjiDict::new(HashMap::new()),
                user_data.clone(),
                Rc::new(unigram_lm),
                Rc::new(bigram_builder.build()?),
            ),
            segmenter: Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]),
            graph_resolver: GraphResolver::new(Some(Rc::new(skip_bigram)), 1.0),
            user_data,
            reranking_weights: ReRankingWeights {
                skip_bigram_weight: 1.0,
                ..Default::default()
            },
            skip_bigram_lm: None,
            convert_k: 5,
        })
    }

    fn context(words: &[(&str, &str)]) -> LeftContext {
        let words: Vec<_> = words
            .iter()
            .map(|(surface, yomi)| Candidate::new(yomi, surface, 0.0))
            .collect();
        LeftContext::new(&words)
    }

    fn first_surface(engine: &impl HenkanEngine, context: &LeftContext) -> Result<String> {
        let paths = engine.convert_k_best_with_context("きしゃ", None, 5, context)?;
        Ok(paths[0].segments[0][0].surface.clone())
    }

    #[test]
    fn test_convert_with_context() -> Result<()> {
        let engine = engine_for_context()?;
        assert_eq!(first_surface(&engine, &LeftContext::default())?, "記者");
        // 直前の単語からの bigram
        assert_eq!(first_surface(&engine, &context(&[("の", "の")]))?, "汽車");
        // さらに 1 つ前の単語からの skip-bigram
        let newspaper = context(&[("新聞", "しんぶん"), ("の", "の")]);
        assert_eq!(first_surface(&engine, &newspaper)?, "記者");
        // 言語モデルにない単語のあとは、文頭と同じ
        assert_eq!(
            first_surface(&engine, &context(&[("赤座", "あかざ")]))?,
            "記者"
        );
        Ok(())
    }

    /// 文脈つきで選び直した結果は、同じ文脈で次から使われる
    #[test]
    fn test_learn_with_context() -> Result<()> {
        let mut engine = engine_for_context()?;
        let after_no = context(&[("の", "の")]);
        assert_eq!(first_surface(&engine, &after_no)?, "汽車");
        engine.learn_with_context(&[Candidate::new("きしゃ", "記者", 0.0)], &after_no);
        assert_eq!(first_surface(&engine, &after_no)?, "記者");

        let user_data = engine.user_data.lock().unwrap();
        let node = |surface: &str, yomi: &str| WordNode::new(0, surface, yomi, None, false);
        let kisha = node("記者", "きしゃ");
        assert!(
            user_data
                .get_bigram_cost(&node("の", "の"), &kisha)
                .is_some()
        );
        // 文頭からのつながりも、これまでどおり覚える
        assert!(
            user_data
                .get_bigram_cost(&WordNode::create_bos(), &kisha)
                .is_some()
        );
        Ok(())
    }

    /// resolve メソッドは Viterbi の結果のみを返すことを確認
    #[test]
    fn test_resolve_returns_viterbi_result() -> anyhow::Result<()> {
        // resolve は低レベル API として Viterbi の結果のみを返す
        let dict = HashMap::from([
            ("この".to_string(), vec!["この".to_string()]),
            ("も".to_string(), vec!["も".to_string()]),
            ("でる".to_string(), vec!["出る".to_string()]),
            ("もでる".to_string(), vec!["モデル".to_string()]),
        ]);

        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.add("この/この", 1.0);
        unigram_builder.add("も/も", 0.5);
        unigram_builder.add("出る/でる", 1.0);
        unigram_builder.add("モデル/もでる", 3.0);
        unigram_builder.set_total_words(1000);
        unigram_builder.set_unique_words(100);
        let system_unigram_lm = unigram_builder.build()?;

        let unigram_map = system_unigram_lm.as_hash_map();
        let kono_id = unigram_map.get("この/この").unwrap().0;
        let mo_id = unigram_map.get("も/も").unwrap().0;
        let deru_id = unigram_map.get("出る/でる").unwrap().0;

        let mut bigram_builder = MarisaSystemBigramLMBuilder::default();
        bigram_builder.set_default_edge_cost(10.0);
        // Viterbi では「この→も→出る」の方がコストが低くなるように設定
        bigram_builder.add(kono_id, mo_id, 0.5);
        bigram_builder.add(mo_id, deru_id, 0.5);
        let system_bigram_lm = bigram_builder.build()?;

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(dict),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(system_unigram_lm),
            Rc::new(system_bigram_lm),
        );

        let kana_trie = CedarwoodKanaTrie::build(vec![
            "この".to_string(),
            "も".to_string(),
            "でる".to_string(),
            "もでる".to_string(),
        ]);
        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph_resolver = GraphResolver::default();

        let engine = BigramWordViterbiEngine {
            graph_builder,
            segmenter,
            graph_resolver,
            user_data: Arc::new(Mutex::new(UserData::default())),
            reranking_weights: ReRankingWeights::default(),
            skip_bigram_lm: None,
            convert_k: 10,
        };

        // to_lattice → resolve を呼び出し（リランキングなし）
        let lattice = engine.to_lattice("このもでる", None)?;
        let result = engine.resolve(&lattice)?;

        // Viterbi の結果（"この/も/出る"）が返されることを確認
        let text: Vec<String> = result
            .iter()
            .filter_map(|segment| segment.first().map(|c| c.surface.clone()))
            .collect();

        assert_eq!(text.join("/"), "この/も/出る");

        Ok(())
    }
}
