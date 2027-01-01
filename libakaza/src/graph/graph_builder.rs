use std::collections::btree_map::BTreeMap;
use std::rc::Rc;

use rustc_hash::FxHashSet;
use std::sync::{Arc, Mutex};

use crate::graph::candidate::Candidate;
use crate::graph::lattice_graph::LatticeGraph;
use crate::graph::segmenter::SegmentationResult;
use crate::graph::word_node::{BOS_TOKEN_KEY, EOS_TOKEN_KEY, WordNode};
use crate::kana_kanji::base::{KanaKanjiDict, ScoredSurface};
use crate::kansuji::int2kanji;
use crate::katakana::{to_halfwidth, to_katakana};
use crate::left_context::LeftContext;
use crate::lm::base::{SystemBigramLM, SystemUnigramLM};
use crate::lm::word_lookup::{find_word, normalize_surface_for_lm};
use crate::numeric_counter::{
    counter_surfaces_for, normalize_counter_yomi, parse_kana_numeric_prefix_before_counter,
    parse_numeric_prefix_surface, to_fullwidth_digits,
};
use crate::user_side_data::user_data::UserData;
use log::trace;

/// 言語モデルにない bigram のコスト。
///
/// ノードコスト (unigram) と合わせて、P(今の語 | 前の語) の代わりに P(今の語) を 10^-3 倍して使う
/// ことになる。`length_weight` が 1.0 のままなら、長い文と短い入力の
/// 両方で釣り合う値である (`docs/src/internals/notes/retune-without-anthy-2026-12.md`)。
const UNKNOWN_BIGRAM_COST: f32 = 3.0;

/// かな数詞の読み（"せんかい" 等）で `<NUM>` 正規化キーの LM スコアを使うときのペナルティ。
///
/// `<NUM>回/<NUM>かい` は全ての数値の出現回数を集約したものなので、
/// 特定の数値（1000回）の確率としては高すぎる。数字で入力された読みは数値表記が
/// 確定しているので問題ないが、かな数詞の読みでは「旋回」「仙台」「選曲」等の
/// 同音語と競合するため、P(数値 | <NUM>) に相当する分だけコストを上乗せする。
/// LM にリテラルのエントリ（"七回/ななかい" 等）がある場合はそちらが使われる。
/// Anthy コーパスを使わずに決め直すと、4 以上で同じ結果になった
/// (`docs/src/internals/notes/retune-without-anthy-2026-12.md`)。
const KANA_NUMERAL_GENERALIZATION_PENALTY: f32 = 6.0;

pub struct GraphBuilder<U: SystemUnigramLM, B: SystemBigramLM, KD: KanaKanjiDict> {
    system_kana_kanji_dict: KD,
    system_single_term_dict: KD,
    user_data: Arc<Mutex<UserData>>,
    system_unigram_lm: Rc<U>,
    system_bigram_lm: Rc<B>,
    unknown_bigram_cost: f32,
}

impl<U: SystemUnigramLM, B: SystemBigramLM, KD: KanaKanjiDict> GraphBuilder<U, B, KD> {
    pub fn new(
        system_kana_kanji_dict: KD,
        system_single_term_dict: KD,
        user_data: Arc<Mutex<UserData>>,
        system_unigram_lm: Rc<U>,
        system_bigram_lm: Rc<B>,
    ) -> GraphBuilder<U, B, KD> {
        GraphBuilder {
            system_kana_kanji_dict,
            system_single_term_dict,
            user_data,
            system_unigram_lm,
            system_bigram_lm,
            unknown_bigram_cost: UNKNOWN_BIGRAM_COST,
        }
    }

    pub fn with_unknown_bigram_cost(mut self, cost: f32) -> Self {
        self.unknown_bigram_cost = cost;
        self
    }

    pub fn construct(&self, yomi: &str, words_ends_at: &SegmentationResult) -> LatticeGraph<U, B> {
        self.construct_with_context(yomi, words_ends_at, &LeftContext::default())
    }

    /// 文頭 (BOS) の代わりに、直前の単語から始まるラティスを作る。
    pub fn construct_with_context(
        &self,
        yomi: &str,
        words_ends_at: &SegmentationResult,
        context: &LeftContext,
    ) -> LatticeGraph<U, B> {
        // このグラフのインデクスは単語の終了位置。
        let mut graph: BTreeMap<i32, Vec<WordNode>> = BTreeMap::new();

        let mut bos = WordNode::create_bos();
        // 言語モデルの unigram には文頭の回数が入っていない (0 回として扱われる) ので、
        // 文頭からの bigram では P(文頭) で割る代わりに 0 を使う。
        // どの語にも同じ値が加わるだけなので、既知の bigram どうしの比較には影響しない。
        if let Some((word_id, _)) = self.system_unigram_lm.find(BOS_TOKEN_KEY) {
            bos.word_id_and_score = Some((word_id, 0.0));
        }
        let context_node = |word: &Candidate| {
            let word_id_and_score = self.system_kana_kanji_dict.find_score(
                &word.yomi,
                &word.surface,
                &*self.system_unigram_lm,
            );
            WordNode::new(0, &word.surface, &word.yomi, word_id_and_score, false)
        };
        let mut bos_for_context = None;
        let start = match context.last() {
            Some(word) => {
                let mut node = context_node(word);
                if node.word_id_and_score.is_none() {
                    // 言語モデルにない単語からは何もわからないので、文頭と同じ扱いにする
                    node.word_id_and_score = bos.word_id_and_score;
                }
                bos_for_context = Some(bos);
                node
            }
            None => bos,
        };
        graph.insert(0, vec![start]);

        let mut eos = WordNode::create_eos(yomi.len() as i32);
        if let Some((word_id, _)) = self.system_unigram_lm.find(EOS_TOKEN_KEY) {
            eos.word_id_and_score = Some((word_id, 0.0));
        }
        graph.insert((yomi.len() + 1) as i32, vec![eos]);

        let mut key_buf = String::new();
        let mut seen: FxHashSet<String> = FxHashSet::default();

        for (end_pos, segmented_yomis) in words_ends_at.iter() {
            for segmented_yomi in segmented_yomis {
                let vec = graph.entry(*end_pos as i32).or_default();
                let first_node = vec.len();

                seen.clear();

                // TODO このへんコピペすぎるので整理必要。
                // システム辞書にある候補を元に候補をリストアップする
                for ScoredSurface {
                    surface,
                    word_id_and_score,
                } in self
                    .system_kana_kanji_dict
                    .get_scored(segmented_yomi, &*self.system_unigram_lm)
                {
                    let node = WordNode::new(
                        (end_pos - segmented_yomi.len()) as i32,
                        &surface,
                        segmented_yomi,
                        word_id_and_score,
                        false,
                    );
                    trace!("WordIDScore: {:?}", node.word_id_and_score);
                    vec.push(node);
                    seen.insert(surface);
                }
                if let Some(surfaces) = self.user_data.lock().unwrap().dict.get(segmented_yomi) {
                    for surface in surfaces {
                        if seen.contains(surface) {
                            continue;
                        }
                        let word_id_and_score = self.system_kana_kanji_dict.find_score(
                            segmented_yomi,
                            surface,
                            &*self.system_unigram_lm,
                        );
                        let node = WordNode::new(
                            (end_pos - segmented_yomi.len()) as i32,
                            surface,
                            segmented_yomi,
                            word_id_and_score,
                            false,
                        );
                        trace!("WordIDScore: {:?}", node.word_id_and_score);
                        vec.push(node);
                        seen.insert(surface.to_string());
                    }
                }
                // 数字だけの読みで、辞書の先頭の候補も数字かどうか。ユーザー辞書の「110 /警察/」のように、
                // 数字以外が先頭にあれば、打った数字より優先したままにする
                let is_plain_number = is_number(segmented_yomi)
                    && vec[first_node..]
                        .first()
                        .is_none_or(|node| node.surface().chars().all(is_numeral));
                // ひらがな候補をリストアップする
                let katakana = to_katakana(segmented_yomi);
                let half_katakana = to_halfwidth(&katakana);
                for (i, surface) in [segmented_yomi, katakana.as_str(), half_katakana.as_str()]
                    .into_iter()
                    .enumerate()
                {
                    // 記号などはカタカナにしても変わらないので、同じ候補を重ねない。
                    if seen.contains(surface) || (i > 0 && surface == segmented_yomi) {
                        continue;
                    }
                    // かぎ括弧は、入力した記号そのものの頻度を言語モデルから引く。
                    // SKK-JISYO.L の「「」の項には『』などの別の括弧しかなく、
                    // 未知語扱いのままだと必ずそちらに負けてしまう。
                    // 数字も同じ。未知語扱いのままだと高くつくので、「9にいく」が「9新く」になる。
                    let word_id_and_score = if is_corner_bracket(surface) || is_plain_number {
                        find_word(&*self.system_unigram_lm, surface, segmented_yomi)
                    } else {
                        None
                    };
                    // ひらがなそのものと、カタカナ表現もエントリーとして登録しておく。
                    let node = WordNode::new(
                        (end_pos - segmented_yomi.len()) as i32,
                        surface,
                        segmented_yomi,
                        word_id_and_score,
                        true,
                    );
                    vec.push(node);
                }

                // 数字トークン: 数値表記候補（半角/全角/漢数字）を補完する
                if let Some(numeric) = parse_numeric_prefix_surface(segmented_yomi)
                    .or_else(|| parse_kana_numeric_prefix_before_counter(segmented_yomi))
                {
                    let start_pos = (end_pos - segmented_yomi.len()) as i32;
                    if numeric.consumed_len == segmented_yomi.len() {
                        let fullwidth = to_fullwidth_digits(&numeric.ascii_digits);
                        if !seen.contains(&fullwidth) {
                            vec.push(WordNode::new(
                                start_pos,
                                &fullwidth,
                                segmented_yomi,
                                None,
                                true,
                            ));
                            seen.insert(fullwidth);
                        }
                        let kansuji = int2kanji(numeric.value);
                        if !seen.contains(&kansuji) {
                            vec.push(WordNode::new(
                                start_pos,
                                &kansuji,
                                segmented_yomi,
                                None,
                                true,
                            ));
                            seen.insert(kansuji);
                        }
                    }

                    // 数字+かな複合セグメント（例: "90ぎょう", "５１６しゅうかん", "ぜろひき"）
                    if numeric.consumed_len < segmented_yomi.len() {
                        let kana_part = &segmented_yomi[numeric.consumed_len..];
                        // 読みの数値部分がかな数詞（"せん", "なな" 等）か
                        let is_kana_numeral = !segmented_yomi.starts_with(|c: char| {
                            c.is_ascii_digit() || ('０'..='９').contains(&c)
                        });
                        let mut kanjis: Vec<String> = Vec::new();
                        let mut lm_kana_part = kana_part;

                        if let Some(from_dict) = self.system_kana_kanji_dict.get(kana_part) {
                            kanjis.extend(from_dict.iter().cloned());
                        }
                        if let Some(canonical_yomi) = normalize_counter_yomi(kana_part) {
                            lm_kana_part = canonical_yomi;
                            if let Some(counter_surfaces) = counter_surfaces_for(canonical_yomi) {
                                for s in counter_surfaces {
                                    kanjis.push((*s).to_string());
                                }
                            }
                        }

                        let mut seen_kanji: FxHashSet<String> = FxHashSet::default();
                        for kanji in kanjis {
                            // SKK-JISYO.L の「に」には「2」や「二」もある。「9に」を「92」のような
                            // 別の数にしない
                            if kanji.chars().all(is_single_digit) {
                                continue;
                            }
                            if !seen_kanji.insert(kanji.clone()) {
                                continue;
                            }
                            let ascii_surface = format!("{}{}", numeric.ascii_digits, kanji);
                            let fullwidth_surface =
                                format!("{}{}", to_fullwidth_digits(&numeric.ascii_digits), kanji);
                            let kansuji_surface = format!("{}{}", int2kanji(numeric.value), kanji);

                            let reading_for_lm =
                                format!("{}{}", numeric.ascii_digits, lm_kana_part);
                            key_buf.clear();
                            key_buf.push_str(&ascii_surface);
                            key_buf.push('/');
                            key_buf.push_str(&reading_for_lm);
                            let direct = self.system_unigram_lm.find(&key_buf);
                            let normalized = normalize_surface_for_lm(&key_buf)
                                .and_then(|key| self.system_unigram_lm.find(&key));
                            let normalized_penalty = if is_kana_numeral {
                                KANA_NUMERAL_GENERALIZATION_PENALTY
                            } else {
                                0.0
                            };
                            let (word_id_and_score, penalty) = match (direct, normalized) {
                                (Some(d), Some(n)) if d.1 <= n.1 + normalized_penalty => {
                                    (Some(d), 0.0)
                                }
                                (Some(d), None) => (Some(d), 0.0),
                                (_, Some(n)) => (Some(n), normalized_penalty),
                                (None, None) => (None, 0.0),
                            };

                            for surface in [&ascii_surface, &fullwidth_surface, &kansuji_surface] {
                                if seen.contains(surface) {
                                    continue;
                                }
                                let mut node = WordNode::new(
                                    start_pos,
                                    surface,
                                    segmented_yomi,
                                    word_id_and_score,
                                    false,
                                );
                                node.penalty = penalty;
                                vec.push(node);
                                seen.insert(surface.to_string());
                            }
                        }
                    }
                }

                // 変換範囲が全体になっていれば single term 辞書を利用する。
                if segmented_yomi == yomi {
                    for ScoredSurface {
                        surface,
                        word_id_and_score,
                    } in self
                        .system_single_term_dict
                        .get_scored(yomi, &*self.system_unigram_lm)
                    {
                        let node = WordNode::new(
                            (end_pos - segmented_yomi.len()) as i32,
                            &surface,
                            segmented_yomi,
                            word_id_and_score,
                            false,
                        );
                        vec.push(node);
                    }
                }

                // SKK-JISYO.L には「14 /十四/フォーティーン/」のような見出しがある。コストが同じ候補は
                // 先に並べたものが選ばれるので、数字は打ったとおりの表記を先頭にする
                if is_plain_number
                    && let Some(typed) =
                        (vec[first_node..].iter()).position(|node| node.surface() == segmented_yomi)
                {
                    vec[first_node..=first_node + typed].rotate_right(1);
                }
            }
        }
        LatticeGraph {
            graph,
            yomi: yomi.to_string(),
            user_data: self.user_data.clone(),
            system_unigram_lm: self.system_unigram_lm.clone(),
            system_bigram_lm: self.system_bigram_lm.clone(),
            unknown_bigram_cost: self.unknown_bigram_cost,
            node_before_start: context.second_last().map(context_node),
            bos_for_context,
        }
    }
}

/// 半角の数字だけでできた読みかどうか。
pub(crate) fn is_number(yomi: &str) -> bool {
    yomi.bytes().all(|c| c.is_ascii_digit())
}

/// 全角の数字か漢数字かどうか。
fn is_numeral(c: char) -> bool {
    matches!(c, '０'..='９') || "〇零一二三四五六七八九十百千".contains(c)
}

/// 日本語入力中にそのまま打てるかぎ括弧かどうか。
fn is_corner_bracket(surface: &str) -> bool {
    matches!(surface, "「" | "」" | "『" | "』")
}

/// 0 から 9 までの 1 桁の数字かどうか。「十」や「千」のような位は含まない。
fn is_single_digit(c: char) -> bool {
    matches!(c, '0'..='9' | '０'..='９') || "〇零一二三四五六七八九".contains(c)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::kana_kanji::hashmap_vec::HashmapVecKanaKanjiDict;
    use crate::lm::system_bigram::MarisaSystemBigramLMBuilder;
    use crate::lm::system_unigram_lm::MarisaSystemUnigramLMBuilder;

    use super::*;

    #[test]
    fn test_single_term() -> anyhow::Result<()> {
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            HashmapVecKanaKanjiDict::new(HashMap::from([(
                "すし".to_string(),
                vec!["🍣".to_string()],
            )])),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(
                MarisaSystemUnigramLMBuilder::default()
                    .set_unique_words(20)
                    .set_total_words(19)
                    .build()?,
            ),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        let yomi = "すし";
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(6, vec!["すし".to_string()])])),
        );
        let nodes = got.node_list(6).unwrap();
        let got_surfaces: Vec<String> = nodes.iter().map(|f| f.surface().to_string()).collect();
        assert_eq!(
            got_surfaces,
            vec![
                "すし".to_string(),
                "スシ".to_string(),
                "ｽｼ".to_string(),
                "🍣".to_string()
            ]
        );
        Ok(())
    }

    /// 辞書に「14 /十四/」があっても、打った数字を先に並べる
    #[test]
    fn test_typed_number_comes_first() -> anyhow::Result<()> {
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([
                (
                    "14".to_string(),
                    vec!["十四".to_string(), "fourteen".to_string()],
                ),
                ("110".to_string(), vec!["警察".to_string()]),
            ])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(
                MarisaSystemUnigramLMBuilder::default()
                    .set_unique_words(20)
                    .set_total_words(19)
                    .build()?,
            ),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        for (yomi, expected) in [
            ("14", vec!["14", "十四", "fourteen", "１４"]),
            // ユーザー辞書などの、数字以外の語は優先したままにする
            ("110", vec!["警察", "110", "１１０", "百十"]),
            // 漢数字のほうが短くなっても、優先しない
            ("0001", vec!["0001", "０００１", "一"]),
        ] {
            let got = graph_builder.construct(
                yomi,
                &SegmentationResult::new(BTreeMap::from([(yomi.len(), vec![yomi.to_string()])])),
            );
            let nodes = got.node_list(yomi.len() as i32).unwrap();
            let surfaces: Vec<_> = nodes.iter().map(|it| it.surface()).collect();
            assert_eq!(surfaces, expected);
            let costs: Vec<_> = nodes.iter().map(|it| got.get_node_cost(it)).collect();
            assert!(costs.iter().all(|it| *it == costs[0]), "{yomi} {costs:?}");
        }
        Ok(())
    }

    // ひらがな、カタカナのエントリーが自動的に入るようにする。
    /// 辞書に別の括弧しかなくても、入力した括弧の頻度を言語モデルから引く
    #[test]
    fn test_corner_bracket_uses_lm_score() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder
            .set_unique_words(20)
            .set_total_words(19)
            .add("「/「", 2.1);
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([(
                "「".to_string(),
                vec!["『".to_string()],
            )])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        let got = graph_builder.construct(
            "「",
            &SegmentationResult::new(BTreeMap::from([(3, vec!["「".to_string()])])),
        );
        let nodes = got.node_list(3).unwrap();
        let score = |surface: &str| {
            nodes
                .iter()
                .find(|n| n.surface() == surface)
                .unwrap()
                .word_id_and_score
                .map(|(_, score)| score)
        };
        assert_eq!(score("「"), Some(2.1));
        assert_eq!(score("『"), None);
        assert_eq!(nodes.iter().filter(|n| n.surface() == "「").count(), 1);
        Ok(())
    }

    #[test]
    fn test_default_terms() -> anyhow::Result<()> {
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(
                MarisaSystemUnigramLMBuilder::default()
                    .set_unique_words(20)
                    .set_total_words(19)
                    .build()?,
            ),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        let yomi = "す";
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(3, vec!["す".to_string()])])),
        );
        let nodes = got.node_list(3).unwrap();
        let got_surfaces: Vec<String> = nodes.iter().map(|f| f.surface().to_string()).collect();
        assert_eq!(
            got_surfaces,
            vec!["す".to_string(), "ス".to_string(), "ｽ".to_string()]
        );
        Ok(())
    }

    // ひらがな、カタカナがすでにかな漢字辞書から提供されている場合でも、重複させない。
    #[test]
    fn test_default_terms_duplicated() -> anyhow::Result<()> {
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([(
                "す".to_string(),
                vec!["す".to_string(), "ス".to_string()],
            )])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(
                MarisaSystemUnigramLMBuilder::default()
                    .set_unique_words(20)
                    .set_total_words(19)
                    .build()?,
            ),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        let yomi = "す";
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(3, vec!["す".to_string()])])),
        );
        let nodes = got.node_list(3).unwrap();
        let got_surfaces: Vec<String> = nodes.iter().map(|f| f.surface().to_string()).collect();
        assert_eq!(
            got_surfaces,
            vec!["す".to_string(), "ス".to_string(), "ｽ".to_string()]
        );
        Ok(())
    }

    #[test]
    fn test_numeric_counter_variants() -> anyhow::Result<()> {
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(
                MarisaSystemUnigramLMBuilder::default()
                    .set_unique_words(20)
                    .set_total_words(19)
                    .build()?,
            ),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );

        let yomi = "ぜろひき";
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(12, vec![yomi.to_string()])])),
        );
        let nodes = got.node_list(12).unwrap();
        let got_surfaces: Vec<String> = nodes.iter().map(|f| f.surface().to_string()).collect();
        assert!(got_surfaces.contains(&"0匹".to_string()));
        assert!(got_surfaces.contains(&"０匹".to_string()));
        assert!(got_surfaces.contains(&"零匹".to_string()));

        let yomi2 = "516しゅうかん";
        let got2 = graph_builder.construct(
            yomi2,
            &SegmentationResult::new(BTreeMap::from([(18, vec![yomi2.to_string()])])),
        );
        let nodes2 = got2.node_list(18).unwrap();
        let got_surfaces2: Vec<String> = nodes2.iter().map(|f| f.surface().to_string()).collect();
        assert!(got_surfaces2.contains(&"516週間".to_string()));
        assert!(got_surfaces2.contains(&"５１６週間".to_string()));
        assert!(got_surfaces2.contains(&"五百十六週間".to_string()));

        let yomi3 = "にせんにじゅうろくしゅうかん";
        let got3 = graph_builder.construct(
            yomi3,
            &SegmentationResult::new(BTreeMap::from([(42, vec![yomi3.to_string()])])),
        );
        let nodes3 = got3.node_list(42).unwrap();
        let got_surfaces3: Vec<String> = nodes3.iter().map(|f| f.surface().to_string()).collect();
        assert!(got_surfaces3.contains(&"2026週間".to_string()));
        assert!(got_surfaces3.contains(&"２０２６週間".to_string()));
        assert!(got_surfaces3.contains(&"二千二十六週間".to_string()));

        let yomi4 = "3ぼん";
        let got4 = graph_builder.construct(
            yomi4,
            &SegmentationResult::new(BTreeMap::from([(7, vec![yomi4.to_string()])])),
        );
        let nodes4 = got4.node_list(7).unwrap();
        let got_surfaces4: Vec<String> = nodes4.iter().map(|f| f.surface().to_string()).collect();
        assert!(got_surfaces4.contains(&"3本".to_string()));
        assert!(got_surfaces4.contains(&"３本".to_string()));
        assert!(got_surfaces4.contains(&"三本".to_string()));

        let yomi5 = "じゅっぷん";
        let got5 = graph_builder.construct(
            yomi5,
            &SegmentationResult::new(BTreeMap::from([(15, vec![yomi5.to_string()])])),
        );
        let nodes5 = got5.node_list(15).unwrap();
        let got_surfaces5: Vec<String> = nodes5.iter().map(|f| f.surface().to_string()).collect();
        assert!(got_surfaces5.contains(&"10分".to_string()));
        assert!(got_surfaces5.contains(&"１０分".to_string()));
        assert!(got_surfaces5.contains(&"十分".to_string()));
        Ok(())
    }

    /// 数値複合語の LM スコア選択で、リテラルと <NUM> 正規化版の両方を検索し、
    /// スコアが良い方（値が小さい方）を採用することを確認する。
    #[test]
    fn test_numeric_compound_picks_better_score() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.set_unique_words(100);
        unigram_builder.set_total_words(1000);
        // リテラル "1日/1にち" は悪いスコア（高い値）
        unigram_builder.add("1日/1にち", 9.386);
        // 正規化版 "<NUM>日/<NUM>にち" は良いスコア（低い値）
        unigram_builder.add("<NUM>日/<NUM>にち", 2.123);

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([(
                "にち".to_string(),
                vec!["日".to_string()],
            )])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );

        let yomi = "1にち";
        let end_pos = yomi.len(); // 7 bytes: 1(1) + に(3) + ち(3)
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(end_pos, vec![yomi.to_string()])])),
        );
        let nodes = got.node_list(end_pos as i32).unwrap();
        let node_1nichi = nodes.iter().find(|n| n.surface() == "1日").unwrap();
        // 正規化版の良いスコア (2.123) が採用されるべき
        let (_word_id, score) = node_1nichi.word_id_and_score.unwrap();
        assert!(
            (score - 2.123_f32).abs() < 0.001,
            "Expected normalized score 2.123, got {}",
            score
        );
        Ok(())
    }

    /// かな数詞の読みで <NUM> 正規化版のスコアを使う場合はペナルティが乗り、
    /// 数字入力の読みでは乗らないことを確認する。
    #[test]
    fn test_kana_numeral_normalized_score_has_penalty() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.set_unique_words(100);
        unigram_builder.set_total_words(1000);
        unigram_builder.add("<NUM>回/<NUM>かい", 3.0);

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );

        let cost_of = |yomi: &str, surface: &str| -> f32 {
            let got = graph_builder.construct(
                yomi,
                &SegmentationResult::new(BTreeMap::from([(yomi.len(), vec![yomi.to_string()])])),
            );
            let nodes = got.node_list(yomi.len() as i32).unwrap();
            let node = nodes.iter().find(|n| n.surface() == surface).unwrap();
            // bigram の計算に使う値には、ペナルティを含めない
            assert!((node.word_id_and_score.unwrap().1 - 3.0).abs() < 0.001);
            got.get_node_cost(node)
        };

        let digit = cost_of("1000かい", "1000回");
        assert!((digit - 3.0).abs() < 0.001, "got {digit}");

        let kana = cost_of("せんかい", "1000回");
        assert!(
            (kana - (3.0 + KANA_NUMERAL_GENERALIZATION_PENALTY)).abs() < 0.001,
            "got {kana}"
        );
        Ok(())
    }

    /// リテラルのスコアが正規化版より良い場合は、リテラルが採用されることを確認する。
    #[test]
    fn test_numeric_compound_keeps_better_literal_score() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.set_unique_words(100);
        unigram_builder.set_total_words(1000);
        // リテラル "1日/1にち" は良いスコア（低い値）
        unigram_builder.add("1日/1にち", 2.0);
        // 正規化版 "<NUM>日/<NUM>にち" は悪いスコア（高い値）
        unigram_builder.add("<NUM>日/<NUM>にち", 9.0);

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([(
                "にち".to_string(),
                vec!["日".to_string()],
            )])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );

        let yomi = "1にち";
        let end_pos = yomi.len(); // 7 bytes: 1(1) + に(3) + ち(3)
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(end_pos, vec![yomi.to_string()])])),
        );
        let nodes = got.node_list(end_pos as i32).unwrap();
        let node_1nichi = nodes.iter().find(|n| n.surface() == "1日").unwrap();
        // リテラルの良いスコア (2.0) が採用されるべき
        let (_word_id, score) = node_1nichi.word_id_and_score.unwrap();
        assert!(
            (score - 2.0_f32).abs() < 0.001,
            "Expected literal score 2.0, got {}",
            score
        );
        Ok(())
    }

    /// 助数詞単漢字（"年/ねん" 等）が数字プレフィックスなしでも
    /// <NUM> 正規化版の LM スコアにフォールバックすることを確認する。
    #[test]
    fn test_counter_bare_kanji_lm_fallback() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.set_unique_words(100);
        unigram_builder.set_total_words(1000);
        unigram_builder.add("<NUM>年/<NUM>ねん", 3.5);

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([(
                "ねん".to_string(),
                vec!["年".to_string()],
            )])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );

        let yomi = "ねん";
        let end_pos = yomi.len(); // 6 bytes
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(end_pos, vec![yomi.to_string()])])),
        );
        let nodes = got.node_list(end_pos as i32).unwrap();
        let node_nen = nodes.iter().find(|n| n.surface() == "年").unwrap();
        let (_word_id, score) = node_nen.word_id_and_score.unwrap();
        assert!(
            (score - 3.5_f32).abs() < 0.001,
            "Expected <NUM> fallback score 3.5, got {}",
            score
        );
        Ok(())
    }

    /// 数字のあとのかなを数字にして、別の数を作らない
    #[test]
    fn test_number_is_not_joined_with_digit() -> anyhow::Result<()> {
        let dict = |yomi: &str, surfaces: &[&str]| {
            let surfaces = surfaces.iter().map(|it| it.to_string()).collect();
            (yomi.to_string(), surfaces)
        };
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([
                dict("に", &["二", "荷", "２", "2"]),
                dict("せん", &["千", "線"]),
            ])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(
                MarisaSystemUnigramLMBuilder::default()
                    .set_unique_words(20)
                    .set_total_words(19)
                    .build()?,
            ),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        let surfaces = |yomi: &str| {
            let got = graph_builder.construct(
                yomi,
                &SegmentationResult::new(BTreeMap::from([(yomi.len(), vec![yomi.to_string()])])),
            );
            let nodes = got.node_list(yomi.len() as i32).unwrap();
            nodes
                .iter()
                .map(|it| it.surface().to_string())
                .collect::<Vec<_>>()
        };
        let got = surfaces("9に");
        assert!(got.contains(&"9荷".to_string()), "{got:?}");
        for wrong in ["92", "9２", "９2", "９２", "9二", "九二"] {
            assert!(!got.contains(&wrong.to_string()), "{wrong} {got:?}");
        }
        // 「千」は数の位なので残す
        let got = surfaces("2せん");
        assert!(got.contains(&"2千".to_string()), "{got:?}");
        Ok(())
    }

    /// 打った数字の頻度を言語モデルから引く。辞書の先頭が数字以外の語なら、その語を優先する
    #[test]
    fn test_typed_number_uses_lm_score() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.set_unique_words(20).set_total_words(19);
        unigram_builder.add("14/14", 4.0);
        unigram_builder.add("110/110", 4.0);
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([
                ("14".to_string(), vec!["十四".to_string()]),
                ("110".to_string(), vec!["警察".to_string()]),
            ])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        for (yomi, expected) in [("14", Some(4.0)), ("110", None)] {
            let got = graph_builder.construct(
                yomi,
                &SegmentationResult::new(BTreeMap::from([(yomi.len(), vec![yomi.to_string()])])),
            );
            let nodes = got.node_list(yomi.len() as i32).unwrap();
            let node = nodes.iter().find(|it| it.surface() == yomi).unwrap();
            let score = node.word_id_and_score.map(|(_, score)| score);
            assert_eq!(score, expected, "{yomi}");
        }
        Ok(())
    }
}
