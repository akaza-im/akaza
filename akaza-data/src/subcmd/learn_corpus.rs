use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use encoding_rs::UTF_8;
use log::{debug, info};
use rustc_hash::FxHashMap;

use crate::wordcnt::wordcnt_bigram::WordcntBigram;
use crate::wordcnt::wordcnt_skip_bigram::WordcntSkipBigram;
use crate::wordcnt::wordcnt_unigram::WordcntUnigram;
use libakaza::corpus::{FullAnnotationCorpus, read_corpus_file};
use libakaza::cost::calc_cost;
use libakaza::dict::skk::read::read_skkdict;
use libakaza::graph::graph_builder::GraphBuilder;
use libakaza::graph::graph_resolver::GraphResolver;
use libakaza::graph::segmenter::Segmenter;
use libakaza::graph::word_node::{BOS_TOKEN_KEY, EOS_TOKEN_KEY};
use libakaza::kana_kanji::hashmap_vec::HashmapVecKanaKanjiDict;
use libakaza::kana_trie::cedarwood_kana_trie::CedarwoodKanaTrie;
use libakaza::lm::base::{SystemBigramLM, SystemSkipBigramLM, SystemUnigramLM};
use libakaza::lm::model_metadata::ModelMetadata;
use libakaza::lm::on_memory::on_memory_system_bigram_lm::OnMemorySystemBigramLM;
use libakaza::lm::on_memory::on_memory_system_skip_bigram_lm::OnMemorySystemSkipBigramLM;
use libakaza::lm::on_memory::on_memory_system_unigram_lm::OnMemorySystemUnigramLM;
use libakaza::lm::system_bigram::MarisaSystemBigramLMBuilder;
use libakaza::lm::system_skip_bigram::MarisaSystemSkipBigramLMBuilder;
use libakaza::lm::system_unigram_lm::{MarisaSystemUnigramLM, MarisaSystemUnigramLMBuilder};
use libakaza::user_side_data::user_data::UserData;

struct LearningService {
    graph_builder:
        GraphBuilder<OnMemorySystemUnigramLM, OnMemorySystemBigramLM, HashmapVecKanaKanjiDict>,
    segmenter: Segmenter,
    system_unigram_lm: Rc<OnMemorySystemUnigramLM>,
    system_bigram_lm: Rc<OnMemorySystemBigramLM>,
    system_skip_bigram_lm: Option<Rc<OnMemorySystemSkipBigramLM>>,
}

impl LearningService {
    pub fn new(
        src_unigram: &str,
        src_bigram: &str,
        src_skip_bigram: Option<&str>,
        corpuses: &[&str],
    ) -> anyhow::Result<Self> {
        let system_kana_kanji_dict = read_skkdict(Path::new("data/SKK-JISYO.akaza"), UTF_8)?;
        let all_yomis = system_kana_kanji_dict.keys().cloned().collect::<Vec<_>>();
        let system_kana_trie = CedarwoodKanaTrie::build(all_yomis);
        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(system_kana_trie))]);

        info!("unigram source file: {}", src_unigram);
        let src_system_unigram_lm = WordcntUnigram::load(src_unigram)?;
        let mut unigram_map = src_system_unigram_lm.to_count_hashmap();
        // unigram trie に登録されていない単語を登録していく。
        {
            let mut max_id = *unigram_map
                .iter()
                .map(|(_, (id, _))| id)
                .max()
                .unwrap_or(&0);
            for fname in corpuses {
                let corpuses = read_corpus_file(Path::new(fname))?;
                for corpus in corpuses {
                    for node in corpus.nodes {
                        if !unigram_map.contains_key(node.key()) {
                            info!(
                                "Insert missing element: {} max_id={}",
                                node.key(),
                                max_id + 1
                            );
                            unigram_map.insert(node.key().to_string(), (max_id + 1, 1));
                            max_id += 1;
                        }
                    }
                }
            }
        }
        let system_unigram_lm = Rc::new(OnMemorySystemUnigramLM::new(
            Rc::new(RefCell::new(unigram_map)),
            src_system_unigram_lm.total_words,
            src_system_unigram_lm.unique_words,
        ));

        info!("bigram source file: {}", src_bigram);
        let src_system_bigram_lm = WordcntBigram::load(src_bigram)?;
        let system_bigram_lm = Rc::new(OnMemorySystemBigramLM::new(
            Rc::new(RefCell::new(src_system_bigram_lm.to_cnt_map())),
            src_system_bigram_lm.get_default_edge_cost(),
            src_system_bigram_lm.total_words,
            src_system_bigram_lm.unique_words,
        ));

        let system_skip_bigram_lm = if let Some(skip_bigram_path) = src_skip_bigram {
            info!("skip-bigram source file: {}", skip_bigram_path);
            let src_skip_bigram_lm = WordcntSkipBigram::load(skip_bigram_path)?;
            Some(Rc::new(OnMemorySystemSkipBigramLM::new(
                Rc::new(RefCell::new(src_skip_bigram_lm.to_cnt_map())),
                src_skip_bigram_lm.get_default_skip_cost(),
                src_skip_bigram_lm.total_words,
                src_skip_bigram_lm.unique_words,
            )))
        } else {
            None
        };

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(system_kana_kanji_dict),
            HashmapVecKanaKanjiDict::new(HashMap::default()),
            Arc::new(Mutex::new(UserData::default())),
            system_unigram_lm.clone(),
            system_bigram_lm.clone(),
        );

        Ok(LearningService {
            graph_builder,
            segmenter,
            system_unigram_lm,
            system_bigram_lm,
            system_skip_bigram_lm,
        })
    }

    pub fn try_learn(&self, epochs: i32, delta: u32, corpus: &str) -> anyhow::Result<()> {
        const FULL_CHECK_INTERVAL: i32 = 10;
        let corpuses = read_corpus_file(Path::new(corpus))?;
        // 最初は全文が対象
        let mut failed_indices: Vec<usize> = (0..corpuses.len()).collect();

        for epoch in 1..epochs {
            let is_full_check = epoch % FULL_CHECK_INTERVAL == 0;
            let mut new_failed = Vec::new();

            if is_full_check {
                // 全文チェック（退行検出）
                for (i, teacher) in corpuses.iter().enumerate() {
                    if !self.learn(delta, teacher)? {
                        new_failed.push(i);
                    }
                }
            } else {
                // 不正解文だけ処理
                for &i in &failed_indices {
                    if !self.learn(delta, &corpuses[i])? {
                        new_failed.push(i);
                    }
                }
            }

            info!(
                "epoch={} failed={} total={} full_check={}",
                epoch,
                new_failed.len(),
                corpuses.len(),
                is_full_check
            );

            if new_failed.is_empty() {
                info!("Learning process finished at epoch {}", epoch);
                break;
            }
            failed_indices = new_failed;
        }

        Ok(())
    }

    pub fn learn(&self, delta: u32, teacher: &FullAnnotationCorpus) -> anyhow::Result<bool> {
        let yomi = teacher.yomi();
        let surface = teacher.surface();
        let segmentation_result = self.segmenter.build(&yomi, None);
        let graph_resolver = GraphResolver::default();

        let lattice = self
            .graph_builder
            .construct(yomi.as_str(), &segmentation_result);
        let got = graph_resolver.resolve(&lattice)?;
        let terms: Vec<String> = got.iter().map(|f| f[0].surface.clone()).collect();
        let result = terms.join("");

        debug!("{result}");

        // 正解じゃないときには出現頻度の確率が正しくないということだと思いますんで
        // 頻度を増やす。
        if result != surface {
            // learn unigram
            if !teacher.nodes.is_empty() {
                for node in &teacher.nodes {
                    let key = node.key();
                    let (_, cost) = self.system_unigram_lm.find_cnt(key).unwrap_or((-1, 0_u32));
                    self.system_unigram_lm
                        .update(key, cost.saturating_add(delta));
                }
            }

            // learn bigram
            if teacher.nodes.len() > 1 {
                for i in 1..teacher.nodes.len() {
                    let key1 = teacher.nodes[i - 1].key();
                    let key2 = teacher.nodes[i].key();
                    let Some((word_id1, _)) = self.system_unigram_lm.find(key1) else {
                        continue;
                    };
                    let Some((word_id2, _)) = self.system_unigram_lm.find(key2) else {
                        continue;
                    };
                    let v = self
                        .system_bigram_lm
                        .get_edge_cnt(word_id1, word_id2)
                        .unwrap_or(0_u32);
                    info!(
                        "Update bigram cost: {}={},{}={}, v={}",
                        key1, word_id1, key2, word_id2, v
                    );
                    self.system_bigram_lm
                        .update(word_id1, word_id2, v.saturating_add(delta));
                }
            }

            // learn skip-bigram
            if let Some(skip_bigram_lm) = &self.system_skip_bigram_lm
                && teacher.nodes.len() > 2
            {
                for i in 2..teacher.nodes.len() {
                    let key1 = teacher.nodes[i - 2].key();
                    let key2 = teacher.nodes[i].key();
                    let Some((word_id1, _)) = self.system_unigram_lm.find(key1) else {
                        continue;
                    };
                    let Some((word_id2, _)) = self.system_unigram_lm.find(key2) else {
                        continue;
                    };
                    let v = skip_bigram_lm
                        .get_skip_cnt(word_id1, word_id2)
                        .unwrap_or(0_u32);
                    info!(
                        "Update skip-bigram cost: {}={},{}={}, v={}",
                        key1, word_id1, key2, word_id2, v
                    );
                    skip_bigram_lm.update(word_id1, word_id2, v.saturating_add(delta));
                }
            }

            // learn BOS/EOS bigram
            if !teacher.nodes.is_empty() {
                // BOS → 最初の単語
                if let Some((bos_id, _)) = self.system_unigram_lm.find(BOS_TOKEN_KEY) {
                    let first_key = teacher.nodes[0].key();
                    if let Some((first_id, _)) = self.system_unigram_lm.find(first_key) {
                        let v = self
                            .system_bigram_lm
                            .get_edge_cnt(bos_id, first_id)
                            .unwrap_or(0_u32);
                        info!(
                            "Update BOS bigram cost: BOS={},{}={}, v={}",
                            bos_id, first_key, first_id, v
                        );
                        self.system_bigram_lm
                            .update(bos_id, first_id, v.saturating_add(delta));
                    }
                }
                // 最後の単語 → EOS
                if let Some((eos_id, _)) = self.system_unigram_lm.find(EOS_TOKEN_KEY) {
                    let last_key = teacher.nodes.last().unwrap().key();
                    if let Some((last_id, _)) = self.system_unigram_lm.find(last_key) {
                        let v = self
                            .system_bigram_lm
                            .get_edge_cnt(last_id, eos_id)
                            .unwrap_or(0_u32);
                        info!(
                            "Update EOS bigram cost: {}={}->EOS={}, v={}",
                            last_key, last_id, eos_id, v
                        );
                        self.system_bigram_lm
                            .update(last_id, eos_id, v.saturating_add(delta));
                    }
                }
            }

            debug!("BAD! result={}, surface={}", result, surface);
            Ok(false)
        } else {
            debug!("学習完了! result={}", result);
            Ok(true)
        }
    }

    pub fn save_unigram(&self, dst_unigram: &str) -> anyhow::Result<()> {
        save_unigram_lm(&self.system_unigram_lm, dst_unigram)
    }

    pub fn save_skip_bigram(&self, dst_unigram: &str, dst_skip_bigram: &str) -> anyhow::Result<()> {
        let Some(skip_bigram_lm) = &self.system_skip_bigram_lm else {
            return Ok(());
        };

        let metadata = ModelMetadata::now(env!("CARGO_PKG_VERSION"));
        let new_unigram = MarisaSystemUnigramLM::load(dst_unigram)?;
        let mut builder = MarisaSystemSkipBigramLMBuilder::default();
        builder.set_metadata(metadata);
        let srcmap = self.system_unigram_lm.as_hash_map();
        let src_wordid2key = srcmap
            .iter()
            .map(|(key, (word_id, _))| (*word_id, key.to_string()))
            .collect::<FxHashMap<i32, String>>();

        for ((word_id1, word_id2), cost) in skip_bigram_lm.as_hash_map() {
            let Some(word1) = src_wordid2key.get(&word_id1) else {
                continue;
            };
            let Some(word2) = src_wordid2key.get(&word_id2) else {
                continue;
            };
            let Some((new_word_id1, _)) = new_unigram.find(word1) else {
                continue;
            };
            let Some((new_word_id2, _)) = new_unigram.find(word2) else {
                continue;
            };
            builder.add(new_word_id1, new_word_id2, cost);
        }

        builder.set_default_skip_cost(skip_bigram_lm.get_default_skip_cost());
        info!("Save skip-bigram to {}", dst_skip_bigram);
        builder.save(dst_skip_bigram)?;
        Ok(())
    }

    pub fn save_bigram(&self, dst_unigram: &str, dst_bigram: &str) -> anyhow::Result<()> {
        let metadata = ModelMetadata::now(env!("CARGO_PKG_VERSION"));
        // bigram の保存
        let new_unigram = MarisaSystemUnigramLM::load(dst_unigram)?;
        let mut bigram_builder = MarisaSystemBigramLMBuilder::default();
        bigram_builder.set_metadata(metadata);
        let srcmap = self.system_unigram_lm.as_hash_map();
        let src_wordid2key = srcmap
            .iter()
            .map(|(key, (word_id, _))| (*word_id, key.to_string()))
            .collect::<FxHashMap<i32, String>>();
        // info!("src_wordid2key: {:?}", src_wordid2key);
        for ((word_id1, word_id2), cost) in self.system_bigram_lm.as_hash_map() {
            // このへんで落ちるときはデータの整合性がとれてないことがあるので、work/ 以下のデータを一度全部作り直した方が
            // 良いケースが多いです。work/ 以下を作り直すと良いです。

            // KNOWN BUG:
            // Unknown word_id が一種類出ます。が、なぜ出るのか不明。
            // 一個ぐらいのデータがロストしてもここでは問題がないので後回し。

            let Some(word1) = src_wordid2key.get(&word_id1) else {
                info!("Unknown word_id: {}", word_id1);
                continue;
            };
            let Some((new_word_id1, _)) = new_unigram.find(word1) else {
                info!("Unknown word: {}", word1);
                continue;
            };

            let Some(word2) = src_wordid2key.get(&word_id2) else {
                info!("Unknown word_id: {}", word_id2);
                continue;
            };

            let Some((new_word_id2, _)) = new_unigram.find(word2) else {
                info!("Unknown word: {}", word2);
                continue;
            };
            bigram_builder.add(new_word_id1, new_word_id2, cost);
        }
        // ↓本来なら現在のデータで再調整すべきだが、一旦元のものを使う。
        // TODO あとで整理する
        bigram_builder.set_default_edge_cost(self.system_bigram_lm.get_default_edge_cost());
        info!("Save bigram to {}", dst_bigram);
        bigram_builder.save(dst_bigram)?;

        Ok(())
    }
}

/// コーパスを元にした学習を行います。
#[allow(clippy::too_many_arguments)]
pub fn learn_corpus(
    delta: u32,
    may_epochs: i32,
    should_epochs: i32,
    must_epochs: i32,
    may_corpus: &str,
    should_corpus: &str,
    must_corpus: &str,
    src_unigram: &str,
    src_bigram: &str,
    src_skip_bigram: Option<&str>,
    dst_unigram: &str,
    dst_bigram: &str,
    dst_skip_bigram: Option<&str>,
) -> anyhow::Result<()> {
    let service = LearningService::new(
        src_unigram,
        src_bigram,
        src_skip_bigram,
        &[may_corpus, should_corpus, must_corpus],
    )?;

    // 実際の学習をさせる
    for (epoch, corpus) in [
        (may_epochs, may_corpus),
        (should_epochs, should_corpus),
        (must_epochs, must_corpus),
    ] {
        service.try_learn(epoch, delta, corpus)?;
    }

    // 保存していく
    service.save_unigram(dst_unigram)?;
    service.save_bigram(dst_unigram, dst_bigram)?;
    if let Some(dst_skip) = dst_skip_bigram {
        service.save_skip_bigram(dst_unigram, dst_skip)?;
    }

    Ok(())
}

/// unigram LM を保存する。
///
/// 学習で件数が更新され、コーパス中の未知語も追加されているため、
/// total_words / unique_words は現在のデータから再計算する。
/// 保存するコストも再計算後の値で求め直し、メタデータと一致させる。
fn save_unigram_lm(
    system_unigram_lm: &OnMemorySystemUnigramLM,
    dst_unigram: &str,
) -> anyhow::Result<()> {
    let metadata = ModelMetadata::now(env!("CARGO_PKG_VERSION"));
    let (total_words, unique_words) = system_unigram_lm.word_stats();
    let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
    system_unigram_lm.for_each_count(|key, cnt| {
        unigram_builder.add(key, calc_cost(cnt, total_words, unique_words));
    });
    unigram_builder.set_unique_words(unique_words);
    unigram_builder.set_total_words(total_words);
    unigram_builder.set_metadata(metadata);
    info!("Save unigram to {}", dst_unigram);
    unigram_builder.save(dst_unigram)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_unigram_reloads_with_recomputed_counts_and_costs() {
        // 構築時の total_words / unique_words が古い値 (999) でも、
        // 保存・再ロード後の件数とコストは現在の map から再計算された
        // 値 (total=45, unique=2) で一致する。
        let map = Rc::new(RefCell::new(FxHashMap::from_iter([
            ("私/わたし".to_string(), (0_i32, 3_u32)),
            ("彼/かれ".to_string(), (1_i32, 42_u32)),
        ])));
        let lm = OnMemorySystemUnigramLM::new(map, 999, 999);

        let tmpfile = tempfile::NamedTempFile::new().unwrap();
        let path = tmpfile.path().to_str().unwrap().to_string();
        save_unigram_lm(&lm, &path).unwrap();

        let reloaded = MarisaSystemUnigramLM::load(&path).unwrap();
        assert_eq!(reloaded.find("__TOTAL_WORDS__").unwrap().1, 45.0_f32);
        assert_eq!(reloaded.find("__UNIQUE_WORDS__").unwrap().1, 2.0_f32);
        assert_eq!(reloaded.find("私/わたし").unwrap().1, calc_cost(3, 45, 2));
        assert_eq!(reloaded.find("彼/かれ").unwrap().1, calc_cost(42, 45, 2));
        // get_cost も再計算後の分母を使う。
        assert_eq!(reloaded.get_cost(3), calc_cost(3, 45, 2));
    }
}
