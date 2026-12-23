use std::cell::RefCell;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

use akaza_session::input_mode::InputMode;
use akaza_session::{CandidateList, Frontend, Preedit, Session, key};
use libakaza::config::Config;
use libakaza::engine::base::HenkanEngine;
use libakaza::graph::candidate::Candidate;
use libakaza::graph::graph_resolver::KBestPath;

/// よみと、文節ごとの候補。よみの同じ項目が複数あれば、分節パターンの候補になる
type Path1 = (
    &'static str,
    &'static [(&'static str, &'static [&'static str])],
);
const PATHS: &[Path1] = &[
    ("きしゃ", &[("きしゃ", &["記者", "汽車"])]),
    ("きしゃ", &[("き", &["木"]), ("しゃ", &["社"])]),
    (
        "わたしの",
        &[("わたし", &["私", "渡し", "わたし"]), ("の", &["の", "野"])],
    ),
    ("みじかい", &[("みじかい", &["短い", "短"])]),
    (
        "かず",
        &[(
            "かず",
            &[
                "一", "二", "三", "四", "五", "六", "七", "八", "九", "十", "百", "千",
            ],
        )],
    ),
];

/// 決まった結果を返す変換エンジン。学習した内容を記録する
struct FakeEngine {
    learned: Rc<RefCell<Vec<String>>>,
}

impl HenkanEngine for FakeEngine {
    fn learn(&mut self, candidates: &[Candidate]) {
        let words: Vec<_> = candidates.iter().map(|it| it.surface.as_str()).collect();
        self.learned.borrow_mut().push(words.join("/"));
    }

    fn convert(
        &self,
        _yomi: &str,
        _force_ranges: Option<&[Range<usize>]>,
    ) -> anyhow::Result<Vec<Vec<Candidate>>> {
        unimplemented!("Session は convert_k_best だけを使う")
    }

    /// 分節を指定されたら、その範囲をひらがなのまま返す
    fn convert_k_best(
        &self,
        yomi: &str,
        force_ranges: Option<&[Range<usize>]>,
        k: usize,
    ) -> anyhow::Result<Vec<KBestPath>> {
        let hiragana = |s: &str| vec![Candidate::new(s, s, 0.0)];
        if let Some(ranges) = force_ranges.filter(|it| !it.is_empty()) {
            let segments = ranges.iter().map(|it| hiragana(&yomi[it.clone()]));
            return Ok(vec![path(segments.collect())]);
        }
        let mut paths: Vec<_> = PATHS
            .iter()
            .filter(|(key, _)| *key == yomi)
            .map(|(_, segments)| {
                let candidates = |(yomi, surfaces): &(&str, &[&str])| {
                    let surfaces = surfaces.iter();
                    surfaces.map(|it| Candidate::new(yomi, it, 0.0)).collect()
                };
                path(segments.iter().map(candidates).collect())
            })
            .take(k)
            .collect();
        if paths.is_empty() {
            paths.push(path(vec![hiragana(yomi)]));
        }
        Ok(paths)
    }
}

fn path(segments: Vec<Vec<Candidate>>) -> KBestPath {
    KBestPath {
        segments,
        cost: 0.0,
        viterbi_cost: 0.0,
        unigram_cost: 0.0,
        bigram_cost: 0.0,
        unknown_bigram_cost: 0.0,
        unknown_bigram_count: 0,
        token_count: 0,
        rerank_cost: 0.0,
        word_ids: vec![],
        skip_bigram_cost: 0.0,
    }
}

/// 画面に出ているはずの内容
#[derive(Default)]
pub struct Screen {
    pub committed: String,
    pub preedit: String,
    pub highlight: Range<usize>,
    pub auxiliary_text: Option<String>,
    /// 隠れているときは空
    pub candidates: Vec<String>,
    pub cursor_pos: usize,
    pub input_mode: Option<&'static str>,
}

impl Frontend for Screen {
    fn commit_text(&mut self, text: &str) {
        self.committed += text;
    }

    fn update_preedit(&mut self, preedit: Preedit) {
        assert!(preedit.highlight.start <= preedit.highlight.end);
        assert!(preedit.highlight.end <= preedit.text.chars().count());
        self.preedit = preedit.text.to_string();
        self.highlight = preedit.highlight;
    }

    fn hide_preedit(&mut self) {
        self.preedit.clear();
    }

    fn update_auxiliary_text(&mut self, text: Option<&str>) {
        self.auxiliary_text = text.map(str::to_string);
    }

    fn update_candidates(&mut self, candidates: &CandidateList, visible: bool) {
        self.candidates = if visible {
            candidates.candidates().to_vec()
        } else {
            vec![]
        };
        self.cursor_pos = candidates.cursor_pos();
    }

    fn update_input_mode(&mut self, input_mode: &InputMode) {
        self.input_mode = Some(input_mode.prop_name);
    }
}

pub struct Harness {
    pub session: Session,
    pub screen: Screen,
    learned: Rc<RefCell<Vec<String>>>,
}

impl Harness {
    pub fn new() -> Self {
        Self::with_config(|_| {})
    }

    pub fn with_config(edit: impl FnOnce(&mut Config)) -> Self {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let resource = |path: &str| repo.join(path).to_string_lossy().into_owned();
        let mut config = Config {
            romkan: resource("romkan/default.json"),
            keymap: resource("keymap/default.json"),
            live_conversion: false,
            ..Default::default()
        };
        edit(&mut config);
        let learned = Rc::default();
        let engine = FakeEngine {
            learned: Rc::clone(&learned),
        };
        Self {
            session: Session::new(Box::new(engine), &config, keyval_from_name).unwrap(),
            screen: Screen::default(),
            learned,
        }
    }

    /// `S-Right` のように、キーマップと同じ書き方でキーを送る。消費されたら `true` を返す
    pub fn send_key(&mut self, name: &str) -> bool {
        let (modifiers, name) = if let Some(name) = name.strip_prefix("C-S-") {
            (key::CONTROL_MASK | key::SHIFT_MASK, name)
        } else if let Some(name) = name.strip_prefix("C-") {
            (key::CONTROL_MASK, name)
        } else if let Some(name) = name.strip_prefix("S-") {
            (key::SHIFT_MASK, name)
        } else {
            (0, name)
        };
        let keyval = keyval_from_name(name).unwrap_or_else(|| panic!("Unknown key: {name}"));
        self.session
            .process_key_event(&mut self.screen, keyval, 0, modifiers)
    }

    /// 消費されるはずのキーを送る
    #[track_caller]
    pub fn press(&mut self, name: &str) {
        assert!(self.send_key(name), "key was not handled: {name}");
    }

    #[track_caller]
    pub fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.press(&ch.to_string());
        }
    }

    pub fn learned(&self) -> Vec<String> {
        self.learned.borrow().clone()
    }
}

fn keyval_from_name(name: &str) -> Option<u32> {
    let keyval = match name {
        "space" => 0x20,
        "BackSpace" => 0xff08,
        "Tab" => 0xff09,
        "Return" => 0xff0d,
        "Escape" => 0xff1b,
        "Home" => 0xff50,
        "Left" => 0xff51,
        "Up" => 0xff52,
        "Right" => 0xff53,
        "Down" => 0xff54,
        "Page_Up" => 0xff55,
        "Page_Down" => 0xff56,
        "F7" => 0xffc4,
        "Muhenkan" => 0xff22,
        "Henkan" => 0xff23,
        _ => {
            let mut chars = name.chars();
            return chars
                .next()
                .filter(|_| chars.next().is_none())
                .map(u32::from);
        }
    };
    Some(keyval)
}
