use std::collections::btree_map::BTreeMap;
use std::fmt::{Debug, Formatter};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use log::{error, trace};

use crate::graph::graph_builder::{UNKNOWN_NUMBER_COST, is_number, is_numeral};
use crate::graph::word_node::{BOS_TOKEN_KEY, EOS_TOKEN_KEY, WordNode};
use crate::lm::base::{SystemBigramLM, SystemUnigramLM};
use crate::lm::word_lookup::find_word;
use crate::user_side_data::user_data::UserData;

/// ノードコスト。
#[derive(Debug, Clone, Copy)]
pub(crate) struct NodeCost {
    /// 変換に使うコスト
    pub(crate) cost: f32,
    /// 学習データだけで計算したコスト。学習していない語では `None`
    pub(crate) user_cost: Option<f32>,
}

// 考えられる単語の列全てを含むようなグラフ構造
pub struct LatticeGraph<U: SystemUnigramLM, B: SystemBigramLM> {
    pub(crate) yomi: String,
    pub(crate) graph: BTreeMap<i32, Vec<WordNode>>,
    pub(crate) user_data: Arc<Mutex<UserData>>,
    pub(crate) system_unigram_lm: Rc<U>,
    pub(crate) system_bigram_lm: Rc<B>,
    /// Jelinek-Mercer スムージングによる未知 bigram コスト: -log₁₀(1 - λ)
    pub(crate) unknown_bigram_cost: f32,
    /// 左文脈があるとき、始点 (位置 0) のノードのさらに 1 つ前の単語。
    /// 先頭の単語の skip-bigram に使う
    pub(crate) node_before_start: Option<WordNode>,
    /// 左文脈があるときの BOS。始点からのコストを、文頭とみなした場合のコストと混ぜるために使う
    pub(crate) bos_for_context: Option<WordNode>,
}

impl<U: SystemUnigramLM, B: SystemBigramLM> Debug for LatticeGraph<U, B> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "LatticeGraph(yomi={}, graph={:?})",
            self.yomi, self.graph
        )
    }
}

impl<U: SystemUnigramLM, B: SystemBigramLM> LatticeGraph<U, B> {
    /// i文字目で終わるノードを探す
    pub fn node_list(&self, end_pos: i32) -> Option<&Vec<WordNode>> {
        self.graph.get(&end_pos)
    }

    // -1  0  1 2
    // BOS わ た し
    //     [  ][ ]
    //     [     ]
    pub(crate) fn get_prev_nodes(&self, node: &WordNode) -> Option<&Vec<WordNode>> {
        // ここの処理を簡単にするために BOS が入っている、のだとおもう。
        trace!("get_prev_nodes: {}", node.start_pos - 1);
        self.graph.get(&(node.start_pos))
    }

    /// 文頭 (BOS) の word_id。言語モデルに文頭がなければ `None`
    pub(crate) fn bos_word_id(&self) -> Option<i32> {
        // 左文脈がなければ、始点が BOS
        let bos = match &self.bos_for_context {
            Some(bos) => bos,
            None => self.graph.get(&0)?.first()?,
        };
        bos.word_id_and_score.map(|(word_id, _)| word_id)
    }

    pub(crate) fn get(&self, n: i32) -> Option<&Vec<WordNode>> {
        self.graph.get(&n)
    }

    // for debugging purpose
    #[allow(unused)]
    pub fn dump_position_dot(&self) -> String {
        let mut buf = String::new();
        buf += "digraph Lattice {\n";
        // start 及び end は、byte 数単位
        for (end_pos, nodes) in self.graph.iter() {
            for node in nodes {
                buf += &*format!(
                    r#"    {} -> "{}/{}"{}"#,
                    node.start_pos,
                    node.surface(),
                    node.yomi(),
                    "\n"
                );
                buf += &*format!(
                    r#"    "{}/{}" -> {}{}"#,
                    node.surface(),
                    node.yomi(),
                    end_pos,
                    "\n"
                );
            }
        }
        buf += &*"}\n".to_string();
        buf
    }

    fn is_match(s: &str, expected: &str) -> bool {
        expected.contains(s)
    }

    // for debugging purpose
    /// コストが各ノードおよびエッジについているかを出力する。
    /// graphviz の dot 形式で出力する。
    #[allow(unused)]
    pub fn dump_cost_dot(&self, expected: &str) -> String {
        let mut buf = String::new();
        buf += "digraph Lattice {\n";

        // start 及び end は、byte 数単位
        for (end_pos, nodes) in self.graph.iter() {
            for node in nodes {
                if Self::is_match(node.surface(), expected) {
                    buf += &*format!(
                        r#"    "{}/{}" [xlabel="{}"]{}"#,
                        node.surface(),
                        node.yomi(),
                        self.get_node_cost(node),
                        "\n"
                    );
                    if let Some(prev_nodes) = self.get_prev_nodes(node) {
                        for prev_node in prev_nodes {
                            if Self::is_match(prev_node.surface(), expected) {
                                buf += &*format!(
                                    r#"    "{}/{}" -> "{}/{}" [label="{}"]{}"#,
                                    prev_node.surface(),
                                    prev_node.yomi(),
                                    node.surface(),
                                    node.yomi(),
                                    self.get_edge_cost(prev_node, node),
                                    "\n"
                                );
                            }
                        }
                    } else {
                        error!("Missing previous nodes for {}", node);
                    }
                }
            }
        }
        buf += &*"}\n".to_string();
        buf
    }

    pub(crate) fn get_node_cost(&self, node: &WordNode) -> f32 {
        let user_data = self.user_data.lock().unwrap();
        self.get_node_cost_with_user_data(node, &user_data).cost
    }

    /// ロック済みの UserData を受け取るバージョン。
    /// resolve 内で一度だけロックを取り、ループ内ではこのメソッドを使うことで
    /// Mutex lock のオーバーヘッドを削減する。
    pub(crate) fn get_node_cost_with_user_data(
        &self,
        node: &WordNode,
        user_data: &UserData,
    ) -> NodeCost {
        let system_cost = self.get_system_node_cost(node);
        let user_cost = user_data.get_unigram_cost(node);
        NodeCost {
            // 学習データの確率は、学習した語の総数が増えるほど小さくなる。
            // 一度確定しただけの語が、学習する前より出にくくならないようにする。
            cost: match user_cost {
                Some(cost) if is_number(node.yomi()) => {
                    self.get_learned_number_cost(node, cost, user_data)
                }
                // 「第三」を 1 回確定しただけで、「田中さん」が「田中三」になるのを防ぐ。
                // 「第」のあとの「三」は、並びの学習で選ばれる
                Some(_) if self.is_numeral_in_sentence(node) => system_cost,
                Some(cost) => cost.min(system_cost),
                None => system_cost,
            },
            user_cost,
        }
    }

    /// 学習した数字のコスト。
    ///
    /// 数字を 1 回確定しただけで「3」がとても安くなると、「3い」が「3位」ではなく「3」「イ」に
    /// 分かれる。学習は「3」「３」「三」のどれにするかにだけ使い、打ったとおりの「3」は安くしない。
    fn get_learned_number_cost(
        &self,
        node: &WordNode,
        user_cost: f32,
        user_data: &UserData,
    ) -> f32 {
        let digits = node.yomi();
        let typed_cost = find_word(&*self.system_unigram_lm, digits, digits).map_or_else(
            || UNKNOWN_NUMBER_COST.min(self.system_unigram_lm.get_cost(0)),
            |(_, cost)| cost,
        );
        if node.surface() == digits {
            return typed_cost;
        }
        // 「三」を選んだあとも、「12/3」や「03-3」の一部は打ったとおりにする
        if self.is_next_to_number_symbol(node) {
            return self.get_system_node_cost(node);
        }
        let typed = WordNode::new(node.start_pos, digits, digits, None, false);
        let is_preferred =
            (user_data.get_unigram_cost(&typed)).is_none_or(|typed_cost| user_cost < typed_cost);
        if is_preferred {
            // 「3」「は」と違い、「３」「は」の並びは言語モデルにないので、その分も安くする
            typed_cost - self.unknown_bigram_cost - user_cost_order(user_cost)
        } else {
            self.get_system_node_cost(node)
        }
    }

    /// 「田中さん」の「三」や「今日に」の「2」のように、入力の一部のかなを 1 文字の数にした語かどうか
    fn is_numeral_in_sentence(&self, node: &WordNode) -> bool {
        let mut chars = node.surface().chars();
        matches!((chars.next(), chars.next()), (Some(c), None) if c.is_ascii_digit() || is_numeral(c))
            && !is_number(node.yomi())
            && node.yomi() != self.yomi
    }

    /// 「12/3」や「1e-3」「3x4」「3mg」の「3」のように、ほかの数字や英字とつながっている数字か、
    /// 「-3」「x=3」「3%」のように符号や演算子の付いた数字かどうか
    fn is_next_to_number_symbol(&self, node: &WordNode) -> bool {
        let is_symbol = |c: char| matches!(c, '-' | '+' | '.' | ',' | '/' | ':');
        let is_part = |c: char| c.is_ascii_alphanumeric();
        let start = node.start_pos as usize;
        let (Some(head), Some(tail)) = (
            self.yomi.get(..start),
            self.yomi.get(start + node.yomi().len()..),
        ) else {
            return false;
        };
        let is_sign = |c: char| matches!(c, '-' | '+' | '.' | '=' | '<' | '>' | '*' | '/');
        if head.ends_with(|c| is_sign(c) || matches!(c, '$' | '¥' | '#'))
            || tail.starts_with(|c| is_sign(c) || c == '%')
        {
            return true;
        }
        head.strip_suffix(is_symbol)
            .unwrap_or(head)
            .ends_with(is_part)
            || tail
                .strip_prefix(is_symbol)
                .unwrap_or(tail)
                .starts_with(is_part)
    }

    fn get_system_node_cost(&self, node: &WordNode) -> f32 {
        // 文頭と文末は必ず通るので、言語モデルになくても未知語として扱わない
        if matches!(node.key(), BOS_TOKEN_KEY | EOS_TOKEN_KEY) {
            return 0.0;
        }
        if let Some((_, system_unigram_cost)) = node.word_id_and_score {
            trace!("HIT!: {}, {}", node.key(), system_unigram_cost);
            system_unigram_cost + node.penalty
        } else if let Some(cost) = node.unknown_cost {
            cost.min(self.system_unigram_lm.get_cost(0)) + node.penalty
        } else if node.surface().len() < node.yomi().len()
            && !(node.yomi().starts_with(|c: char| c.is_ascii_digit())
                && node.surface().starts_with(is_numeral))
        {
            // 労働者災害補償保険法 のように、システム辞書には wikipedia から採録されているが,
            // 言語モデルには採録されていない場合,漢字候補を先頭に持ってくる。
            // つまり、変換後のほうが短くなるもののほうをコストを安くしておく。
            // 打った数字を漢数字にした語は、「0001」が「一」、「1000がすき」が「千が好き」に
            // なってしまうので、対象にしない。
            self.system_unigram_lm.get_cost(1) + node.penalty
        } else {
            self.system_unigram_lm.get_cost(0) + node.penalty
        }
    }

    pub(crate) fn get_edge_cost(&self, prev: &WordNode, node: &WordNode) -> f32 {
        let user_data = self.user_data.lock().unwrap();
        self.get_edge_cost_detail(
            (prev, self.get_node_cost_with_user_data(prev, &user_data)),
            (node, self.get_node_cost_with_user_data(node, &user_data)),
            user_data.get_bigram_cost(prev, node),
        )
        .0
    }

    /// エッジコストと既知 bigram かどうかを返す。
    /// リランキング用にコスト内訳を追跡するために使用する。
    ///
    /// 言語モデルの bigram コストは、2 語が並んで現れる確率 P(前の語, 今の語) から計算してある。
    /// ノードコストとそのまま足すと語の頻度を二重に数えるので、両方の unigram コストを引く。
    /// ノードコストと合わせて P(今の語 | 前の語) のコストになる。
    ///
    /// - `user_bigram_cost`: 学習データでの P(前の語, 今の語) のコスト
    pub(crate) fn get_edge_cost_detail(
        &self,
        (prev, prev_cost): (&WordNode, NodeCost),
        (node, node_cost): (&WordNode, NodeCost),
        user_bigram_cost: Option<f32>,
    ) -> (f32, bool) {
        let system_cost = self.get_system_edge_cost(prev, node);
        // 「3は」を 1 回確定しただけで、文頭の「3」がとても安くなるのを防ぐ
        if let Some(cost) = user_bigram_cost.filter(|_| !is_number(node.yomi())) {
            // 前の語の確率も学習データのものを使い、同じ母数どうしで割る
            let prev_cost = prev_cost.user_cost.unwrap_or(prev_cost.cost);
            let cost = cost - prev_cost - node_cost.cost;
            return (
                system_cost.map_or(cost, |system_cost| cost.min(system_cost)),
                true,
            );
        }
        match system_cost {
            Some(cost) => (cost, true),
            None => (self.unknown_bigram_cost, false),
        }
    }

    /// システム言語モデルに 2 語の並びがなければ `None`
    fn get_system_edge_cost(&self, prev: &WordNode, node: &WordNode) -> Option<f32> {
        let (prev_id, prev_cost) = prev.word_id_and_score?;
        let (node_id, node_cost) = node.word_id_and_score?;
        let cost = self.system_bigram_lm.get_edge_cost(prev_id, node_id)?;
        Some(cost - prev_cost - node_cost)
    }

    pub fn get_default_edge_cost(&self) -> f32 {
        self.unknown_bigram_cost
    }

    /// user_data のロックを取得する。
    /// resolve 時に一度だけロックを取り、ループ中は保持することで
    /// Mutex lock のオーバーヘッドを削減する。
    pub(crate) fn lock_user_data(&self) -> std::sync::MutexGuard<'_, UserData> {
        self.user_data.lock().unwrap()
    }
}

/// 「３」と「三」の両方を選んだことがあるときに、多く選んだほうを先にするための小さな値
fn user_cost_order(user_cost: f32) -> f32 {
    0.1 / (1.0 + user_cost.max(0.0))
}

#[cfg(test)]
mod tests {
    use crate::graph::candidate::Candidate;
    use crate::graph::word_node::WordNode;
    use crate::lm::system_bigram::MarisaSystemBigramLMBuilder;
    use crate::lm::system_unigram_lm::MarisaSystemUnigramLMBuilder;

    use super::*;

    fn setup_test_graph() -> anyhow::Result<
        LatticeGraph<
            crate::lm::system_unigram_lm::MarisaSystemUnigramLM,
            crate::lm::system_bigram::MarisaSystemBigramLM,
        >,
    > {
        // システムunigram言語モデルを構築
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.add("私/わたし", 1.5);
        unigram_builder.add("彼/かれ", 2.0);
        unigram_builder.set_total_words(100);
        unigram_builder.set_unique_words(50);
        let system_unigram_lm = unigram_builder.build()?;

        // システムbigram言語モデルを構築
        let mut bigram_builder = MarisaSystemBigramLMBuilder::default();
        bigram_builder.set_default_edge_cost(10.0);
        let unigram_map = system_unigram_lm.as_hash_map();
        let watashi_id = unigram_map.get("私/わたし").unwrap().0;
        let kare_id = unigram_map.get("彼/かれ").unwrap().0;
        bigram_builder.add(watashi_id, kare_id, 0.5);
        let system_bigram_lm = bigram_builder.build()?;

        // グラフを構築
        let mut graph = BTreeMap::new();
        graph.insert(0, vec![WordNode::create_bos()]);

        // "わたし" のノード
        let watashi_node = WordNode::new(0, "私", "わたし", Some((watashi_id, 1.5)), false);
        graph.insert(9, vec![watashi_node.clone()]);

        // "かれ" のノード
        let kare_node = WordNode::new(9, "彼", "かれ", Some((kare_id, 2.0)), false);
        graph.insert(18, vec![kare_node.clone()]);

        // "ひらがな" のノード（言語モデルにない）
        let hiragana_node = WordNode::new(18, "ひらがな", "ひらがな", None, true);
        graph.insert(30, vec![hiragana_node]);

        graph.insert(31, vec![WordNode::create_eos(30)]);

        let unknown_bigram_cost = system_bigram_lm.get_default_edge_cost();
        Ok(LatticeGraph {
            yomi: "わたしかれひらがな".to_string(),
            graph,
            user_data: Arc::new(Mutex::new(UserData::default())),
            system_unigram_lm: Rc::new(system_unigram_lm),
            system_bigram_lm: Rc::new(system_bigram_lm),
            unknown_bigram_cost,
            node_before_start: None,
            bos_for_context: None,
        })
    }

    /// 数字の学習は、表記を選ぶのにだけ使い、打ったとおりの数字は安くしない
    #[test]
    fn test_learned_number_cost() -> anyhow::Result<()> {
        let graph = setup_test_graph()?;
        let typed = WordNode::new(0, "3", "3", None, true);
        let fullwidth = WordNode::new(0, "３", "3", None, true);
        let learn = |surface: &str| {
            let word = Candidate::new("3", surface, 0.0);
            graph.user_data.lock().unwrap().record_entries(&[word]);
        };
        let typed_cost = graph.system_unigram_lm.get_cost(0).min(UNKNOWN_NUMBER_COST);

        learn("3");
        assert_eq!(graph.get_node_cost(&typed), typed_cost);
        // 文頭に「3」が来たことも、「3」を安くするのには使わない
        let bos = WordNode::create_bos();
        assert_eq!(
            graph.get_edge_cost(&bos, &typed),
            graph.get_default_edge_cost()
        );

        // 1 回ずつなら、打ったとおりにする。「３」を多く選んだら「３」を優先する
        learn("３");
        assert!(graph.get_node_cost(&fullwidth) >= graph.get_node_cost(&typed));
        learn("３");
        assert!(graph.get_node_cost(&fullwidth) < graph.get_node_cost(&typed));
        Ok(())
    }

    /// 「三」を選んでも、記号でつながった数字と、文の中のかなには使わない
    #[test]
    fn test_learned_numeral_scope() -> anyhow::Result<()> {
        let mut graph = setup_test_graph()?;
        let user_data = graph.user_data.clone();
        let learn = |yomi: &str, surface: &str| {
            let word = Candidate::new(yomi, surface, 0.0);
            user_data.lock().unwrap().record_entries(&[word]);
        };
        let mut is_learned = |sentence: &str, yomi: &str, surface: &str| {
            graph.yomi = sentence.to_string();
            let start = sentence.rfind(yomi).unwrap() as i32;
            let node = WordNode::new(start, surface, yomi, None, true);
            graph.get_node_cost(&node) < graph.get_system_node_cost(&node)
        };

        learn("3", "三");
        assert!(is_learned("3", "3", "三"));
        assert!(is_learned("3つ", "3", "三"));
        for sentence in [
            "12/3", "03-3", "10:3", "1,3", "1.3", "1e-3", "1e+3", "3e-5", "3x4", "3mg", "-3", "+3",
            "x=3", "3%",
        ] {
            assert!(!is_learned(sentence, "3", "三"), "{sentence}");
        }

        for (yomi, surface) in [("さん", "三"), ("に", "2"), ("さん", "さん")] {
            learn(yomi, surface);
        }
        assert!(is_learned("さん", "さん", "三"));
        assert!(!is_learned("たなかさん", "さん", "三"));
        assert!(!is_learned("きょうに", "に", "2"));
        assert!(is_learned("たなかさん", "さん", "さん"));
        Ok(())
    }

    #[test]
    fn test_get_node_cost_system_score() -> anyhow::Result<()> {
        let graph = setup_test_graph()?;
        let watashi_node = graph.node_list(9).unwrap().first().unwrap();

        let cost = graph.get_node_cost(watashi_node);
        assert_eq!(cost, 1.5); // システム辞書のスコア

        Ok(())
    }

    #[test]
    fn test_get_node_cost_unknown_word() -> anyhow::Result<()> {
        let graph = setup_test_graph()?;
        let hiragana_node = graph.node_list(30).unwrap().first().unwrap();

        let cost = graph.get_node_cost(hiragana_node);
        // 言語モデルにない単語はデフォルトコスト
        // ひらがなはsurface.len() >= yomi.len() なので get_cost(0)
        let expected_cost = graph.system_unigram_lm.get_cost(0);
        assert_eq!(cost, expected_cost);

        Ok(())
    }

    #[test]
    fn test_get_node_cost_user_score_priority() -> anyhow::Result<()> {
        let graph = setup_test_graph()?;
        let watashi_node = graph.node_list(9).unwrap().first().unwrap();

        // ユーザースコアを記録
        graph
            .user_data
            .lock()
            .unwrap()
            .record_entries(&[Candidate::new("わたし", "私", 0.1)]);

        let cost = graph.get_node_cost(watashi_node);
        // ユーザースコアが優先されることを確認（システムスコアより低いはず）
        assert!(cost < 1.5); // システムスコアは1.5

        Ok(())
    }

    #[test]
    fn test_get_edge_cost_system_bigram() -> anyhow::Result<()> {
        let graph = setup_test_graph()?;
        let watashi_node = graph.node_list(9).unwrap().first().unwrap();
        let kare_node = graph.node_list(18).unwrap().first().unwrap();

        let cost = graph.get_edge_cost(watashi_node, kare_node);
        // 言語モデルの bigram コスト (0.5) から、両方の unigram コスト (1.5 と 2.0) を引いた値
        assert!((cost - (0.5 - 1.5 - 2.0)).abs() < 0.1, "{cost}"); // 量子化の誤差を考慮

        // ノードコストと合わせると P(彼 | 私) のコストになる
        let total = cost + graph.get_node_cost(kare_node);
        assert!((total - (0.5 - 1.5)).abs() < 0.1, "{total}");

        Ok(())
    }

    /// 学習した並びも、学習データの中での P(今の語 | 前の語) のコストになること
    #[test]
    fn test_get_edge_cost_user_bigram() -> anyhow::Result<()> {
        let graph = setup_test_graph()?;
        let kare_node = graph.node_list(18).unwrap().first().unwrap();
        let hiragana_node = graph.node_list(30).unwrap().first().unwrap();

        {
            let mut user_data = graph.user_data.lock().unwrap();
            let kare = Candidate::new("かれ", "彼", 0.0);
            // 「彼」のあとは、10 回のうち 9 回が「ひらがな」
            for _ in 0..9 {
                user_data
                    .record_entries(&[kare.clone(), Candidate::new("ひらがな", "ひらがな", 0.0)]);
            }
            user_data.record_entries(&[kare]);
        }

        let total =
            graph.get_edge_cost(kare_node, hiragana_node) + graph.get_node_cost(hiragana_node);
        // 単語と並びの総数の違いの分だけ、-log10(0.9) からずれる
        assert!((0.0..0.5).contains(&total), "{total}");

        Ok(())
    }

    /// ほかの語をたくさん学習したあとで 1 回だけ確定した語が、学習前より出にくくならないこと
    #[test]
    fn test_learning_never_raises_cost() -> anyhow::Result<()> {
        let graph = setup_test_graph()?;
        let watashi_node = graph.node_list(9).unwrap().first().unwrap();
        let kare_node = graph.node_list(18).unwrap().first().unwrap();
        let node_before = graph.get_node_cost(kare_node);
        let edge_before = graph.get_edge_cost(watashi_node, kare_node);

        {
            let mut user_data = graph.user_data.lock().unwrap();
            let watashi = Candidate::new("わたし", "私", 0.0);
            for _ in 0..10000 {
                user_data.record_entries(std::slice::from_ref(&watashi));
            }
            user_data.record_entries(&[watashi, Candidate::new("かれ", "彼", 0.0)]);
        }

        assert!(graph.get_node_cost(kare_node) <= node_before);
        assert!(graph.get_edge_cost(watashi_node, kare_node) <= edge_before);

        Ok(())
    }

    #[test]
    fn test_get_edge_cost_default() -> anyhow::Result<()> {
        let graph = setup_test_graph()?;
        let kare_node = graph.node_list(18).unwrap().first().unwrap();
        let hiragana_node = graph.node_list(30).unwrap().first().unwrap();

        let cost = graph.get_edge_cost(kare_node, hiragana_node);
        // 言語モデルに登録されていないエッジはデフォルトコスト
        assert_eq!(cost, 10.0);

        Ok(())
    }

    // TODO: ユーザーバイグラムスコアのテストを追加
    // BiGramUserStats の API を直接使用する必要がある

    #[test]
    fn test_get_prev_nodes() -> anyhow::Result<()> {
        let graph = setup_test_graph()?;
        let kare_node = graph.node_list(18).unwrap().first().unwrap();

        let prev_nodes = graph.get_prev_nodes(kare_node).unwrap();
        assert_eq!(prev_nodes.len(), 1);
        assert_eq!(prev_nodes[0].surface(), "私");

        Ok(())
    }

    #[test]
    fn test_node_list() -> anyhow::Result<()> {
        let graph = setup_test_graph()?;

        assert!(graph.node_list(0).is_some()); // BOS
        assert!(graph.node_list(9).is_some()); // わたし
        assert!(graph.node_list(18).is_some()); // かれ
        assert!(graph.node_list(30).is_some()); // ひらがな
        assert!(graph.node_list(31).is_some()); // EOS
        assert!(graph.node_list(100).is_none()); // 存在しない位置

        Ok(())
    }

    #[test]
    fn test_get_node_cost_kanji_shortening_bonus() -> anyhow::Result<()> {
        let _graph = setup_test_graph()?;

        // 変換後のほうが短くなる単語を追加（漢字変換）
        let mut graph_with_kanji = setup_test_graph()?;
        let kanji_node = WordNode::new(
            0,
            "労働者災害補償保険法",                   // 33バイト
            "ろうどうしゃさいがいほしょうほけんほう", // 63バイト
            None,                                     // 言語モデルにない
            false,
        );
        graph_with_kanji.graph.insert(63, vec![kanji_node.clone()]);

        let cost = graph_with_kanji.get_node_cost(&kanji_node);
        // surface.len() < yomi.len() なので get_cost(1)
        let expected_cost = graph_with_kanji.system_unigram_lm.get_cost(1);
        assert_eq!(cost, expected_cost);

        Ok(())
    }
}
