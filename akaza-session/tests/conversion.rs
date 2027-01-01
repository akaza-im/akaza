//! 実際のモデルと辞書を使い、打つキーから変換結果までを確かめる。
//!
//! issue やレビューで指摘された例を `data/conversion.tsv` に並べ、直したものが戻らないようにする。
//! モデルと SKK-JISYO.L が要るので、普段は動かさない。CI ではモデルを作ったあとに動かす。
//!
//! ```bash
//! make -C default-model evaluate   # モデルを作り、SKK-JISYO.L を取ってくる
//! cargo test --release -p akaza-session --test conversion -- --ignored
//! ```

use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use akaza_session::input_mode::InputMode;
use akaza_session::{CandidateList, Frontend, Preedit, Session, key};
use anyhow::{Context, Result};
use libakaza::config::{Config, DictConfig, DictEncoding, DictType, DictUsage, EngineConfig};
use libakaza::engine::base::HenkanEngine;
use libakaza::engine::bigram_word_viterbi_engine::BigramWordViterbiEngineBuilder;
use libakaza::graph::candidate::Candidate;
use libakaza::graph::graph_resolver::KBestPath;
use libakaza::graph::reranking::ReRankingWeights;
use libakaza::left_context::LeftContext;

const SPACE: u32 = 0x20;
const RETURN: u32 = 0xff0d;

/// 1 つのエンジンを、複数の Session で使い回す。`learns` が偽なら、確定しても学習しない
struct SharedEngine {
    engine: Rc<RefCell<Box<dyn HenkanEngine>>>,
    learns: bool,
}

impl HenkanEngine for SharedEngine {
    fn learn(&mut self, candidates: &[Candidate]) {
        if self.learns {
            self.engine.borrow_mut().learn(candidates);
        }
    }

    fn learn_with_context(&mut self, candidates: &[Candidate], context: &LeftContext) {
        if self.learns {
            (self.engine.borrow_mut()).learn_with_context(candidates, context);
        }
    }

    fn forget(&mut self, _word: &Candidate) -> bool {
        false
    }

    fn learn_phrase(&mut self, _words: &[Candidate]) {}

    fn predict(&self, _prefixes: &[String], _limit: usize) -> Vec<Vec<Candidate>> {
        vec![]
    }

    fn forget_phrase(&mut self, _words: &[Candidate]) -> bool {
        false
    }

    fn convert(
        &self,
        yomi: &str,
        force_ranges: Option<&[Range<usize>]>,
    ) -> Result<Vec<Vec<Candidate>>> {
        self.engine.borrow().convert(yomi, force_ranges)
    }

    fn convert_k_best(
        &self,
        yomi: &str,
        force_ranges: Option<&[Range<usize>]>,
        k: usize,
    ) -> Result<Vec<KBestPath>> {
        self.engine.borrow().convert_k_best(yomi, force_ranges, k)
    }

    fn convert_k_best_with_context(
        &self,
        yomi: &str,
        force_ranges: Option<&[Range<usize>]>,
        k: usize,
        context: &LeftContext,
    ) -> Result<Vec<KBestPath>> {
        (self.engine.borrow()).convert_k_best_with_context(yomi, force_ranges, k, context)
    }

    fn lowest_cost(&self, yomi: &str, context: &LeftContext) -> Result<f32> {
        self.engine.borrow().lowest_cost(yomi, context)
    }
}

#[derive(Default)]
struct Screen {
    committed: String,
    preedit: String,
    candidates: Vec<String>,
}

impl Frontend for Screen {
    fn commit_text(&mut self, text: &str) {
        self.committed += text;
    }

    fn update_preedit(&mut self, preedit: Preedit) {
        self.preedit = preedit.text.to_string();
    }

    fn hide_preedit(&mut self) {
        self.preedit.clear();
    }

    fn update_auxiliary_text(&mut self, _text: Option<&str>) {}

    fn update_candidates(&mut self, list: &CandidateList, _is_visible: bool) {
        self.candidates = list.candidates().to_vec();
    }

    fn update_input_mode(&mut self, _mode: &InputMode) {}
}

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn build_engine() -> Result<Rc<RefCell<Box<dyn HenkanEngine>>>> {
    let model = std::env::var("AKAZA_TEST_MODEL_DIR")
        .map_or_else(|_| repository().join("default-model/data"), PathBuf::from);
    let dict = std::env::var("AKAZA_TEST_SKK_JISYO_L").map_or_else(
        |_| repository().join("default-model/work/skk/SKK-JISYO.L"),
        PathBuf::from,
    );
    // 読めない辞書は無視されるので、先に確かめる
    for path in [model.join("unigram.model"), dict.clone()] {
        anyhow::ensure!(path.exists(), "{} がない", path.display());
    }
    let engine = BigramWordViterbiEngineBuilder::new(EngineConfig {
        model: model.to_string_lossy().to_string(),
        dict_cache: false,
        reranking_weights: ReRankingWeights::default(),
        convert_k: 10,
        dicts: vec![DictConfig {
            path: dict.to_string_lossy().to_string(),
            encoding: DictEncoding::EucJp,
            dict_type: DictType::SKK,
            usage: DictUsage::Normal,
        }],
    })
    .build()?;
    Ok(Rc::new(RefCell::new(Box::new(engine))))
}

fn new_session(engine: &Rc<RefCell<Box<dyn HenkanEngine>>>, learns: bool) -> Result<Session> {
    let path = |name: &str| repository().join(name).to_string_lossy().to_string();
    let config = Config {
        romkan: path("romkan/default.json"),
        keymap: path("keymap/default.json"),
        correct_typos: true,
        ..Config::default()
    };
    let engine = SharedEngine {
        engine: engine.clone(),
        learns,
    };
    Session::new(Box::new(engine), &config, |name| {
        Some(match name {
            "space" => SPACE,
            "Return" => RETURN,
            _ if name.chars().count() == 1 => name.chars().next()? as u32,
            _ => return None,
        })
    })
}

fn press(session: &mut Session, screen: &mut Screen, key: u32) {
    let is_upper = char::from_u32(key).is_some_and(|it| it.is_ascii_uppercase());
    let modifiers = if is_upper { key::SHIFT_MASK } else { 0 };
    session.process_key_event(screen, key, 0, modifiers);
}

/// `keys` を打ってスペースを押し、変換結果を返す
fn convert(session: &mut Session, keys: &str) -> String {
    let mut screen = Screen::default();
    for c in keys.chars() {
        press(session, &mut screen, c as u32);
    }
    press(session, &mut screen, SPACE);
    session.reset(&mut Screen::default());
    screen.committed + &screen.preedit
}

/// `keys` を変換し、最初の文節で `surface` を選んで 1 回確定する
fn commit(session: &mut Session, keys: &str, surface: &str) {
    let mut screen = Screen::default();
    for c in keys.chars() {
        press(session, &mut screen, c as u32);
    }
    press(session, &mut screen, SPACE);
    let index = (screen.candidates.iter()).position(|it| it == surface);
    for _ in 0..index.unwrap_or_else(|| {
        panic!(
            "「{keys}」の候補に「{surface}」がない {:?}",
            screen.candidates
        )
    }) {
        session.cursor_down(&mut screen);
    }
    press(session, &mut screen, RETURN);
    assert!(screen.committed.starts_with(surface), "{keys}");
    session.reset(&mut Screen::default());
}

/// 指摘された例が、最後まで期待どおりに変換されるか
#[test]
#[ignore = "モデルと SKK-JISYO.L が要る"]
fn test_reported_conversions() -> Result<()> {
    let engine = build_engine()?;
    let mut session = new_session(&engine, false)?;
    let mut count = 0;
    let mut failures = vec![];
    for (i, line) in include_str!("data/conversion.tsv").lines().enumerate() {
        // 「#744」のような指摘元と区別するため、コメントは「# 」で始める
        if line.is_empty() || line.starts_with("# ") {
            continue;
        }
        let mut columns = line.split('\t');
        let mut next = || columns.next().with_context(|| format!("{} 行目", i + 1));
        let (source, keys, expected) = (next()?, next()?, next()?);
        count += 1;
        let got = convert(&mut session, keys);
        if got != expected {
            failures.push(format!("{source}: {keys} → {got} (期待は {expected})"));
        }
    }
    assert!(count > 200, "{count} 件しか調べていない");
    assert!(
        failures.is_empty(),
        "{count} 件のうち {} 件\n{}",
        failures.len(),
        failures.join("\n")
    );
    Ok(())
}

/// 確定して学習したあとも、ほかの数字の変換が変わらないか
#[test]
#[ignore = "モデルと SKK-JISYO.L が要る"]
fn test_conversions_after_learning() -> Result<()> {
    // (指摘元, 変換する入力, 選ぶ候補, 学習したあとの入力と期待する結果)
    type Case = (
        &'static str,
        &'static str,
        &'static str,
        &'static [(&'static str, &'static str)],
    );
    let cases: [Case; 8] = [
        ("#722", "1", "1", &[("1i", "1位")]),
        ("#722", "1ha", "1", &[("1i", "1位")]),
        ("#722", "1ga", "1", &[("1i", "1位")]),
        ("#713", "3ha", "3", &[("3i", "3位"), ("3dai", "3代")]),
        (
            "#747",
            "3",
            "三",
            &[
                ("-3", "-3"),
                ("+3", "+3"),
                ("kionnha-3do", "気温は-3度"),
                ("x=3", "x＝3"),
                ("3%", "3%"),
                ("1e-3", "1e-3"),
                ("1e+3", "1e+3"),
                ("3e-5", "3e-5"),
                ("3x4", "3x4"),
                ("3mg", "3mg"),
                ("12/3", "12/3"),
                ("3", "三"),
            ],
        ),
        ("#716", "daisann", "第", &[("tanakasann", "田中さん")]),
        ("#741", "3ninn", "三人", &[("3ninn", "三人")]),
        ("#741", "kyuuhunn", "９分", &[("kyuuhunn", "９分")]),
    ];
    for (source, keys, surface, expectations) in cases {
        let engine = build_engine()?;
        let mut session = new_session(&engine, true)?;
        commit(&mut session, keys, surface);
        for (keys, expected) in expectations {
            assert_eq!(&convert(&mut session, keys), expected, "{source}: {keys}");
        }
    }
    Ok(())
}
