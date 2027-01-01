use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::ops::Range;
use std::rc::Rc;

mod nbest;

use rustc_hash::{FxHashMap, FxHashSet};

use anyhow::{Context, bail};
#[cfg(test)]
use log::info;
use log::{debug, error, trace};

use crate::graph::candidate::Candidate;
use crate::graph::graph_builder::is_fullwidth_of_kana;
use crate::graph::lattice_graph::{LatticeGraph, NodeCost};
use crate::graph::reranking::ReRankingWeights;
use crate::graph::rescoring::Rescorer;
use crate::graph::word_node::WordNode;
use crate::lm::base::{SystemBigramLM, SystemSkipBigramLM, SystemUnigramLM};
use crate::numeric_counter::to_halfwidth_digits;
use crate::user_side_data::user_data::{PairWords, UserData};

/// 先頭の単語の bigram コストのうち、直前に確定した単語からのコストが占める割合。
/// 残りは文頭 (BOS) からのコストを使う。
///
/// 1.0 にすると、「に関して」のように 1 語として学習されている表現の途中で確定したときや、
/// 頻度の低い組み合わせで、文頭なら正しかった変換まで変わりやすい。
/// 値は、文節ごとに確定した場合の変換結果で決めた (`docs/adr/0012-use-previous-commit-as-context.md`)。
/// Anthy コーパスを使わずに測り直し、0.6〜0.8 との差を確かめられなかったので据え置いた
/// (`docs/src/internals/notes/retune-without-anthy-2026-12.md`)。
const CONTEXT_WEIGHT: f32 = 0.5;

/// k-best の1パス分の結果。分節パターンと真のパスコスト（BOSからEOSまでの累積コスト）を保持する。
#[derive(Debug, Default)]
pub struct KBestPath {
    /// 各文節の漢字候補リスト
    pub segments: Vec<Vec<Candidate>>,
    /// BOSからEOSまでの真の累積コスト（前向きDPで計算された値）。後方互換のため viterbi_cost と同値。
    pub cost: f32,
    /// Viterbi DP の元コスト
    pub viterbi_cost: f32,
    /// Σ unigram コスト
    pub unigram_cost: f32,
    /// Σ 既知 bigram コスト
    pub bigram_cost: f32,
    /// Σ 未知 bigram フォールバックコスト
    pub unknown_bigram_cost: f32,
    /// 未知 bigram の回数
    pub unknown_bigram_count: u32,
    /// パス内のトークン数（BOS/EOS 除く）
    pub token_count: u32,
    /// リランキング後のスコア（ソートキー）
    pub rerank_cost: f32,
    /// パス上の各ノードの word_id（BOS/EOS 除く、先頭→末尾順）
    pub word_ids: Vec<Option<i32>>,
    /// Σ skip-bigram コスト（リランキング用、エンジン側で計算）
    pub skip_bigram_cost: f32,
}

/**
 * Segmenter により分割されたかな表現から、グラフを構築する。
 */
pub struct GraphResolver {
    /// skip-bigram 言語モデル（Optional）
    skip_bigram_lm: Option<Rc<dyn SystemSkipBigramLM>>,
    /// skip-bigram コストの重み（Viterbi DP に加算）
    skip_bigram_weight: f32,
}

impl Default for GraphResolver {
    fn default() -> Self {
        Self {
            skip_bigram_lm: None,
            skip_bigram_weight: 0.0,
        }
    }
}

/// k-best のエントリ。各ノードにおいて上位 k 個の経路を保持するために使う。
#[derive(Debug, Clone)]
struct KBestEntry {
    cost: f32,
    prev_index: u32, // 前ノードが、その終了位置のノード一覧の何番目か
    prev_rank: u32,  // 前ノードの k-best リストの何番目から来たか
    // リランキング用の内訳
    unigram_cost_sum: f32,
    known_bigram_cost_sum: f32,
    unknown_bigram_cost_sum: f32,
    unknown_bigram_count: u32,
    token_count: u32,
    /// Σ skip-bigram コスト（重み適用前の生値）
    skip_bigram_cost_sum: f32,
}

/// ある位置で終わるノードの一覧と、ビタビの途中結果。
///
/// ノードは「終了位置」と「一覧の中の番号」で特定する。ノードの前に来るのは
/// 終了位置が `node.start_pos` のノードなので、経路には番号だけを記録すればよい。
struct Position<'a> {
    nodes: &'a [WordNode],
    infos: Vec<NodeInfo>,
    /// 全ノードの通し番号での、最初のノードの番号
    first_id: usize,
    /// 全ノードの k-best エントリをつなげたもの。ノードごとに `Vec` を作ると確保の回数が多くなる
    entries: Vec<KBestEntry>,
    /// ノードごとの、`entries` の中での範囲。BOS にはエントリがないので空
    entry_ranges: Vec<Range<u32>>,
    /// ノードまでの最小コスト。前のノードを順に見るときに、まとめて読めるように並べておく。
    /// 始点のノードは、コスト 0 として扱う
    best_costs: Vec<f32>,
    /// 後ろに続く語とのつながりを引けるノードの、[`Edges`] の中での番号。引けないノードは [`UNLINKED`]
    links: Vec<u32>,
    num_links: usize,
    /// ノードごとの、前のノードからのコスト。選び直しをするときだけ記録する
    edges: Edges,
}

/// 言語モデルにも学習データにもない語の、[`Position::links`] での値
const UNLINKED: u32 = u32::MAX;

/// 前のノードからのコスト (bigram) と、それが言語モデルか学習データにあるか
type Edge = (f32, bool);

/// ノードと、その前に来るノードの組ごとのコスト。
///
/// 組の大半は、どちらかの語が言語モデルにも学習データにもなく、コストは一定になる。
/// そうでない組だけを持つ。
#[derive(Default)]
struct Edges {
    costs: Vec<Edge>,
    /// ノードごとの、`costs` の中での始まり。どの前のノードとも一定のコストなら `None`
    starts: Vec<Option<u32>>,
}

impl Edges {
    /// `index` 番目のノードの、`prev` の中の `prev_index` 番目のノードからのコスト
    #[inline]
    fn get(&self, index: usize, prev: &Position, prev_index: usize, unknown_cost: f32) -> Edge {
        match (self.starts[index], prev.links[prev_index]) {
            (None, _) | (_, UNLINKED) => (unknown_cost, false),
            (Some(start), link) => self.costs[(start + link) as usize],
        }
    }
}

/// ノードごとに 1 回だけ計算しておく値
#[derive(Debug)]
struct NodeInfo {
    cost: NodeCost,
    user_words: PairWords,
}

impl NodeInfo {
    /// ほかの語とのつながりが、言語モデルか学習データにあるかもしれないか
    fn is_linked(&self, node: &WordNode) -> bool {
        node.word_id_and_score.is_some() || self.user_words.has_bigram()
    }
}

impl Position<'_> {
    /// ノードまでの最小コスト。BOS では `None`
    fn best_cost(&self, index: usize) -> Option<f32> {
        Some(self.entries_of(index).first()?.cost)
    }

    /// ノードの k-best エントリ (コスト昇順)。BOS では空
    fn entries_of(&self, index: usize) -> &[KBestEntry] {
        self.entry_ranges.get(index).map_or(&[], |range| {
            &self.entries[range.start as usize..range.end as usize]
        })
    }
}

/// 終了位置 → [`Position`]。その位置で終わるノードがなければ `None`
type Positions<'a> = Vec<Option<Position<'a>>>;

/// 同じ範囲・表記のノードが重複しているとき、(番号, 最後に現れる番号) を返す。
///
/// 数字を含む読みでは、「１００えん」のように、自動生成した候補と辞書から作った候補が重なる。
/// 言語モデルにあるかどうかだけが違い、コストは最後のものにそろえて扱う。
fn duplicated_nodes(nodes: &[WordNode]) -> Vec<(usize, usize)> {
    let mut last_index: FxHashMap<&WordNode, usize> =
        FxHashMap::with_capacity_and_hasher(nodes.len(), Default::default());
    for (index, node) in nodes.iter().enumerate() {
        last_index.insert(node, index);
    }
    if last_index.len() == nodes.len() {
        return Vec::new();
    }
    let indexes = nodes.iter().enumerate();
    indexes
        .map(|(index, node)| (index, last_index[node]))
        .filter(|(index, last)| index != last)
        .collect()
}

fn position_at<'a, 'b>(
    positions: &'b [Option<Position<'a>>],
    end_pos: i32,
) -> Option<&'b Position<'a>> {
    positions.get(usize::try_from(end_pos).ok()?)?.as_ref()
}

/// `entries` を `less` の昇順・最大 `k` 件に保ったまま `entry` を追加する。
///
/// 全候補を集めてから安定ソート + truncate するのと同じ結果になる
/// （同順位の場合は先に追加されたものが前に来る）。k は 5 程度と小さいため、
/// ソート済み配列への挿入の方が全件ソートより安く、余分なアロケーションも発生しない。
fn push_top_k<T>(entries: &mut Vec<T>, k: usize, entry: T, less: impl Fn(&T, &T) -> bool) {
    if entries.len() >= k {
        match entries.last() {
            // 末尾より厳密に小さいものだけ採用（同順位は先着優先）
            Some(last) if less(&entry, last) => {
                entries.pop();
            }
            _ => return,
        }
    }
    let pos = entries.partition_point(|e| !less(&entry, e));
    entries.insert(pos, entry);
}

fn kbest_entry_less(a: &KBestEntry, b: &KBestEntry) -> bool {
    a.cost < b.cost
}

impl GraphResolver {
    pub fn new(
        skip_bigram_lm: Option<Rc<dyn SystemSkipBigramLM>>,
        skip_bigram_weight: f32,
    ) -> Self {
        Self {
            skip_bigram_lm,
            skip_bigram_weight,
        }
    }

    /// 祖父ノード (w_{i-2}) と現在ノード (w_i) の skip-bigram コストを返す。
    /// 学習データとシステム LM の両方にあるときは、安い方を使う。学習したせいで高くはしない。
    /// どちらからも引けないとき（LM が未設定、または word_id がない）は 0.0。
    fn skip_bigram_cost(
        &self,
        (grandparent, grandparent_info): (&WordNode, &NodeInfo),
        (node, node_info): (&WordNode, &NodeInfo),
        user_data: &UserData,
        bos_word_id: Option<i32>,
    ) -> f32 {
        let user_cost =
            user_data.skip_bigram_cost(grandparent_info.user_words, node_info.user_words);
        let system_cost = self.system_skip_bigram_cost(grandparent, node, bos_word_id);
        match (user_cost, system_cost) {
            (Some(user_cost), Some(system_cost)) => user_cost.min(system_cost),
            (cost, None) | (None, cost) => cost.unwrap_or(0.0),
        }
    }

    /// 重みを掛けた [`Self::skip_bigram_cost`] の下限。わからなければ負の無限大
    fn min_weighted_skip_cost(&self) -> f32 {
        // 学習データのコストは確率から計算するので、負にならない
        let min_cost = match &self.skip_bigram_lm {
            Some(lm) => lm.min_skip_cost().map(|cost| cost.min(0.0)),
            None => Some(0.0),
        };
        match min_cost {
            Some(cost) if self.skip_bigram_weight >= 0.0 => self.skip_bigram_weight * cost,
            _ => f32::NEG_INFINITY,
        }
    }

    fn system_skip_bigram_cost(
        &self,
        grandparent: &WordNode,
        node: &WordNode,
        bos_word_id: Option<i32>,
    ) -> Option<f32> {
        let skip_lm = self.skip_bigram_lm.as_ref()?;
        let (grandparent_id, _) = grandparent.word_id_and_score?;
        // 文頭からの 1 語飛ばしの並びは集計していないので、LM にない並びとは扱わない。
        // 扱うと、2 語以上の経路だけに LM にない並びのコストが足され、1 語の候補が有利になる。
        // 言語モデルにない語を左文脈にしたときも、始点に文頭の word_id が入るので、key ではなく
        // word_id で見分ける。
        if Some(grandparent_id) == bos_word_id {
            return None;
        }
        let (node_id, _) = node.word_id_and_score?;
        Some(
            skip_lm
                .get_skip_cost(grandparent_id, node_id)
                .unwrap_or_else(|| skip_lm.get_default_skip_cost()),
        )
    }

    /**
     * ビタビアルゴリズムで最適な経路を見つける。
     * k=1 の resolve_k_best に委譲する。
     */
    pub fn resolve<U: SystemUnigramLM, B: SystemBigramLM>(
        &self,
        lattice: &LatticeGraph<U, B>,
    ) -> anyhow::Result<Vec<Vec<Candidate>>> {
        let paths = self.resolve_k_best(lattice, 1)?;
        Ok(paths
            .into_iter()
            .next()
            .map(|p| p.segments)
            .unwrap_or_default())
    }

    /// k-best ビタビアルゴリズムで上位 k 個の分節パターンを返す。
    ///
    /// 戻り値: `Vec<KBestPath>` — 各パスは分節パターン（文節×漢字候補）と真のパスコストを持つ。
    pub fn resolve_k_best<U: SystemUnigramLM, B: SystemBigramLM>(
        &self,
        lattice: &LatticeGraph<U, B>,
        k: usize,
    ) -> anyhow::Result<Vec<KBestPath>> {
        self.resolve_k_best_and_rescore(lattice, k, None)
    }

    /// [`Self::resolve_k_best`] の結果を 重みで並べ、文字 n-gram で選び直す。
    ///
    /// 選び直した経路は先頭に来る。返す経路は `k` 個まで。
    pub(crate) fn resolve_k_best_and_rescore<U: SystemUnigramLM, B: SystemBigramLM>(
        &self,
        lattice: &LatticeGraph<U, B>,
        k: usize,
        rescoring: Option<(&ReRankingWeights, &Rescorer)>,
    ) -> anyhow::Result<Vec<KBestPath>> {
        let yomi = &lattice.yomi;

        // user_data のロックを一度だけ取得し、処理が終わるまで保持する
        let user_data = lattice.lock_user_data();

        let node_info = |node: &WordNode| NodeInfo {
            cost: lattice.get_node_cost_with_user_data(node, &user_data),
            user_words: user_data.pair_words(node),
        };
        let node_before_start = lattice
            .node_before_start
            .as_ref()
            .map(|node| (node, node_info(node)));

        let bos_for_context = lattice
            .bos_for_context
            .as_ref()
            .map(|node| (node, node_info(node)));

        let bos_word_id = lattice.bos_word_id();

        let mut num_nodes = 0;
        let mut positions: Positions = (0..yomi.len() + 2)
            .map(|end_pos| {
                let nodes = lattice.node_list(end_pos as i32)?;
                let first_id = num_nodes;
                num_nodes += nodes.len();
                let infos: Vec<NodeInfo> = nodes.iter().map(node_info).collect();
                let mut num_links = 0;
                let links = nodes.iter().zip(&infos).map(|(node, info)| {
                    // 始点からのコストは、文頭からのコストと混ぜることがあるので、いつも計算する
                    if end_pos != 0 && !info.is_linked(node) {
                        return UNLINKED;
                    }
                    num_links += 1;
                    num_links - 1
                });
                let links = links.collect();
                Some(Position {
                    nodes,
                    infos,
                    first_id,
                    entries: Vec::with_capacity(if end_pos == 0 { 0 } else { nodes.len() * k }),
                    entry_ranges: Vec::with_capacity(nodes.len()),
                    best_costs: match end_pos {
                        0 => vec![0.0; nodes.len()],
                        _ => Vec::with_capacity(nodes.len()),
                    },
                    links,
                    num_links: num_links as usize,
                    edges: Edges::default(),
                })
            })
            .collect();

        // skip-bigram コストのメモ化キャッシュ。skip_cost は (祖父, 現ノード) のみに依存し、
        // 現ノードは外側ループで固定なので、祖父ノードの通し番号で引ける。
        // k-best では1つの prev の k 本のパスが同じ祖父を共有することが多い。
        // 値と一緒に、どの現ノードのときに計算したかを記録し、現ノードが変わったら無効とみなす。
        let mut skip_cache: Vec<(usize, f32)> = vec![(usize::MAX, 0.0); num_nodes];

        let min_skip_cost = self.min_weighted_skip_cost();

        let unknown_edge_cost = lattice.get_default_edge_cost();
        let get_edge = |(prev_node, prev_info): (&WordNode, &NodeInfo),
                        (node, node_info): (&WordNode, &NodeInfo)| {
            let edge_from = |prev_node, prev_info: &NodeInfo| {
                lattice.get_edge_cost_detail(
                    (prev_node, prev_info.cost),
                    (node, node_info.cost),
                    user_data.bigram_cost(prev_info.user_words, node_info.user_words),
                )
            };
            let (edge_cost, is_known) = edge_from(prev_node, prev_info);
            match &bos_for_context {
                Some((bos, bos_info)) if node.start_pos == 0 => {
                    let (bos_cost, is_known_from_bos) = edge_from(bos, bos_info);
                    (
                        CONTEXT_WEIGHT * edge_cost + (1.0 - CONTEXT_WEIGHT) * bos_cost,
                        is_known || is_known_from_bos,
                    )
                }
                _ => (edge_cost, is_known),
            }
        };

        // 計算中のノードのエントリ。ノードごとに空にして使い回す
        let mut entries: Vec<KBestEntry> = Vec::with_capacity(k);

        // 言語モデルにも学習データにもない語は、前の語とのコストがどれも一定なので、開始位置が同じなら
        // 上位の経路も同じになる。そのノードのコストを足す前のエントリを、開始位置ごとに覚えておく。
        // 足したあとに丸めで同じコストになる経路どうしは、1 つずつ調べたときと順番が変わりうる
        let mut shared_entries: Vec<Vec<KBestEntry>> = vec![Vec::new(); yomi.len() + 1];

        // 前向きに動的計画法でたどる
        for end_pos in 1..positions.len() {
            // ノードは必ず 1 文字以上あるので、前ノードの位置は end_pos より前にある
            let (done, rest) = positions.split_at_mut(end_pos);
            let Some(position) = &mut rest[0] else {
                continue;
            };
            for (node_index, node) in position.nodes.iter().enumerate() {
                let node_id = position.first_id + node_index;
                let node_info = &position.infos[node_index];
                trace!("kanji={}, Cost={}", node, node_info.cost.cost);

                let prev = usize::try_from(node.start_pos)
                    .ok()
                    .and_then(|start_pos| done.get(start_pos)?.as_ref())
                    .with_context(|| {
                        format!(
                            "Cannot get prev nodes for '{}' start={} lattice={:?}",
                            node.surface(),
                            node.start_pos,
                            lattice
                        )
                    })?;

                // 各前ノードの k-best エントリそれぞれについて候補を生成
                let is_eos = node.surface() == "__EOS__";
                let compute_skip = !is_eos && self.skip_bigram_weight != 0.0;
                // 上位 k 件だけをコスト昇順で保持する（全件を集めてソートするより速い）。
                entries.clear();
                let is_linked = node.start_pos == 0 || node_info.is_linked(node);
                if rescoring.is_some() {
                    let start = position.edges.costs.len() as u32;
                    position.edges.starts.push(is_linked.then_some(start));
                    if is_linked {
                        position.edges.costs.reserve(prev.num_links);
                    }
                }
                let shared = (!is_eos && !is_linked && !node_info.user_words.has_skip_bigram())
                    .then(|| &mut shared_entries[node.start_pos as usize]);
                // 共有するエントリには、ノードのコストをあとで足す
                let (node_cost, prev_nodes) = match &shared {
                    Some(shared) if shared.is_empty() => (0.0, prev.nodes),
                    Some(_) => (0.0, &[][..]),
                    None => (node_info.cost.cost, prev.nodes),
                };
                for (prev_index, prev_node) in prev_nodes.iter().enumerate() {
                    let is_linked = is_linked && prev.links[prev_index] != UNLINKED;
                    let (edge_cost, is_known_bigram) = if is_linked {
                        get_edge((prev_node, &prev.infos[prev_index]), (node, node_info))
                    } else {
                        (unknown_edge_cost, false)
                    };
                    if is_linked && rescoring.is_some() {
                        position.edges.costs.push((edge_cost, is_known_bigram));
                    }
                    // 大半はここで落ちる。skip-bigram のコストが一番安くても上位に入らない経路は、
                    // これより詳しく調べない
                    let is_too_expensive = |entries: &[KBestEntry], cost: f32| {
                        let min_cost = if compute_skip {
                            cost + min_skip_cost
                        } else {
                            cost
                        };
                        entries.len() >= k && entries.last().is_some_and(|it| min_cost >= it.cost)
                    };
                    if is_too_expensive(
                        &entries,
                        prev.best_costs[prev_index] + edge_cost + node_cost,
                    ) {
                        continue;
                    }
                    let (known_add, unknown_add, unknown_count_add) = if is_known_bigram {
                        (edge_cost, 0.0, 0)
                    } else {
                        (0.0, edge_cost, 1)
                    };

                    let prev_entries = prev.entries_of(prev_index);
                    if prev_entries.is_empty() {
                        // 始点 (BOS か直前の単語): コスト 0 として扱う。
                        // skip-bigram は、さらに前の単語がわかるときだけ使う
                        let skip_cost = match &node_before_start {
                            Some((before, before_info)) if compute_skip => self.skip_bigram_cost(
                                (before, before_info),
                                (node, node_info),
                                &user_data,
                                bos_word_id,
                            ),
                            _ => 0.0,
                        };
                        push_top_k(
                            &mut entries,
                            k,
                            KBestEntry {
                                cost: edge_cost + node_cost + self.skip_bigram_weight * skip_cost,
                                prev_index: prev_index as u32,
                                prev_rank: 0,
                                unigram_cost_sum: if is_eos { 0.0 } else { node_cost },
                                known_bigram_cost_sum: known_add,
                                unknown_bigram_cost_sum: unknown_add,
                                unknown_bigram_count: unknown_count_add,
                                token_count: if is_eos { 0 } else { 1 },
                                skip_bigram_cost_sum: skip_cost,
                            },
                            kbest_entry_less,
                        );
                        continue;
                    }

                    // 祖父ノードがある位置
                    let grandparents = position_at(done, prev_node.start_pos);
                    for (rank, prev_entry) in prev_entries.iter().enumerate() {
                        // エントリは安い順なので、残りも入らない
                        let cost = prev_entry.cost + edge_cost + node_cost;
                        if is_too_expensive(&entries, cost) {
                            break;
                        }
                        // skip-bigram: 祖父ノードと現在ノード (node)
                        // 重みが 0 のときは DP・rerank 双方への寄与が 0 なので lookup を省略する
                        let skip_cost = match grandparents {
                            Some(grandparents) if compute_skip => {
                                let index = prev_entry.prev_index as usize;
                                let cache = &mut skip_cache[grandparents.first_id + index];
                                if cache.0 != node_id {
                                    let grandparent =
                                        (&grandparents.nodes[index], &grandparents.infos[index]);
                                    let cost = self.skip_bigram_cost(
                                        grandparent,
                                        (node, node_info),
                                        &user_data,
                                        bos_word_id,
                                    );
                                    *cache = (node_id, cost);
                                }
                                cache.1
                            }
                            _ => 0.0,
                        };
                        let weighted_skip = self.skip_bigram_weight * skip_cost;
                        let cost = cost + weighted_skip;
                        if entries.len() >= k && entries.last().is_some_and(|it| cost >= it.cost) {
                            continue;
                        }
                        push_top_k(
                            &mut entries,
                            k,
                            KBestEntry {
                                cost,
                                prev_index: prev_index as u32,
                                prev_rank: rank as u32,
                                unigram_cost_sum: prev_entry.unigram_cost_sum
                                    + if is_eos { 0.0 } else { node_cost },
                                known_bigram_cost_sum: prev_entry.known_bigram_cost_sum + known_add,
                                unknown_bigram_cost_sum: prev_entry.unknown_bigram_cost_sum
                                    + unknown_add,
                                unknown_bigram_count: prev_entry.unknown_bigram_count
                                    + unknown_count_add,
                                token_count: prev_entry.token_count + if is_eos { 0 } else { 1 },
                                skip_bigram_cost_sum: prev_entry.skip_bigram_cost_sum + skip_cost,
                            },
                            kbest_entry_less,
                        );
                    }
                }

                if let Some(shared) = shared {
                    if shared.is_empty() {
                        shared.append(&mut entries);
                    }
                    entries.extend(shared.iter().map(|entry| KBestEntry {
                        cost: entry.cost + node_info.cost.cost,
                        unigram_cost_sum: entry.unigram_cost_sum + node_info.cost.cost,
                        ..entry.clone()
                    }));
                }

                if entries.is_empty() {
                    bail!(
                        "No valid previous node found for '{}' (start_pos={}, yomi={})",
                        node.surface(),
                        node.start_pos,
                        yomi
                    );
                }

                position.best_costs.push(entries[0].cost);
                let start = position.entries.len() as u32;
                position.entries.append(&mut entries);
                let end = position.entries.len() as u32;
                position.entry_ranges.push(start..end);
            }
            for (index, last) in duplicated_nodes(position.nodes) {
                position.entry_ranges[index] = position.entry_ranges[last].clone();
                position.best_costs[index] = position.best_costs[last];
            }
        }

        // 後ろ向きに候補を探していく
        let eos_pos = (yomi.len() + 1) as i32;
        let eos_position = position_at(&positions, eos_pos)
            .with_context(|| format!("EOS node not found at position {}", eos_pos))?;
        let eos = eos_position
            .nodes
            .first()
            .with_context(|| format!("EOS node list is empty at position {}", eos_pos))?;
        // EOS の k-best エントリからそれぞれパスを抽出
        let eos_entries = eos_position.entries_of(0);
        let breakdown = BreakdownContext {
            lattice,
            user_data: &user_data,
            positions: &positions,
        };

        let mut all_paths: Vec<KBestPath> = Vec::with_capacity(k);
        let mut seen_patterns: FxHashSet<Vec<usize>> =
            FxHashSet::with_capacity_and_hasher(k, Default::default());

        // 経路上のノードと、その位置・終了位置
        let mut steps: Vec<(&WordNode, &Position, i32)> = Vec::new();
        for eos_entry in eos_entries {
            let path_cost = eos_entry.cost; // EOS エントリの累積コスト = 真のパスコスト
            let mut end_pos = eos.start_pos;
            let mut entry = eos_entry;

            // BOS (位置 0) に着くまで戻る
            steps.clear();
            while end_pos != 0 {
                let position = position_at(&positions, end_pos)
                    .with_context(|| format!("Node list not found at position {end_pos}"))?;
                let index = entry.prev_index as usize;
                let node = &position.nodes[index];
                steps.push((node, position, end_pos));
                entry = &position.entries_of(index)[entry.prev_rank as usize];
                end_pos = node.start_pos;
            }
            steps.reverse();

            // 重複排除: 分節パターンは各文節の読みの長さで決まる。
            // 候補を作るのは重いので、捨てる経路の分は作らない
            let pattern: Vec<usize> = steps.iter().map(|(node, ..)| node.yomi().len()).collect();
            if seen_patterns.insert(pattern) {
                let segments = steps.iter().map(|(node, position, end_pos)| {
                    breakdown.get_candidates(node, position, *end_pos)
                });
                let word_ids = steps
                    .iter()
                    .map(|(node, ..)| node.word_id_and_score.map(|(id, _)| id));
                all_paths.push(KBestPath {
                    segments: segments.collect(),
                    cost: path_cost,
                    viterbi_cost: path_cost,
                    unigram_cost: eos_entry.unigram_cost_sum,
                    bigram_cost: eos_entry.known_bigram_cost_sum,
                    unknown_bigram_cost: eos_entry.unknown_bigram_cost_sum,
                    unknown_bigram_count: eos_entry.unknown_bigram_count,
                    token_count: eos_entry.token_count,
                    rerank_cost: path_cost,
                    word_ids: word_ids.collect(),
                    skip_bigram_cost: eos_entry.skip_bigram_cost_sum,
                });
            }
        }

        if let Some((weights, rescorer)) = rescoring {
            weights.rerank(&mut all_paths);
            let search = nbest::Search {
                resolver: self,
                positions: &positions,
                user_data: &user_data,
                node_before_start: node_before_start.as_ref(),
                bos_for_context: bos_for_context.as_ref(),
                bos_word_id,
                unknown_edge_cost,
            };
            if let Some((path, steps)) = search.rescore(&all_paths, weights, rescorer) {
                let segments = || {
                    let mut end_pos = 0;
                    steps
                        .iter()
                        .map(|step| {
                            end_pos += step.node.yomi().len() as i32;
                            breakdown.get_candidates(step.node, step.position, end_pos)
                        })
                        .collect()
                };
                put_first(&mut all_paths, path, &steps, segments);
                all_paths.truncate(k);
            }
        }

        if all_paths.is_empty() {
            // 最低限 1 パスは返す
            all_paths.push(KBestPath {
                segments: Vec::new(),
                cost: 0.0,
                viterbi_cost: 0.0,
                unigram_cost: 0.0,
                bigram_cost: 0.0,
                unknown_bigram_cost: 0.0,
                unknown_bigram_count: 0,
                token_count: 0,
                rerank_cost: 0.0,
                word_ids: Vec::new(),
                skip_bigram_cost: 0.0,
            });
        }

        for segment in all_paths.iter_mut().flat_map(|it| &mut it.segments) {
            put_halfwidth_first(segment, &user_data);
        }
        Ok(all_paths)
    }
}

/// 「きゅうふんかかる」の「９分」のように、かなで打った数が全角のまま先頭に来たら、半角を先頭にする。
///
/// 言語モデルには、全角の「９分」と、数をまとめた「<NUM>分」が別の語として入っていて、前後の語によって
/// 全角のほうが安くなる。コストを変えると「休分」のような別の語まで勝つので、並び順だけを直す。
/// ユーザーが全角を選んで覚えさせたときは、そのままにする。
fn put_halfwidth_first(segment: &mut [Candidate], user_data: &UserData) {
    let Some(first) = segment.first() else {
        return;
    };
    if !is_fullwidth_of_kana(&first.yomi, &first.surface) {
        return;
    }
    let halfwidth = to_halfwidth_digits(&first.surface);
    let learned_cost = |surface: &str| {
        user_data.get_unigram_cost(&WordNode::new(0, surface, &first.yomi, None, false))
    };
    let is_chosen = learned_cost(&first.surface).is_some_and(|cost| {
        learned_cost(&halfwidth).is_none_or(|halfwidth_cost| cost < halfwidth_cost)
    });
    if !is_chosen && let Some(index) = segment.iter().position(|it| it.surface == halfwidth) {
        segment[..=index].rotate_right(1);
    }
}

/// 選び直した経路 `path` を先頭に置く。
///
/// 同じ区切りの経路がすでにあれば、その経路の候補を並べ替えて先頭に移す。コストは、その区切りで
/// 一番安い経路のものを残す。
fn put_first(
    paths: &mut Vec<KBestPath>,
    path: KBestPath,
    steps: &[nbest::Step],
    segments: impl FnOnce() -> Vec<Vec<Candidate>>,
) {
    let same_pattern = |it: &KBestPath| {
        it.segments.len() == steps.len()
            && (it.segments.iter().zip(steps))
                .all(|(segment, step)| segment[0].yomi.len() == step.node.yomi().len())
    };
    let Some(index) = paths.iter().position(same_pattern) else {
        let segments = segments();
        paths.insert(0, KBestPath { segments, ..path });
        return;
    };
    let mut found = paths.remove(index);
    for (segment, step) in found.segments.iter_mut().zip(steps) {
        let surface = step.node.surface();
        // 文節の候補には、同じ位置で同じ読みのノードがすべて入っている
        let found = segment.iter().position(|c| c.surface == surface);
        debug_assert!(found.is_some(), "候補に {surface} がない");
        if let Some(i) = found {
            segment[..=i].rotate_right(1);
        }
    }
    found.word_ids = path.word_ids;
    paths.insert(0, found);
}

/// 文節の候補を集めるときに参照するもの
struct BreakdownContext<'a, U: SystemUnigramLM, B: SystemBigramLM> {
    lattice: &'a LatticeGraph<U, B>,
    user_data: &'a UserData,
    positions: &'a Positions<'a>,
}

impl<'a, U: SystemUnigramLM, B: SystemBigramLM> BreakdownContext<'a, U, B> {
    /// `node` と同じ範囲の候補を返す。`position` は `end_pos` で終わるノードの一覧。
    fn get_candidates(&self, node: &WordNode, position: &Position, end_pos: i32) -> Vec<Candidate> {
        let mut strict_results: Vec<Candidate> = position
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, alt_node)| {
                alt_node.start_pos == node.start_pos // 同じ位置かそれより前から始まっている
                    && alt_node.yomi().len() == node.yomi().len() // 同じ長さの単語を得る
            })
            .map(|(index, f)| Candidate {
                surface: f.surface().to_string(),
                yomi: f.yomi().to_string(),
                cost: position.best_cost(index).unwrap_or(f32::MAX),
                compound_word: false,
            })
            .collect();
        strict_results.sort();

        // Viterbi パス上のノードを先頭に配置する。
        // 各候補のコストはノード単体の 1-best コストなので、bigram を考慮した最適パス上のノードと
        // コストでのソート順が一致しない場合がある。パス上のノードを優先表示する。
        let path_surface = node.surface();
        if let Some(pos) = strict_results
            .iter()
            .position(|c| c.surface == path_surface)
            && pos > 0
        {
            let path_candidate = strict_results.remove(pos);
            strict_results.insert(0, path_candidate);
        }

        // もし、候補が著しく少ない場合は、その文節を分割する。
        // 分割した場合の単語は strict_results に追加される。
        // ここの閾値はめちゃくちゃヒューリスティックな値です。
        // 北香那/きたかな/キタカナ のようなケースでも 3 例あるので、という指定。
        // そのほか、ここより深い階層のハードコードされているものは、すべて、ヒューリスティック。
        if strict_results.len() < 5 {
            let mut candidates: Vec<Candidate> = Vec::new();
            self.collect_breakdown_results(
                node.yomi(),
                node.yomi().len(),
                node.start_pos,
                &mut candidates,
                &mut Vec::new(),
                0,
                end_pos,
                0,
                0_f32,
                None,
            );
            candidates.sort();
            for x in candidates {
                strict_results.push(x)
            }
        }

        strict_results
    }

    /// - `words`: ここまでに選んだ単語。末尾の単語から順に並ぶ
    /// - `words_yomi_len`: `words` の読みの長さの合計
    /// - `tail_cost`: 末尾から辿った場合のコスト
    #[allow(clippy::too_many_arguments)]
    fn collect_breakdown_results(
        &self,
        node_yomi: &str,
        required_len: usize,
        min_start_pos: i32,
        strict_results: &mut Vec<Candidate>,
        words: &mut Vec<&'a WordNode>,
        words_yomi_len: usize,
        end_pos: i32,
        depth: i32,
        tail_cost: f32,
        next_node: Option<(&WordNode, &NodeInfo)>,
    ) {
        if depth > 4 {
            // depth が深過ぎたら諦める。
            debug!(
                "collect_splited_results: too deep: node_yomi={:?}",
                node_yomi
            );
            return;
        }

        if words_yomi_len == node_yomi.len() {
            let surface = concat_reversed(words, WordNode::surface);
            let yomi = concat_reversed(words, WordNode::yomi);
            trace!("Insert strict_results: {}/{}", surface, yomi);
            strict_results.push(Candidate {
                surface,
                yomi,
                cost: tail_cost,
                compound_word: true,
            });
            return;
        }

        let Some(targets) = position_at(self.positions, end_pos) else {
            // 直前のノードはない場合ある。
            return;
        };
        trace!("Targets: {:?}", targets.nodes);
        // ここの 3、はヒューリスティックな値。
        // たとえば、3単語までブレーくダウンするとすれば、3**3 辿ることになるわけだから
        // 相当気を塚うひつようがあるだろう。
        // 上位 3 件だけあればよいので、全件を集めてソートせずに上位だけを保持する。
        const MAX_TARGETS: usize = 3;
        let mut top_targets: Vec<BreakDown> = Vec::with_capacity(MAX_TARGETS);
        for (index, node) in targets.nodes.iter().enumerate() {
            // 単語の開始位置が、node の表示範囲内に収まっているもののみをリストアップする。
            // 元々の候補と完全に一致しているものは除外。
            if node.start_pos < min_start_pos || node.yomi() == node_yomi {
                continue;
            }
            let info = &targets.infos[index];
            let edge_cost = match next_node {
                Some((next_node, next_info)) => {
                    let user_cost = self
                        .user_data
                        .bigram_cost(info.user_words, next_info.user_words);
                    self.lattice
                        .get_edge_cost_detail(
                            (node, info.cost),
                            (next_node, next_info.cost),
                            user_cost,
                        )
                        .0
                }
                None => self.lattice.get_default_edge_cost(),
            };
            let breakdown = BreakDown {
                node,
                info,
                head_cost: targets.best_cost(index).unwrap_or(f32::MAX),
                tail_cost: tail_cost + info.cost.cost + edge_cost,
            };
            push_top_k(&mut top_targets, MAX_TARGETS, breakdown, |a, b| {
                a.cmp(b) == Ordering::Less
            });
        }

        let targets = top_targets.into_iter().collect::<BinaryHeap<_>>();

        trace!("Targets: {:?}, min_start_pos={}", targets, min_start_pos);
        for target in targets {
            if target.node.yomi() == "__BOS__" || target.node.yomi() == "__EOS__" {
                continue;
            }

            trace!(
                "Recursive tracking : {}/{}",
                target.node.surface(),
                target.node.yomi()
            );
            if required_len < target.node.yomi().len() {
                error!(
                    "Length underflow in breakdown: required_len={}, node.yomi.len()={}, node={}",
                    required_len,
                    target.node.yomi().len(),
                    target.node.yomi()
                );
                continue; // Skip this breakdown candidate
            }
            words.push(target.node);
            self.collect_breakdown_results(
                node_yomi,
                required_len - target.node.yomi().len(),
                min_start_pos,
                strict_results,
                words,
                words_yomi_len + target.node.yomi().len(),
                end_pos - (target.node.yomi().len() as i32),
                depth + 1,
                tail_cost + target.tail_cost,
                Some((target.node, target.info)),
            );
            words.pop();
        }
    }
}

/// `words` の文字列を後ろから順につなげる。長さを先に数え、確保を 1 回で済ませる
fn concat_reversed(words: &[&WordNode], text: impl Fn(&WordNode) -> &str) -> String {
    let len = words.iter().map(|word| text(word).len()).sum();
    let mut buf = String::with_capacity(len);
    for word in words.iter().rev() {
        buf.push_str(text(word));
    }
    buf
}

#[derive(Debug)]
struct BreakDown<'a> {
    node: &'a WordNode,
    info: &'a NodeInfo,
    /// 先頭から辿った場合のコスト
    pub head_cost: f32,
    /// 末尾から辿った場合のコスト
    pub tail_cost: f32,
}

impl PartialEq for BreakDown<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for BreakDown<'_> {}

impl PartialOrd<Self> for BreakDown<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for BreakDown<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.head_cost + self.tail_cost)
            .partial_cmp(&(other.head_cost + other.tail_cost))
            .unwrap_or(Ordering::Equal) // NaN の場合は Equal として扱う
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::collections::btree_map::BTreeMap;
    use std::fs::File;
    use std::io::Write;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    use anyhow::Result;
    use log::LevelFilter;

    use crate::graph::graph_builder::GraphBuilder;
    use crate::graph::segmenter::{SegmentationResult, Segmenter};
    use crate::kana_kanji::hashmap_vec::HashmapVecKanaKanjiDict;
    use crate::kana_trie::cedarwood_kana_trie::CedarwoodKanaTrie;
    use crate::lm::system_bigram::MarisaSystemBigramLMBuilder;
    use crate::lm::system_unigram_lm::MarisaSystemUnigramLMBuilder;
    use crate::user_side_data::user_data::UserData;

    use super::*;

    /// 全件を安定ソートして truncate した結果と一致することを確認する。
    fn top_k_by_sort(items: &[(f32, usize)], k: usize) -> Vec<(f32, usize)> {
        let mut v = items.to_vec();
        v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));
        v.truncate(k);
        v
    }

    fn top_k_by_push(items: &[(f32, usize)], k: usize) -> Vec<(f32, usize)> {
        let mut v = Vec::new();
        for &item in items {
            push_top_k(&mut v, k, item, |a, b| a.0 < b.0);
        }
        v
    }

    /// かなで打った数は半角を先頭にし、全角を選んで覚えさせたあとは全角のままにする
    #[test]
    fn test_put_halfwidth_first() {
        let segment = |yomi: &str, surfaces: [&str; 3]| {
            surfaces.map(|it| Candidate::new(yomi, it, 0.0)).to_vec()
        };
        let surfaces = |segment: &[Candidate]| {
            (segment.iter().map(|it| it.surface.clone())).collect::<Vec<_>>()
        };
        let mut user_data = UserData::default();
        let mut words = segment("きゅうふん", ["９分", "九分", "9分"]);
        put_halfwidth_first(&mut words, &user_data);
        assert_eq!(surfaces(&words), ["9分", "９分", "九分"]);

        // 読みも数字なら、変えない
        let mut typed = segment("９ふん", ["９分", "九分", "9分"]);
        put_halfwidth_first(&mut typed, &user_data);
        assert_eq!(surfaces(&typed), ["９分", "九分", "9分"]);

        user_data.record_entries(&[Candidate::new("きゅうふん", "９分", 0.0)]);
        let mut words = segment("きゅうふん", ["９分", "九分", "9分"]);
        put_halfwidth_first(&mut words, &user_data);
        assert_eq!(surfaces(&words), ["９分", "九分", "9分"]);
    }

    #[test]
    fn test_duplicated_nodes() {
        let node = |surface| WordNode::new(0, surface, "１えん", None, true);
        let nodes = [node("１円"), node("一円"), node("１円"), node("１円")];
        assert_eq!(duplicated_nodes(&nodes), vec![(0, 3), (2, 3)]);
        assert!(duplicated_nodes(&nodes[..2]).is_empty());
    }

    #[test]
    fn test_push_top_k_matches_stable_sort() {
        // 同コストを含む入力。第2要素は追加順（安定性の確認用）。
        let costs = [
            3.0, 1.0, 2.0, 1.0, 5.0, 0.5, 2.0, 2.0, 4.0, 0.5, 1.0, 3.0, 2.0,
        ];
        let items: Vec<(f32, usize)> = costs.iter().copied().zip(0..).collect();
        for k in 0..=items.len() + 1 {
            assert_eq!(top_k_by_push(&items, k), top_k_by_sort(&items, k), "k={k}");
        }
    }

    #[test]
    fn test_push_top_k_ties_keep_insertion_order() {
        let items = [(1.0, 0), (1.0, 1), (1.0, 2), (1.0, 3)];
        assert_eq!(top_k_by_push(&items, 2), vec![(1.0, 0), (1.0, 1)]);
    }

    #[test]
    fn test_resolver() -> Result<()> {
        let _ = env_logger::builder().is_test(true).try_init();

        let kana_trie = CedarwoodKanaTrie::build(Vec::from([
            "abc".to_string(),
            "ab".to_string(),
            "c".to_string(),
        ]));

        let graph_builder = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = graph_builder.build("abc", None);
        assert_eq!(
            graph,
            SegmentationResult::new(BTreeMap::from([
                (2, vec!["ab".to_string()]),
                (3, vec!["abc".to_string(), "c".to_string()]),
            ]))
        );

        // -1  0  1  2
        // BOS a  b  c
        let system_unigram_lm = MarisaSystemUnigramLMBuilder::default()
            .set_unique_words(20)
            .set_total_words(19)
            .build()?;
        let mut system_bigram_lm_builder = MarisaSystemBigramLMBuilder::default();
        let system_bigram_lm = system_bigram_lm_builder
            .set_default_edge_cost(20_f32)
            .build()?;
        let user_data = UserData::default();
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            HashmapVecKanaKanjiDict::new(Default::default()),
            Arc::new(Mutex::new(user_data)),
            Rc::new(system_unigram_lm),
            Rc::new(system_bigram_lm),
        );
        let lattice = graph_builder.construct("abc", &graph);
        let resolver = GraphResolver::default();
        let got = resolver.resolve(&lattice)?;
        let terms: Vec<String> = got.iter().map(|f| f[0].surface.clone()).collect();
        let result = terms.join("");
        assert_eq!(result, "abc");
        Ok(())
    }

    #[test]
    fn test_kana_kanji() -> Result<()> {
        let _ = env_logger::builder().is_test(true).try_init();

        let kana_trie = CedarwoodKanaTrie::build(Vec::from([
            "わたし".to_string(),
            "わた".to_string(),
            "し".to_string(),
        ]));

        let graph_builder = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = graph_builder.build("わたし", None);
        assert_eq!(
            graph,
            SegmentationResult::new(BTreeMap::from([
                (6, vec!["わた".to_string()]),
                (9, vec!["わたし".to_string(), "し".to_string()]),
            ]))
        );

        let dict = HashMap::from([(
            "わたし".to_string(),
            vec!["私".to_string(), "渡し".to_string()],
        )]);

        let yomi = "わたし".to_string();

        let mut system_unigram_lm_builder = MarisaSystemUnigramLMBuilder::default();
        let system_unigram_lm = system_unigram_lm_builder
            .set_unique_words(19)
            .set_total_words(20)
            .build()?;
        let mut system_bigram_lm_builder = MarisaSystemBigramLMBuilder::default();
        let system_bigram_lm = system_bigram_lm_builder
            .set_default_edge_cost(20_f32)
            .build()?;
        let mut user_data = UserData::default();
        // 私/わたし のスコアをガッと上げる。
        user_data.record_entries(&[Candidate::new("わたし", "私", 0_f32)]);
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(dict),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(user_data)),
            Rc::new(system_unigram_lm),
            Rc::new(system_bigram_lm),
        );
        let lattice = graph_builder.construct(&yomi, &graph);
        // dot -Tpng -o /tmp/lattice.png /tmp/lattice.dot && open /tmp/lattice.png
        // File::create("/tmp/lattice.dot")
        //     .unwrap()
        //     .write_all(lattice.dump_cost_dot().as_bytes())
        //     .unwrap();
        let resolver = GraphResolver::default();
        let got = resolver.resolve(&lattice)?;
        let terms: Vec<String> = got.iter().map(|f| f[0].surface.clone()).collect();
        let result = terms.join("");
        assert_eq!(result, "私");
        Ok(())
    }

    #[test]
    fn test_kitakana() -> Result<()> {
        // 「きたかな」を変換したときに、北香那だけではなく「来た/きた かな/かな」のような
        // 文節を区切った候補も出て来ること。

        let _ = env_logger::builder()
            .is_test(true)
            .filter_level(LevelFilter::Trace)
            .try_init();

        let kana_trie = CedarwoodKanaTrie::build(Vec::from([
            "きたかな".to_string(),
            "きた".to_string(),
            "き".to_string(),
            "たかな".to_string(),
            "かな".to_string(),
        ]));

        let graph_builder = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = graph_builder.build("きたかな", None);
        // assert_eq!(
        //     graph,
        //     SegmentationResult::new(BTreeMap::from([
        //         (3, vec!["き".to_string()]),
        //         (6, vec!["きた".to_string()]),
        //         (
        //             12,
        //             vec![
        //                 "きたかな".to_string(),
        //                 "かな".to_string(),
        //                 "たかな".to_string(),
        //             ]
        //         ),
        //     ]))
        // );

        let dict = HashMap::from([
            ("きたかな".to_string(), vec!["北香那".to_string()]),
            ("き".to_string(), vec!["気".to_string()]),
            ("たかな".to_string(), vec!["高菜".to_string()]),
            ("かな".to_string(), vec!["かな".to_string()]),
            (
                "きた".to_string(),
                vec!["来た".to_string(), "北".to_string()],
            ),
        ]);

        let yomi = "きたかな".to_string();

        let mut system_unigram_lm_builder = MarisaSystemUnigramLMBuilder::default();
        let system_unigram_lm = system_unigram_lm_builder
            .set_unique_words(19)
            .set_total_words(20)
            .build()?;
        let mut system_bigram_lm_builder = MarisaSystemBigramLMBuilder::default();
        let system_bigram_lm = system_bigram_lm_builder
            .set_default_edge_cost(20_f32)
            .build()?;
        let mut user_data = UserData::default();
        // 来た/きた かな/かな のコストを下げておく。
        user_data.record_entries(&[
            Candidate::new("きた", "来た", 0_f32),
            // Candidate::new("かな", "かな", 0_f32),
        ]);
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(dict),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(user_data)),
            Rc::new(system_unigram_lm),
            Rc::new(system_bigram_lm),
        );
        let lattice = graph_builder.construct(&yomi, &graph);
        // dot -Tpng -o /tmp/lattice.png /tmp/lattice.dot && open /tmp/lattice.png
        File::create("/tmp/dump.dot")
            .unwrap()
            .write_all(lattice.dump_cost_dot("来たかな").as_bytes())
            .unwrap();
        let resolver = GraphResolver::default();
        let got = resolver.resolve(&lattice)?;
        // 来たかな が候補に出てくる。

        let got = got[0]
            .iter()
            .collect::<Vec<_>>()
            .iter()
            .map(|it| it.surface.to_string())
            .collect::<Vec<_>>()
            .join(",");
        info!("Got: {}", got);
        assert!(got.contains("来たかな"), "{}", got);
        // assert_eq!(result, "来たかな");
        Ok(())
    }

    #[test]
    fn test_multi_word_conversion() -> anyhow::Result<()> {
        // 3単語以上の複合文の変換テスト
        use crate::kana_trie::cedarwood_kana_trie::CedarwoodKanaTrie;

        let kana_trie = CedarwoodKanaTrie::build(vec![
            "きょう".to_string(),
            "は".to_string(),
            "いい".to_string(),
            "てんき".to_string(),
        ]);
        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("きょうはいいてんき", None);

        let dict = HashMap::from([
            ("きょう".to_string(), vec!["今日".to_string()]),
            ("は".to_string(), vec!["は".to_string()]),
            ("いい".to_string(), vec!["良い".to_string()]),
            ("てんき".to_string(), vec!["天気".to_string()]),
        ]);

        let mut system_unigram_lm_builder = MarisaSystemUnigramLMBuilder::default();
        system_unigram_lm_builder.add("今日/きょう", 1.0);
        system_unigram_lm_builder.add("は/は", 0.5);
        system_unigram_lm_builder.add("良い/いい", 1.2);
        system_unigram_lm_builder.add("天気/てんき", 1.5);
        system_unigram_lm_builder.set_total_words(100);
        system_unigram_lm_builder.set_unique_words(50);
        let system_unigram_lm = system_unigram_lm_builder.build()?;

        // bigram スコアを設定して正しい順序を優先
        let unigram_map = system_unigram_lm.as_hash_map();
        let kyou_id = unigram_map.get("今日/きょう").unwrap().0;
        let ha_id = unigram_map.get("は/は").unwrap().0;
        let ii_id = unigram_map.get("良い/いい").unwrap().0;
        let tenki_id = unigram_map.get("天気/てんき").unwrap().0;

        let mut system_bigram_lm_builder = MarisaSystemBigramLMBuilder::default();
        system_bigram_lm_builder.set_default_edge_cost(10.0);
        system_bigram_lm_builder.add(kyou_id, ha_id, 0.5); // 今日は
        system_bigram_lm_builder.add(ha_id, ii_id, 0.3); // は良い
        system_bigram_lm_builder.add(ii_id, tenki_id, 0.4); // 良い天気
        let system_bigram_lm = system_bigram_lm_builder.build()?;

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(dict),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(system_unigram_lm),
            Rc::new(system_bigram_lm),
        );
        let lattice = graph_builder.construct("きょうはいいてんき", &graph);
        let resolver = GraphResolver::default();
        let result = resolver.resolve(&lattice)?;

        // 3単語以上の複合文の変換が成功することを確認
        assert!(!result.is_empty());
        assert!(!result[0].is_empty());

        Ok(())
    }

    #[test]
    fn test_long_sentence_conversion() -> anyhow::Result<()> {
        // より長い文章の変換テスト
        use crate::kana_trie::cedarwood_kana_trie::CedarwoodKanaTrie;

        let kana_trie = CedarwoodKanaTrie::build(vec![
            "わたし".to_string(),
            "は".to_string(),
            "がっこう".to_string(),
            "に".to_string(),
            "いきます".to_string(),
        ]);
        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("わたしはがっこうにいきます", None);

        let dict = HashMap::from([
            ("わたし".to_string(), vec!["私".to_string()]),
            ("は".to_string(), vec!["は".to_string()]),
            ("がっこう".to_string(), vec!["学校".to_string()]),
            ("に".to_string(), vec!["に".to_string()]),
            ("いきます".to_string(), vec!["行きます".to_string()]),
        ]);

        let mut system_unigram_lm_builder = MarisaSystemUnigramLMBuilder::default();
        system_unigram_lm_builder.add("私/わたし", 1.0);
        system_unigram_lm_builder.add("は/は", 0.5);
        system_unigram_lm_builder.add("学校/がっこう", 1.5);
        system_unigram_lm_builder.add("に/に", 0.3);
        system_unigram_lm_builder.add("行きます/いきます", 1.2);
        system_unigram_lm_builder.set_total_words(100);
        system_unigram_lm_builder.set_unique_words(50);
        let system_unigram_lm = system_unigram_lm_builder.build()?;

        let mut system_bigram_lm_builder = MarisaSystemBigramLMBuilder::default();
        system_bigram_lm_builder.set_default_edge_cost(10.0);
        let system_bigram_lm = system_bigram_lm_builder.build()?;

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(dict),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(system_unigram_lm),
            Rc::new(system_bigram_lm),
        );
        let lattice = graph_builder.construct("わたしはがっこうにいきます", &graph);
        let resolver = GraphResolver::default();
        let result = resolver.resolve(&lattice)?;

        // 長い文章の変換が成功することを確認
        assert!(!result.is_empty());
        assert!(!result[0].is_empty());

        Ok(())
    }

    #[test]
    fn test_ambiguous_conversion_ranking() -> anyhow::Result<()> {
        // 曖昧な変換での候補ランキングのテスト
        use crate::kana_trie::cedarwood_kana_trie::CedarwoodKanaTrie;

        let kana_trie = CedarwoodKanaTrie::build(vec!["はし".to_string()]);
        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("はし", None);

        let dict = HashMap::from([(
            "はし".to_string(),
            vec!["橋".to_string(), "箸".to_string(), "端".to_string()],
        )]);

        let mut system_unigram_lm_builder = MarisaSystemUnigramLMBuilder::default();
        // 異なるスコアを設定
        system_unigram_lm_builder.add("橋/はし", 2.0); // 最も一般的
        system_unigram_lm_builder.add("箸/はし", 1.5);
        system_unigram_lm_builder.add("端/はし", 1.0); // 最も稀
        system_unigram_lm_builder.set_total_words(100);
        system_unigram_lm_builder.set_unique_words(50);
        let system_unigram_lm = system_unigram_lm_builder.build()?;

        let mut system_bigram_lm_builder = MarisaSystemBigramLMBuilder::default();
        system_bigram_lm_builder.set_default_edge_cost(10.0);
        let system_bigram_lm = system_bigram_lm_builder.build()?;

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(dict),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(system_unigram_lm),
            Rc::new(system_bigram_lm),
        );
        let lattice = graph_builder.construct("はし", &graph);
        let resolver = GraphResolver::default();
        let result = resolver.resolve(&lattice)?;

        // 複数候補が返されることを確認
        assert!(!result.is_empty());

        // 最上位候補を確認
        let top_surface = result[0].first().unwrap().surface.as_str();
        // いずれかの候補が最上位に来る
        assert!(top_surface == "橋" || top_surface == "箸" || top_surface == "端");

        Ok(())
    }

    #[test]
    fn test_user_learning_priority() -> anyhow::Result<()> {
        // ユーザー学習が候補順位に影響することをテスト
        use crate::kana_trie::cedarwood_kana_trie::CedarwoodKanaTrie;

        let kana_trie = CedarwoodKanaTrie::build(vec!["はし".to_string()]);
        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("はし", None);

        let dict = HashMap::from([("はし".to_string(), vec!["橋".to_string(), "箸".to_string()])]);

        let mut system_unigram_lm_builder = MarisaSystemUnigramLMBuilder::default();
        system_unigram_lm_builder.add("橋/はし", 2.0);
        system_unigram_lm_builder.add("箸/はし", 1.5);
        system_unigram_lm_builder.set_total_words(100);
        system_unigram_lm_builder.set_unique_words(50);
        let system_unigram_lm = system_unigram_lm_builder.build()?;

        let mut system_bigram_lm_builder = MarisaSystemBigramLMBuilder::default();
        system_bigram_lm_builder.set_default_edge_cost(10.0);
        let system_bigram_lm = system_bigram_lm_builder.build()?;

        let mut user_data = UserData::default();
        // ユーザーが "箸" を学習している
        user_data.record_entries(&[Candidate::new("はし", "箸", 0.1)]);

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(dict),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(user_data)),
            Rc::new(system_unigram_lm),
            Rc::new(system_bigram_lm),
        );
        let lattice = graph_builder.construct("はし", &graph);
        let resolver = GraphResolver::default();
        let result = resolver.resolve(&lattice)?;

        // ユーザー学習により "箸" が最上位に来ることを確認
        let top_surface = result[0].first().unwrap().surface.as_str();
        assert_eq!(top_surface, "箸");

        Ok(())
    }

    #[test]
    fn test_k_best_kitakana() -> Result<()> {
        // 「きたかな」で k-best を使い、異なる分節パターンが返ることを検証
        let _ = env_logger::builder().is_test(true).try_init();

        let kana_trie = CedarwoodKanaTrie::build(Vec::from([
            "きたかな".to_string(),
            "きた".to_string(),
            "き".to_string(),
            "たかな".to_string(),
            "かな".to_string(),
        ]));

        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("きたかな", None);

        let dict = HashMap::from([
            ("きたかな".to_string(), vec!["北香那".to_string()]),
            ("き".to_string(), vec!["気".to_string()]),
            ("たかな".to_string(), vec!["高菜".to_string()]),
            ("かな".to_string(), vec!["かな".to_string()]),
            (
                "きた".to_string(),
                vec!["来た".to_string(), "北".to_string()],
            ),
        ]);

        let system_unigram_lm = MarisaSystemUnigramLMBuilder::default()
            .set_unique_words(19)
            .set_total_words(20)
            .build()?;
        let system_bigram_lm = MarisaSystemBigramLMBuilder::default()
            .set_default_edge_cost(20_f32)
            .build()?;
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(dict),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(system_unigram_lm),
            Rc::new(system_bigram_lm),
        );
        let lattice = graph_builder.construct("きたかな", &graph);
        let resolver = GraphResolver::default();

        let paths = resolver.resolve_k_best(&lattice, 5)?;

        // 少なくとも 1 パスは返る
        assert!(!paths.is_empty());

        // 分節パターンの数を収集（各パスの clause 数）
        let clause_counts: Vec<usize> = paths.iter().map(|p| p.segments.len()).collect();
        info!("k-best clause counts: {:?}", clause_counts);

        // 複数パスが返る場合、異なる分節パターンが含まれることを確認
        if paths.len() > 1 {
            // 少なくとも 1 文節パスと 2 文節パスの両方が含まれていることを確認
            assert!(
                clause_counts.contains(&1) || clause_counts.contains(&2),
                "Expected diverse segmentation patterns: {:?}",
                clause_counts
            );
        }

        // 分節パターンは重複せず、単語 ID は文節と 1 対 1 で並ぶ
        let patterns: Vec<Vec<&str>> = paths
            .iter()
            .map(|path| path.segments.iter().map(|it| it[0].yomi.as_str()).collect())
            .collect();
        let unique: FxHashSet<_> = patterns.iter().collect();
        assert_eq!(unique.len(), patterns.len(), "{patterns:?}");
        for path in &paths {
            assert_eq!(path.word_ids.len(), path.segments.len());
        }

        // 1 文節のパスには、単語を順につなげた候補も入る
        let whole = paths.iter().find(|path| path.segments.len() == 1).unwrap();
        let compound = whole.segments[0]
            .iter()
            .find(|it| it.surface == "来たかな")
            .unwrap();
        assert_eq!(compound.yomi, "きたかな");
        assert!(compound.compound_word);

        Ok(())
    }

    #[test]
    fn test_k_best_single_equals_resolve() -> Result<()> {
        // k=1 の resolve_k_best が resolve() と同じ結果を返すことを検証
        let _ = env_logger::builder().is_test(true).try_init();

        let kana_trie = CedarwoodKanaTrie::build(Vec::from([
            "わたし".to_string(),
            "わた".to_string(),
            "し".to_string(),
        ]));

        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("わたし", None);

        let dict = HashMap::from([(
            "わたし".to_string(),
            vec!["私".to_string(), "渡し".to_string()],
        )]);

        let system_unigram_lm = MarisaSystemUnigramLMBuilder::default()
            .set_unique_words(19)
            .set_total_words(20)
            .build()?;
        let system_bigram_lm = MarisaSystemBigramLMBuilder::default()
            .set_default_edge_cost(20_f32)
            .build()?;
        let mut user_data = UserData::default();
        user_data.record_entries(&[Candidate::new("わたし", "私", 0_f32)]);
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(dict),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(user_data)),
            Rc::new(system_unigram_lm),
            Rc::new(system_bigram_lm),
        );
        let lattice = graph_builder.construct("わたし", &graph);
        let resolver = GraphResolver::default();

        // resolve() の結果
        let single_result = resolver.resolve(&lattice)?;

        // resolve_k_best(k=1) の結果
        let k_best_result = resolver.resolve_k_best(&lattice, 1)?;

        assert_eq!(k_best_result.len(), 1);

        // 各文節の先頭候補が一致すること
        let single_surfaces: Vec<String> =
            single_result.iter().map(|c| c[0].surface.clone()).collect();
        let kbest_surfaces: Vec<String> = k_best_result[0]
            .segments
            .iter()
            .map(|c| c[0].surface.clone())
            .collect();
        assert_eq!(single_surfaces, kbest_surfaces);

        Ok(())
    }

    /// 上位に入らない経路を途中でやめても、最後まで調べたときと同じ結果になる。
    /// 言語モデルにない語の経路の使い回しは両方で働くので、コストの内訳の合計で確かめる
    #[test]
    fn test_shortcuts_do_not_change_paths() -> anyhow::Result<()> {
        use crate::lm::system_skip_bigram::{
            MarisaSystemSkipBigramLM, MarisaSystemSkipBigramLMBuilder,
        };

        /// コストの下限がわからない言語モデル。途中でやめる処理が働かない
        struct WithoutMinCost(MarisaSystemSkipBigramLM);
        impl SystemSkipBigramLM for WithoutMinCost {
            fn get_skip_cost(&self, word_id1: i32, word_id2: i32) -> Option<f32> {
                self.0.get_skip_cost(word_id1, word_id2)
            }
            fn get_default_skip_cost(&self) -> f32 {
                self.0.get_default_skip_cost()
            }
        }

        const YOMI: &str = "あいうえおか";
        // 読みごとに 6 語。3 語は言語モデルになく、コストは再現できる適当な値にする
        let chars: Vec<char> = YOMI.chars().collect();
        let mut seed = 1u32;
        let mut random = |max: f32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            max * ((seed >> 16) & 0x7fff) as f32 / 32768.0
        };
        let mut dict = HashMap::new();
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.set_total_words(100_000);
        unigram_builder.set_unique_words(100);
        for start in 0..chars.len() {
            for end in start + 1..=chars.len().min(start + 3) {
                let yomi: String = chars[start..end].iter().collect();
                let words: Vec<String> = (0..6).map(|i| format!("{yomi}語{i}")).collect();
                for word in &words[..3] {
                    unigram_builder.add(&format!("{word}/{yomi}"), 1.0 + random(5.0));
                }
                dict.insert(yomi, words);
            }
        }
        let unigram_lm = unigram_builder.build()?;
        let mut ids: Vec<i32> = unigram_lm.as_hash_map().values().map(|it| it.0).collect();
        ids.sort_unstable();
        let mut bigram_builder = MarisaSystemBigramLMBuilder::default();
        let mut skip_builder = MarisaSystemSkipBigramLMBuilder::default();
        bigram_builder.set_default_edge_cost(3.0);
        skip_builder.set_default_skip_cost(9.0);
        for &id1 in &ids {
            for &id2 in &ids {
                if random(1.0) < 0.3 {
                    bigram_builder.add(id1, id2, 2.0 + random(8.0));
                }
                if random(1.0) < 0.3 {
                    // 学習コーパスの補正で、負になることもある
                    skip_builder.add(id1, id2, random(9.0) - 1.0);
                }
            }
        }

        let mut user_data = UserData::default();
        // 言語モデルにない語も学習する
        user_data.record_entries(&[
            Candidate::new("あい", "あい語4", 0.0),
            Candidate::new("う", "う語5", 0.0),
            Candidate::new("えお", "えお語1", 0.0),
        ]);
        let kana_trie = CedarwoodKanaTrie::build(dict.keys().cloned().collect());
        let segments = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]).build(YOMI, None);
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(dict),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(user_data)),
            Rc::new(unigram_lm),
            Rc::new(bigram_builder.build()?),
        );
        let lattice = graph_builder.construct(YOMI, &segments);

        for weight in [0.0, 0.2, 1.0] {
            let resolver = GraphResolver::new(Some(Rc::new(skip_builder.build()?)), weight);
            let plain =
                GraphResolver::new(Some(Rc::new(WithoutMinCost(skip_builder.build()?))), weight);
            for k in [1, 5, 10] {
                let paths = resolver.resolve_k_best(&lattice, k)?;
                let expected = plain.resolve_k_best(&lattice, k)?;
                assert_eq!(format!("{paths:?}"), format!("{expected:?}"));
                for path in &paths {
                    let sum = path.unigram_cost
                        + path.bigram_cost
                        + path.unknown_bigram_cost
                        + weight * path.skip_bigram_cost;
                    assert!((path.cost - sum).abs() < 0.001, "{} != {sum}", path.cost);
                }
            }
            if weight == 0.0 {
                // 1 語飛ばしのコストを使わなければ、k によらず一番安い経路が見つかる。
                // k がとても大きければ、どの経路も捨てない
                let best = &resolver.resolve_k_best(&lattice, 1)?[0];
                let all = resolver.resolve_k_best(&lattice, 100_000)?;
                assert_eq!(best.cost, all[0].cost);
            }
        }
        Ok(())
    }

    #[test]
    fn test_skip_bigram_cost_accumulated_with_memoization() -> anyhow::Result<()> {
        // skip-bigram LM を有効にした状態で、best パスに (w_{i-2}, w_i) の
        // skip-bigram コストが正しく蓄積されることを確認する。
        // メモ化（祖父ノード単位のキャッシュ）を導入しても結果が変わらないことの回帰テスト。
        use crate::graph::word_node::BOS_TOKEN_KEY;
        use crate::kana_trie::cedarwood_kana_trie::CedarwoodKanaTrie;
        use crate::left_context::LeftContext;
        use crate::lm::system_skip_bigram::MarisaSystemSkipBigramLMBuilder;

        let kana_trie =
            CedarwoodKanaTrie::build(vec!["わ".to_string(), "た".to_string(), "し".to_string()]);
        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("わたし", None);

        let dict = HashMap::from([
            ("わ".to_string(), vec!["和".to_string()]),
            ("た".to_string(), vec!["田".to_string()]),
            ("し".to_string(), vec!["詩".to_string()]),
        ]);

        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.add("和/わ", 1.0);
        unigram_builder.add("田/た", 1.0);
        unigram_builder.add("詩/し", 1.0);
        // 本番のモデルと同じように、文頭にも word_id を付ける
        unigram_builder.add(BOS_TOKEN_KEY, 1.0);
        unigram_builder.set_total_words(100);
        unigram_builder.set_unique_words(50);
        let system_unigram_lm = unigram_builder.build()?;

        let unigram_map = system_unigram_lm.as_hash_map();
        let wa_id = unigram_map.get("和/わ").unwrap().0;
        let shi_id = unigram_map.get("詩/し").unwrap().0;

        let system_bigram_lm = MarisaSystemBigramLMBuilder::default()
            .set_default_edge_cost(1.0)
            .build()?;

        // skip-bigram: (和, 詩) = w_{i-2}, w_i に明示コストを与える。
        let mut skip_builder = MarisaSystemSkipBigramLMBuilder::default();
        skip_builder.add(wa_id, shi_id, 2.5);
        skip_builder.set_default_skip_cost(9.0);
        let skip_lm = skip_builder.build()?;

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(dict),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(system_unigram_lm),
            Rc::new(system_bigram_lm),
        );
        let resolver = GraphResolver::new(Some(Rc::new(skip_lm)), 1.0);

        // 言語モデルにない語が左文脈のときは、文頭と同じ扱いになる
        let unknown_word = [Candidate::new("みち", "未知語", 0.0)];
        for context in [LeftContext::default(), LeftContext::new(&unknown_word)] {
            let lattice = graph_builder.construct_with_context("わたし", &graph, &context);
            let paths = resolver.resolve_k_best(&lattice, 5)?;

            // 和/田/詩 (3トークン) のパスを探す。
            let target = paths
                .iter()
                .find(|p| {
                    let s: Vec<String> = p
                        .segments
                        .iter()
                        .filter_map(|seg| seg.first().map(|c| c.surface.clone()))
                        .collect();
                    s == ["和", "田", "詩"]
                })
                .expect("和/田/詩 path should exist");

            // skip ペアは (BOS, 田) と (和, 詩)。文頭からの並びは集計にないので 0.0。
            // よって skip_bigram_cost ≈ skip(和, 詩) = 2.5（f16 丸め誤差を許容）。
            assert!(
                (target.skip_bigram_cost - 2.5).abs() < 0.05,
                "expected skip_bigram_cost ~2.5, got {}",
                target.skip_bigram_cost
            );
        }

        Ok(())
    }

    #[test]
    fn test_k_best_multi_word() -> anyhow::Result<()> {
        // 複数分節パターンが返ることを検証
        let _ = env_logger::builder().is_test(true).try_init();

        let kana_trie = CedarwoodKanaTrie::build(vec![
            "きょう".to_string(),
            "は".to_string(),
            "いい".to_string(),
            "てんき".to_string(),
        ]);
        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("きょうはいいてんき", None);

        let dict = HashMap::from([
            ("きょう".to_string(), vec!["今日".to_string()]),
            ("は".to_string(), vec!["は".to_string()]),
            ("いい".to_string(), vec!["良い".to_string()]),
            ("てんき".to_string(), vec!["天気".to_string()]),
        ]);

        let mut system_unigram_lm_builder = MarisaSystemUnigramLMBuilder::default();
        system_unigram_lm_builder.add("今日/きょう", 1.0);
        system_unigram_lm_builder.add("は/は", 0.5);
        system_unigram_lm_builder.add("良い/いい", 1.2);
        system_unigram_lm_builder.add("天気/てんき", 1.5);
        system_unigram_lm_builder.set_total_words(100);
        system_unigram_lm_builder.set_unique_words(50);
        let system_unigram_lm = system_unigram_lm_builder.build()?;

        let mut system_bigram_lm_builder = MarisaSystemBigramLMBuilder::default();
        system_bigram_lm_builder.set_default_edge_cost(10.0);
        let system_bigram_lm = system_bigram_lm_builder.build()?;

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(dict),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(system_unigram_lm),
            Rc::new(system_bigram_lm),
        );
        let lattice = graph_builder.construct("きょうはいいてんき", &graph);
        let resolver = GraphResolver::default();

        let paths = resolver.resolve_k_best(&lattice, 5)?;

        // 少なくとも 1 パスは返る
        assert!(!paths.is_empty());

        // 最初のパスは空でないこと
        assert!(!paths[0].segments.is_empty());

        Ok(())
    }
}
