use std::collections::BTreeSet;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{Context, bail};
use serde::Deserialize;

use libakaza::config::{DictConfig, DictEncoding, DictType, DictUsage, EngineConfig};
use libakaza::engine::base::HenkanEngine;
use libakaza::engine::bigram_word_viterbi_engine::BigramWordViterbiEngineBuilder;
use libakaza::graph::candidate::Candidate;
use libakaza::graph::graph_resolver::KBestPath;
use libakaza::graph::reranking::ReRankingWeights;
use libakaza::left_context::LeftContext;

use crate::tokenizer::base::AkazaTokenizer;
use crate::tokenizer::vibrato::VibratoTokenizer;

/// AJIMEE-Bench の evaluation_items.json の 1 問。評価に使う項目だけを読む。
#[derive(Debug, Deserialize)]
struct Item {
    /// 左文脈。ない問題では空文字列
    context_text: String,
    /// カタカナ表記の読み
    input: String,
    /// 許容される変換結果
    expected_output: Vec<String>,
}

pub struct EvaluateAjimeeOptions<'a> {
    pub items: &'a str,
    pub eucjp_dict: &'a [String],
    pub utf8_dict: &'a [String],
    pub model_dir: String,
    /// 左文脈を単語に分けるための Vibrato の辞書。省略すると左文脈を使わない
    pub vibrato_dict: Option<&'a str>,
    pub k_best: usize,
    pub num_candidates: usize,
    pub reranking_weights: ReRankingWeights,
}

/// 1 問の採点結果
struct Score {
    /// 第 1 候補が正解
    top1: bool,
    /// k-best のパスのどれかが正解
    in_paths: bool,
    /// k-best の各パスで、文節ごとの候補を選び直せば正解になる
    in_combinations: bool,
    /// 最も近い正解との編集距離
    distance: usize,
    /// 最も近い正解の文字数
    reference_len: usize,
}

#[derive(Default)]
struct Summary {
    total: usize,
    top1: usize,
    in_paths: usize,
    in_combinations: usize,
    distance: usize,
    reference_len: usize,
    /// 問題ごとの CER の合計
    cer_sum: f64,
}

impl Summary {
    fn add(&mut self, score: &Score) {
        self.total += 1;
        self.top1 += usize::from(score.top1);
        self.in_paths += usize::from(score.in_paths);
        self.in_combinations += usize::from(score.in_combinations);
        self.distance += score.distance;
        self.reference_len += score.reference_len;
        self.cer_sum += score.distance as f64 / score.reference_len as f64;
    }

    fn print(&self, label: &str, k_best: usize, num_candidates: usize) {
        if self.total == 0 {
            return;
        }
        let total = self.total as f64;
        let rate = |n: usize| format!("{:.1}% ({}/{})", 100.0 * n as f64 / total, n, self.total);
        println!("{label}: {} 問", self.total);
        println!("  Acc@1: {}", rate(self.top1));
        println!(
            "  CER: {:.2}% (問題ごとの平均: {:.2}%)",
            100.0 * self.distance as f64 / self.reference_len as f64,
            100.0 * self.cer_sum / total,
        );
        println!("  {k_best} パスの上限: {}", rate(self.in_paths));
        println!(
            "  各文節の候補 {num_candidates} 件の組み合わせの上限: {}",
            rate(self.in_combinations)
        );
    }
}

/// AJIMEE-Bench で変換精度を評価する。
///
/// 左文脈は、学習コーパスと同じ方法で単語に分けてから渡す。
///
/// https://github.com/azooKey/AJIMEE-Bench
pub fn evaluate_ajimee(opts: EvaluateAjimeeOptions) -> anyhow::Result<()> {
    let items = load_items(opts.items)?;
    if items.is_empty() {
        bail!("No evaluation items found: {}", opts.items);
    }

    let engine = BigramWordViterbiEngineBuilder::new(EngineConfig {
        dicts: dict_configs(opts.eucjp_dict, opts.utf8_dict)?,
        model: opts.model_dir,
        dict_cache: false,
        reranking_weights: opts.reranking_weights,
        // convert_k_best を直接呼ぶため convert_k は未使用
        convert_k: opts.k_best,
    })
    .build()?;

    let tokenizer = opts
        .vibrato_dict
        .map(|path| VibratoTokenizer::new(path, None).with_context(|| format!("File: {path}")))
        .transpose()?;

    let mut all = Summary::default();
    let mut without_context = Summary::default();
    let mut with_context = Summary::default();

    for item in &items {
        let yomi = katakana_to_hiragana(&item.input);
        let context = match &tokenizer {
            Some(tokenizer) => parse_context(&tokenizer.tokenize(&item.context_text, false)?),
            None => LeftContext::default(),
        };
        let paths = engine.convert_k_best_with_context(&yomi, None, opts.k_best, &context)?;
        let surfaces = path_surfaces(&paths, opts.num_candidates);
        let score = score(&item.expected_output, &surfaces);

        if !score.top1 {
            let tag = if score.in_paths {
                "IN-PATHS"
            } else if score.in_combinations {
                "IN-COMBINATIONS"
            } else {
                "BAD"
            };
            println!(
                "[{tag}] {yomi} => expected={}, akaza={}",
                item.expected_output.join("|"),
                top1_surface(&surfaces),
            );
        }

        all.add(&score);
        if item.context_text.is_empty() {
            without_context.add(&score);
        } else {
            with_context.add(&score);
        }
    }

    let with_context_label = if tokenizer.is_some() {
        "左文脈あり"
    } else {
        "左文脈あり (左文脈は未使用)"
    };
    for (label, summary) in [
        ("全体", &all),
        ("左文脈なし", &without_context),
        (with_context_label, &with_context),
    ] {
        summary.print(label, opts.k_best, opts.num_candidates);
    }

    Ok(())
}

/// `表層/よみ` を空白でつないだものを左文脈にする
fn parse_context(tokenized: &str) -> LeftContext {
    let words: Vec<Candidate> = tokenized
        .split(' ')
        .filter_map(|word| word.rsplit_once('/'))
        .filter(|(surface, _)| !surface.is_empty())
        .map(|(surface, yomi)| Candidate::new(yomi, surface, 0.0))
        .collect();
    LeftContext::new(&words)
}

fn load_items(path: &str) -> anyhow::Result<Vec<Item>> {
    let file = File::open(path).with_context(|| format!("File: {path}"))?;
    let items: Vec<Item> =
        serde_json::from_reader(BufReader::new(file)).with_context(|| format!("File: {path}"))?;
    for item in &items {
        if item.expected_output.iter().all(|s| s.is_empty()) {
            bail!("expected_output is empty: {}", item.input);
        }
    }
    Ok(items)
}

/// エンジンは読めない辞書を無視して動き続ける。
/// 辞書が欠けたまま測ると数字の意味が変わるので、ここでエラーにする。
fn dict_configs(eucjp: &[String], utf8: &[String]) -> anyhow::Result<Vec<DictConfig>> {
    let eucjp = eucjp.iter().map(|path| (path, DictEncoding::EucJp));
    let utf8 = utf8.iter().map(|path| (path, DictEncoding::Utf8));
    eucjp
        .chain(utf8)
        .map(|(path, encoding)| {
            if !Path::new(path).is_file() {
                bail!("Dictionary not found: {path}");
            }
            Ok(DictConfig {
                dict_type: DictType::SKK,
                encoding,
                path: path.clone(),
                usage: DictUsage::Normal,
            })
        })
        .collect()
}

fn katakana_to_hiragana(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// 各パスを、文節ごとの候補の表層形 (上位 num_candidates 件) にする
fn path_surfaces(paths: &[KBestPath], num_candidates: usize) -> Vec<Vec<Vec<String>>> {
    paths
        .iter()
        .map(|path| {
            path.segments
                .iter()
                .map(|segment| {
                    segment
                        .iter()
                        .take(num_candidates)
                        .map(|c| c.surface_with_dynamic())
                        .collect()
                })
                .collect()
        })
        .collect()
}

fn first_candidates(path: &[Vec<String>]) -> String {
    path.iter()
        .filter_map(|segment| segment.first())
        .map(String::as_str)
        .collect()
}

fn top1_surface(paths: &[Vec<Vec<String>>]) -> String {
    paths
        .first()
        .map(|p| first_candidates(p))
        .unwrap_or_default()
}

fn score(expected: &[String], paths: &[Vec<Vec<String>>]) -> Score {
    let got = top1_surface(paths);
    // 正解が複数あるときは、CER が最小になるものと比べる
    let (distance, reference_len) = expected
        .iter()
        .filter(|e| !e.is_empty())
        .map(|e| (levenshtein(e, &got), e.chars().count()))
        .min_by(|a, b| (a.0 * b.1).cmp(&(b.0 * a.1)))
        .expect("expected_output is validated in load_items");

    Score {
        top1: expected.contains(&got),
        in_paths: paths
            .iter()
            .any(|p| expected.contains(&first_candidates(p))),
        in_combinations: paths
            .iter()
            .any(|p| expected.iter().any(|e| can_compose(p, e))),
        distance,
        reference_len,
    }
}

/// 各文節から候補を 1 つずつ選んでつなげると target になるか
fn can_compose(path: &[Vec<String>], target: &str) -> bool {
    // target の先頭から何バイト目まで一致させられるかの集合
    let mut positions = BTreeSet::from([0]);
    for segment in path {
        positions = positions
            .iter()
            .flat_map(|&pos| {
                segment
                    .iter()
                    .filter(move |surface| target[pos..].starts_with(surface.as_str()))
                    .map(move |surface| pos + surface.len())
            })
            .collect();
    }
    positions.contains(&target.len())
}

/// 文字単位の編集距離
fn levenshtein(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let substitution = prev[j] + usize::from(ca != *cb);
            cur.push(substitution.min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    // AJIMEE-Bench の問題はライセンスの都合で引用せず、自作の例だけを使う。

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn path(segments: &[&[&str]]) -> Vec<Vec<String>> {
        segments.iter().map(|s| strings(s)).collect()
    }

    #[test]
    fn parses_tokenized_context() {
        assert_eq!(
            parse_context("私/わたし の/の"),
            LeftContext::new(&[
                Candidate::new("わたし", "私", 0.0),
                Candidate::new("の", "の", 0.0),
            ])
        );
        assert!(parse_context("").is_empty());
    }

    #[test]
    fn converts_katakana_to_hiragana() {
        assert_eq!(
            katakana_to_hiragana("ヴァイオリンヲ、ヒク・ー"),
            "ゔぁいおりんを、ひく・ー"
        );
    }

    #[test]
    fn levenshtein_counts_characters() {
        assert_eq!(levenshtein("", ""), 0);
        assert_eq!(levenshtein("", "赤座"), 2);
        assert_eq!(levenshtein("今日は雨", "今日は雨"), 0);
        assert_eq!(levenshtein("今日は雨", "京は飴"), 3);
        assert_eq!(levenshtein("今日は雨", "今日雨"), 1);
    }

    #[test]
    fn can_compose_picks_one_candidate_per_segment() {
        let p = path(&[&["京", "今日"], &["は", "葉"], &["飴", "雨"]]);
        assert!(can_compose(&p, "今日は雨"));
        assert!(!can_compose(&p, "今日は"));
        assert!(!can_compose(&p, "今日は雨だ"));
        assert!(!can_compose(&p, "昨日は雨"));
    }

    #[test]
    fn can_compose_keeps_all_prefixes() {
        // 最初の文節で短い方を選ばないと最後まで届かない
        let p = path(&[&["ああ", "あ"], &["あい"]]);
        assert!(can_compose(&p, "ああい"));
    }

    #[test]
    fn score_distinguishes_where_the_answer_is() {
        let expected = strings(&["今日は雨"]);
        let wrong = path(&[&["京"], &["は"], &["雨"]]);
        let right = path(&[&["今日"], &["は"], &["雨"]]);
        let hidden = path(&[&["京", "今日"], &["は"], &["雨"]]);

        let s = score(&expected, &[right.clone(), wrong.clone()]);
        assert!(s.top1 && s.in_paths && s.in_combinations);
        assert_eq!((s.distance, s.reference_len), (0, 4));

        let s = score(&expected, &[wrong.clone(), right]);
        assert!(!s.top1 && s.in_paths && s.in_combinations);
        assert_eq!((s.distance, s.reference_len), (2, 4));

        let s = score(&expected, &[hidden]);
        assert!(!s.top1 && !s.in_paths && s.in_combinations);

        let s = score(&expected, &[wrong]);
        assert!(!s.top1 && !s.in_paths && !s.in_combinations);
    }

    #[test]
    fn score_uses_the_closest_expected_output() {
        let p = path(&[&["雨の為"]]);
        let s = score(&strings(&["雨のため", "雨の為"]), std::slice::from_ref(&p));
        assert!(s.top1);
        assert_eq!((s.distance, s.reference_len), (0, 3));

        // 変換結果が空でも採点できる
        let s = score(&strings(&["雨"]), &[]);
        assert!(!s.top1);
        assert_eq!((s.distance, s.reference_len), (1, 1));
    }

    #[test]
    fn missing_dictionary_is_an_error() {
        assert!(dict_configs(&strings(&["/nonexistent/SKK-JISYO.L"]), &[]).is_err());
    }
}
