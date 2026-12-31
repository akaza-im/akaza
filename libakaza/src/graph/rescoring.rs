//! 文字 n-gram の確率を使って、変換の第 1 候補を選び直す。
//!
//! 単語 bigram だけでは選べない候補を、文字の並びの出やすさで選ぶ。手がかりは重みを掛けて足す。
//! 値の決め方と効果は `docs/src/internals/notes/reranking-features-2026-12.md` を参照。

use std::fs::File;
use std::path::Path;

use anyhow::Context;
use log::warn;
use memmap2::Mmap;

use crate::graph::word_node::{BOS_TOKEN_KEY, EOS_TOKEN_KEY, WordNode};
use crate::lm::char_ngram::normalize;
use crate::lm::char_ngram::table::{CharNgram, State};
use crate::user_side_data::pair_index::PairIndex;

// 重みは、リランキング後のコスト、文字の並びの確率 (log10)、表にない文字の数、今の第 1 候補かどうか。
// ReRankingWeights のデフォルト値を使い、CC-100 の文で決めた。Anthy コーパスは評価だけに使った
const COST_WEIGHT: f64 = -0.661;
const PROB_WEIGHT: f64 = 0.703;
const UNKNOWN_CHAR_WEIGHT: f64 = -9.129;
const FIRST_BONUS: f64 = 0.331;
/// `training-corpus` にある単語の並び 1 つごとの加点。例文で直した変換が戻らないようにする
const CORPUS_PAIR_BONUS: f64 = 0.5;
/// ユーザーが確定したことのある並び 1 つごとの加点。直した変換が、続けて入力しても戻らないようにする
const USER_PAIR_BONUS: f64 = 1.5;
/// すべてユーザーが確定したことのある並びでできた候補への加点
const ALL_USER_PAIRS_BONUS: f64 = 5.0;

/// 選び直す候補
pub(crate) struct RescoringPath {
    pub surface: String,
    /// 今の第 1 候補かどうか
    pub is_first: bool,
    /// リランキング後のコスト
    pub cost: f32,
    /// 並びの総数。文頭と文末も数える
    pub pairs: usize,
    /// ユーザーが確定したことのある並びの数
    pub user_pairs: usize,
    /// `training-corpus` にある並びの数
    pub corpus_pairs: usize,
}

impl RescoringPath {
    fn is_all_learned(&self) -> bool {
        self.user_pairs == self.pairs
    }
}

pub struct Rescorer {
    table: CharNgram<Mmap>,
    corpus_pairs: PairIndex,
}

impl Rescorer {
    /// `table` は `akaza-data make-char-ngram` で作った表、`corpus_pairs` は
    /// `akaza-data make-corpus-pairs` で作った一覧。一覧はなくてもよい
    pub fn load(table: &Path, corpus_pairs: &Path) -> anyhow::Result<Self> {
        let file = File::open(table).with_context(|| table.display().to_string())?;
        // SAFETY: モデルは置き換えるときに別のファイルとして書くので、開いている間に中身は変わらない
        let table = CharNgram::open(unsafe { Mmap::map(&file) }?)?;
        let mut pairs = PairIndex::default();
        if corpus_pairs.exists() {
            let text = std::fs::read_to_string(corpus_pairs)
                .with_context(|| corpus_pairs.display().to_string())?;
            for line in text.lines() {
                pairs.set(line, 1);
            }
        } else {
            warn!("{corpus_pairs:?} がないので、例文で直した変換が選び直しで戻ることがあります");
        }
        Ok(Rescorer {
            table,
            corpus_pairs: pairs,
        })
    }

    pub(crate) fn count_corpus_pairs<'a>(
        &self,
        nodes: impl Iterator<Item = &'a WordNode>,
    ) -> usize {
        let word = |key: &str| self.corpus_pairs.word(key);
        let mut count = 0;
        let mut prev = word(BOS_TOKEN_KEY);
        for next in nodes
            .map(|node| word(node.key()))
            .chain([word(EOS_TOKEN_KEY)])
        {
            count += self.corpus_pairs.count(prev, next).is_some() as usize;
            prev = next;
        }
        count
    }

    /// 一番良い候補の番号を返す。今の第 1 候補のままでよいときは `None`
    ///
    /// `context` は直前に確定した文字列。文頭なら `None`
    pub(crate) fn choose(&self, context: Option<&str>, paths: &[RescoringPath]) -> Option<usize> {
        let first = paths.iter().position(|it| it.is_first)?;
        // ユーザーが確定したとおりの候補は、文字の並びの出やすさで変えない
        if paths.len() == 1 || paths[first].is_all_learned() {
            return None;
        }
        let mut start = match context {
            Some(_) => State::default(),
            None => self.table.begin(),
        };
        self.score(&mut start, context.unwrap_or_default());

        let mut best = (first, self.total(&start, &paths[first]));
        for (index, path) in paths.iter().enumerate() {
            let score = self.total(&start, path);
            if score > best.1 {
                best = (index, score);
            }
        }
        (best.0 != first).then_some(best.0)
    }

    fn total(&self, start: &State, path: &RescoringPath) -> f64 {
        let (prob, unknown) = self.score(&mut start.clone(), &path.surface);
        let mut score = COST_WEIGHT * path.cost as f64
            + PROB_WEIGHT * prob
            + UNKNOWN_CHAR_WEIGHT * unknown as f64
            + CORPUS_PAIR_BONUS * path.corpus_pairs as f64
            + USER_PAIR_BONUS * path.user_pairs as f64;
        if path.is_first {
            score += FIRST_BONUS;
        }
        if path.is_all_learned() {
            score += ALL_USER_PAIRS_BONUS;
        }
        score
    }

    /// `text` の確率 (log10) と、表にない文字の数。表にない文字は、確率に足さずに数える
    fn score(&self, state: &mut State, text: &str) -> (f64, usize) {
        let (mut total, mut unknown) = (0.0, 0);
        for c in normalize(text).chars() {
            let id = self.table.char_id(c);
            let prob = self.table.step(state, id);
            match id {
                Some(_) => total += prob as f64,
                None => unknown += 1,
            }
        }
        (total, unknown)
    }
}
