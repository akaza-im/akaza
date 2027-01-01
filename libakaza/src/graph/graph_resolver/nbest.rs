//! 選び直しのための候補を、安い順に取り出す。
//!
//! k-best ビタビの k を大きくすると、使わない経路まで全ノードで計算するので遅い。ここでは、前向きの計算で
//! 求めた「文頭からそのノードまでの最小コスト」を見積もりに使い、文末から A* でたどる。

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use super::{Edge, GraphResolver, KBestPath, NodeInfo, Position, Positions, position_at};
use crate::graph::candidate::Candidate;
use crate::graph::graph_builder::is_number;
use crate::graph::reranking::ReRankingWeights;
use crate::graph::rescoring::{Rescorer, RescoringPath};
use crate::graph::word_node::WordNode;
use crate::lm::char_ngram::normalize;
use crate::user_side_data::user_data::UserData;

/// 取り出す経路の数。同じ表記の経路が混ざるので、選び直す候補の数より多く取る
const MAX_PATHS: usize = 80;
/// 選び直す候補 (表記の違うもの) の数
const MAX_CANDIDATES: usize = 20;
/// 見積もりが上限を超えても、これだけは余分にたどる。見積もりには、skip-bigram の祖父ノードの違いの分だけ
/// 誤差がある
const SLACK: f32 = 0.5;
/// 途中の経路の数の上限。超えたら、そこまでに見つかった経路だけを使う。
///
/// 「====」のように同じ記号が並ぶと、コストの同じ経路の数が文字数とともに爆発的に増え、メモリを使い切る。
/// ふつうの文では数千、長い入力でも 2 万ほどに収まる
const MAX_PARTIALS: usize = 50_000;

type NodeRef<'a> = (&'a WordNode, &'a NodeInfo);

/// 文末から途中までの経路
struct Partial {
    /// 終了位置と、その一覧の中の番号
    end_pos: usize,
    index: usize,
    /// ここより後ろのコスト
    tail_cost: f32,
    /// 次のノードまでの経路の番号。EOS では `None`
    next: Option<usize>,
}

/// 見積もりの小さい順に取り出すためのもの。同点なら先に入れた方が先
struct Queued {
    estimate: f32,
    partial: usize,
}

impl Ord for Queued {
    fn cmp(&self, other: &Self) -> Ordering {
        let estimate = other.estimate.total_cmp(&self.estimate);
        estimate.then(other.partial.cmp(&self.partial))
    }
}
impl PartialOrd for Queued {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Queued {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Queued {}

/// 安い方から `len` 番目のコストを覚える
struct Limit {
    len: usize,
    costs: BinaryHeap<Cost>,
}

#[derive(PartialEq)]
struct Cost(f32);
impl Eq for Cost {}
impl Ord for Cost {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}
impl PartialOrd for Cost {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Limit {
    fn add(&mut self, cost: f32) {
        self.costs.push(Cost(cost));
        if self.costs.len() > self.len {
            self.costs.pop();
        }
    }

    fn get(&self) -> f32 {
        if self.costs.len() < self.len {
            return f32::INFINITY;
        }
        self.costs.peek().map_or(f32::INFINITY, |it| it.0)
    }
}

/// 入力した文字 `typed` が、`surface` に順番どおり残っているか。全角でもよい
fn keeps_typed(surface: &str, typed: &[char]) -> bool {
    let mut rest = typed.iter();
    let mut next = rest.next();
    for c in normalize(surface).chars() {
        if next == Some(&c) {
            next = rest.next();
        }
    }
    next.is_none()
}

/// 読みにある数字と記号のうち、選び直しで変えてはいけないもの。
///
/// 数字と記号は別々に確かめる。「19-18」が「十九-十八」になっていても、「-」は守る。
fn chars_to_keep(first: &str, yomi: &str) -> Vec<Vec<char>> {
    [char::is_ascii_digit, char::is_ascii_punctuation]
        .into_iter()
        .map(|is_target: fn(&char) -> bool| yomi.chars().filter(is_target).collect())
        .filter(|typed: &Vec<char>| keeps_typed(first, typed))
        .collect()
}

/// 経路上のノードと、その終了位置のノードの一覧
#[derive(Clone, Copy)]
pub(super) struct Step<'a> {
    pub node: &'a WordNode,
    info: &'a NodeInfo,
    pub position: &'a Position<'a>,
}

/// 計算の終わった前向きの結果と、そこで使ったもの
pub(super) struct Search<'a> {
    pub resolver: &'a GraphResolver,
    pub positions: &'a Positions<'a>,
    pub user_data: &'a UserData,
    pub node_before_start: Option<&'a (&'a WordNode, NodeInfo)>,
    pub bos_for_context: Option<&'a (&'a WordNode, NodeInfo)>,
    pub bos_word_id: Option<i32>,
    /// 言語モデルにも学習データにもない並びのコスト
    pub unknown_edge_cost: f32,
}

impl<'a> Search<'a> {
    /// `paths` の先頭より良い候補があれば、その経路を返す
    pub fn rescore(
        &self,
        paths: &[KBestPath],
        weights: &ReRankingWeights,
        rescorer: &Rescorer,
    ) -> Option<(KBestPath, Vec<Step<'a>>)> {
        let first = paths.first()?;
        let first: String = first
            .segments
            .iter()
            .filter_map(|segment| segment.first())
            .map(Candidate::surface_with_dynamic)
            .collect();

        let mut found: Vec<(KBestPath, Vec<Step>)> = self.paths();
        for (path, _) in &mut found {
            path.rerank_cost = weights.cost(path);
        }
        found.sort_by(|a, b| a.0.rerank_cost.total_cmp(&b.0.rerank_cost));

        let yomi: String = (found.first()?.1.iter())
            .map(|step| step.node.yomi())
            .collect();
        let kept = chars_to_keep(&first, &yomi);

        let mut candidates: Vec<RescoringPath> = Vec::with_capacity(MAX_CANDIDATES);
        let mut indexes = Vec::with_capacity(MAX_CANDIDATES);
        for (index, (path, steps)) in found.iter().enumerate() {
            let surface: String = steps
                .iter()
                .map(|step| Candidate::new("", step.node.surface(), 0.0).surface_with_dynamic())
                .collect();
            let is_first = surface == first;
            if candidates.iter().any(|it| it.surface == surface)
                || (indexes.len() >= MAX_CANDIDATES && !is_first)
                // 「007」を「七」に、「3.5」を「3・5」にするような、打った数字や記号が消える候補には変えない
                || !kept.iter().all(|typed| keeps_typed(&surface, typed))
            {
                continue;
            }
            let pairs = self.user_pairs(steps);
            candidates.push(RescoringPath {
                surface,
                is_first,
                cost: path.rerank_cost,
                user_pairs: pairs,
                corpus_pairs: rescorer.count_corpus_pairs(steps.iter().map(|step| step.node)),
                pairs: steps.len() + 1
                    - (steps.iter()).filter(|it| is_typed_number(it.node)).count(),
            });
            indexes.push(index);
        }
        let start = &position_at(self.positions, 0)?.nodes[0];
        let context = self.bos_for_context.map(|_| {
            let before = self
                .node_before_start
                .map_or("", |(node, _)| node.surface());
            format!("{before}{}", start.surface())
        });
        let best = rescorer.choose(context.as_deref(), &candidates)?;
        Some(found.swap_remove(indexes[best]))
    }

    /// 学習済みの並びの数。文頭と文末も数える。
    ///
    /// 「1は」を 1 回確定しただけで、文頭の「1」を優先して「1位」を「1イ」にしないように、
    /// 打ったとおりの数字に入る並びは数えない。「３」や「三」を選んだときは、選んだ表記を
    /// 続けて使えるように数える
    fn user_pairs(&self, steps: &[Step]) -> usize {
        let is_learned = |a: &NodeInfo, b: &NodeInfo| {
            self.user_data
                .bigram_cost(a.user_words, b.user_words)
                .is_some()
        };
        let (Some(start), Some(eos)) = (
            position_at(self.positions, 0),
            self.positions.last().and_then(Option::as_ref),
        ) else {
            return 0;
        };
        let (Some(first), Some(last)) = (steps.first(), steps.last()) else {
            return 0;
        };
        // 直前の単語からの並びか、文頭からの並びのどちらかを学習していればよい
        let from_start = !is_typed_number(first.node)
            && (is_learned(&start.infos[0], first.info)
                || (self.bos_for_context).is_some_and(|(_, bos)| is_learned(bos, first.info)));
        let between = steps
            .windows(2)
            .filter(|it| !is_typed_number(it[1].node) && is_learned(it[0].info, it[1].info));
        from_start as usize + between.count() + is_learned(last.info, &eos.infos[0]) as usize
    }

    fn node(&self, partial: &Partial) -> (NodeRef<'a>, &'a Position<'a>) {
        let position = self.positions[partial.end_pos]
            .as_ref()
            .expect("経路のノードは一覧の中にある");
        let index = partial.index;
        ((&position.nodes[index], &position.infos[index]), position)
    }

    fn edge(&self, position: &Position, index: usize, prev: &Position, prev_index: usize) -> Edge {
        let unknown_cost = self.unknown_edge_cost;
        position.edges.get(index, prev, prev_index, unknown_cost)
    }

    /// 安い順に、おおむね [`MAX_PATHS`] 本の経路を返す。[`MAX_PARTIALS`] を超えたら、少ないか空のこともある
    fn paths(&self) -> Vec<(KBestPath, Vec<Step<'a>>)> {
        let weight = self.resolver.skip_bigram_weight;
        let skip_cost = |a: NodeRef, b: NodeRef| {
            if weight == 0.0 {
                return 0.0;
            }
            weight * (self.resolver).skip_bigram_cost(a, b, self.user_data, self.bos_word_id)
        };

        let mut partials = vec![Partial {
            end_pos: self.positions.len() - 1,
            index: 0,
            tail_cost: 0.0,
            next: None,
        }];
        let mut queue = BinaryHeap::from([Queued {
            estimate: 0.0,
            partial: 0,
        }]);
        let mut limit = Limit {
            len: MAX_PATHS,
            costs: BinaryHeap::with_capacity(MAX_PATHS + 1),
        };
        let mut paths = Vec::with_capacity(MAX_PATHS);
        let mut children: Vec<(f32, Partial)> = Vec::new();

        while partials.len() <= MAX_PARTIALS
            && let Some(Queued { estimate, partial }) = queue.pop()
        {
            let current = &partials[partial];
            if current.end_pos == 0 {
                if let Some(first) = current.next {
                    paths.push(self.to_path(&partials, first, estimate));
                }
                if paths.len() >= MAX_PATHS {
                    break;
                }
                continue;
            }
            let ((node, info), position) = self.node(current);
            let Some(prev) = position_at(self.positions, node.start_pos) else {
                continue;
            };
            // 次のノード。EOS には skip-bigram を使わない
            let next = (current.next)
                .map(|next| &partials[next])
                .filter(|next| next.next.is_some())
                .map(|next| self.node(next).0);
            let is_start = node.start_pos == 0;
            let mut tail_cost = current.tail_cost + info.cost.cost;
            if let (true, Some((before, before_info)), true) =
                (is_start, self.node_before_start, current.next.is_some())
            {
                tail_cost += skip_cost((before, before_info), (node, info));
            }

            let max = limit.get() + SLACK;
            children.clear();
            for (index, &head_cost) in prev.best_costs.iter().enumerate() {
                let (edge_cost, _) = self.edge(position, current.index, prev, index);
                let mut tail_cost = tail_cost + edge_cost;
                if head_cost + tail_cost > max {
                    continue;
                }
                if let Some(next) = next {
                    tail_cost += skip_cost((&prev.nodes[index], &prev.infos[index]), next);
                    if head_cost + tail_cost > max {
                        continue;
                    }
                }
                children.push((
                    head_cost + tail_cost,
                    Partial {
                        end_pos: node.start_pos as usize,
                        index,
                        tail_cost,
                        next: Some(partial),
                    },
                ));
            }
            // 一番安い子は、今の経路の続きなので数えない。ほかの子は、別の経路になる
            let cheapest = children
                .iter()
                .enumerate()
                .min_by(|a, b| a.1.0.total_cmp(&b.1.0))
                .map(|(i, _)| i);
            for (i, (estimate, child)) in children.drain(..).enumerate() {
                if Some(i) != cheapest {
                    limit.add(estimate);
                }
                queue.push(Queued {
                    estimate,
                    partial: partials.len(),
                });
                partials.push(child);
            }
        }
        paths
    }

    /// 先頭のノードから文末までたどり、リランキングに使うコストの内訳を求める
    fn to_path(&self, partials: &[Partial], first: usize, cost: f32) -> (KBestPath, Vec<Step<'a>>) {
        let mut path = KBestPath {
            cost,
            viterbi_cost: cost,
            ..Default::default()
        };
        let mut steps = Vec::new();
        let mut current = &partials[first];
        // 前のノードがある位置と、一覧の中での番号
        let mut prev = (position_at(self.positions, 0).expect("始点はいつもある"), 0);
        loop {
            let ((node, info), position) = self.node(current);
            let (edge_cost, is_known) = self.edge(position, current.index, prev.0, prev.1);
            if is_known {
                path.bigram_cost += edge_cost;
            } else {
                path.unknown_bigram_cost += edge_cost;
                path.unknown_bigram_count += 1;
            }
            let Some(next) = current.next else {
                break;
            };
            path.unigram_cost += info.cost.cost;
            path.token_count += 1;
            path.word_ids.push(node.word_id_and_score.map(|(id, _)| id));
            steps.push(Step {
                node,
                info,
                position,
            });
            prev = (position, current.index);
            current = &partials[next];
        }
        if self.resolver.skip_bigram_weight != 0.0 {
            let rest = cost - path.unigram_cost - path.bigram_cost - path.unknown_bigram_cost;
            path.skip_bigram_cost = rest / self.resolver.skip_bigram_weight;
        }
        (path, steps)
    }
}

/// 打ったとおりの数字かどうか
fn is_typed_number(node: &WordNode) -> bool {
    is_number(node.yomi()) && node.surface() == node.yomi()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_must_remain_in_order() {
        let typed = ['0', '7'];
        assert!(keeps_typed("07号", &typed));
        assert!(keeps_typed("０７号", &typed));
        assert!(!keeps_typed("七号", &typed));
        assert!(!keeps_typed("70号", &typed));
        assert!(keeps_typed("七号", &[]));
    }

    #[test]
    fn digits_and_symbols_are_kept_separately() {
        let none: Vec<char> = vec![];
        assert_eq!(
            chars_to_keep("3.5倍", "3.5ばい"),
            [vec!['3', '5'], vec!['.']]
        );
        assert_eq!(chars_to_keep("十九-十八", "19-18"), [vec!['-',]]);
        assert_eq!(chars_to_keep("19～18", "19-18"), [vec!['1', '9', '1', '8']]);
        assert_eq!(chars_to_keep("記者", "きしゃ"), [none.clone(), none]);
    }
}
