use std::ops::Range;

use anyhow::Context;

use crate::graph::candidate::Candidate;
use crate::graph::graph_resolver::KBestPath;
use crate::left_context::LeftContext;

pub trait HenkanEngine {
    fn learn(&mut self, candidates: &[Candidate]);

    /// [`Self::learn`] に加えて、直前の単語とのつながりも覚える。
    fn learn_with_context(&mut self, candidates: &[Candidate], context: &LeftContext);

    /// 単語について学習した内容を忘れる。学習した内容がなければ `false` を返す。
    fn forget(&mut self, word: &Candidate) -> bool;

    /// 確定した語句を、続きの予測に使うために覚える。
    fn learn_phrase(&mut self, words: &[Candidate]);

    /// 覚えた語句のうち、読みが `prefixes` のどれかで始まるものを、よく使う順に `limit` 個まで返す。
    fn predict(&self, prefixes: &[String], limit: usize) -> Vec<Vec<Candidate>>;

    /// 覚えた語句を忘れる。覚えていなければ `false` を返す。
    fn forget_phrase(&mut self, words: &[Candidate]) -> bool;

    fn convert(
        &self,
        yomi: &str,
        force_ranges: Option<&[Range<usize>]>,
    ) -> anyhow::Result<Vec<Vec<Candidate>>>;

    /// k-best ビタビで上位 k 個の分節パターンを返す。
    /// 各パスは分節パターン（文節×漢字候補）と真のパスコストを持つ。
    fn convert_k_best(
        &self,
        yomi: &str,
        force_ranges: Option<&[Range<usize>]>,
        k: usize,
    ) -> anyhow::Result<Vec<KBestPath>>;

    /// 直前の単語に続くものとして [`Self::convert_k_best`] を行う。
    /// `context` が空なら結果は同じになる。
    fn convert_k_best_with_context(
        &self,
        yomi: &str,
        force_ranges: Option<&[Range<usize>]>,
        k: usize,
        context: &LeftContext,
    ) -> anyhow::Result<Vec<KBestPath>>;

    /// 一番安い変換結果の `rerank_cost`。読みがどのくらい自然かを比べるときに使う。
    ///
    /// 文字 n-gram で選び直した第 1 候補は、一番安いとは限らない。
    fn lowest_cost(&self, yomi: &str, context: &LeftContext) -> anyhow::Result<f32> {
        let paths = self.convert_k_best_with_context(yomi, None, 1, context)?;
        let cost = paths.iter().map(|path| path.rerank_cost).reduce(f32::min);
        cost.context("変換結果がありません")
    }
}
