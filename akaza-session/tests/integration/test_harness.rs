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
use libakaza::left_context::LeftContext;
use libakaza::user_side_data::user_data::UserData;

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
    ("とけい", &[("とけ", &["溶け"]), ("い", &["い"])]),
    ("とけい", &[("とけい", &["時計"])]),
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

/// 決まった結果を返す変換エンジン。学習した内容を記録する。
///
/// 学習しても候補の順は変わらないが、忘れた候補は、その文節の最後に回る
struct FakeEngine {
    forgotten: Vec<String>,
    /// 予測は、本物の実装を使う
    user_data: UserData,
    learned: Rc<RefCell<Vec<String>>>,
}

impl HenkanEngine for FakeEngine {
    fn learn(&mut self, _candidates: &[Candidate]) {
        unimplemented!("Session は learn_with_context だけを使う")
    }

    fn learn_with_context(&mut self, candidates: &[Candidate], _context: &LeftContext) {
        let words: Vec<_> = candidates.iter().map(|it| it.surface.as_str()).collect();
        self.learned.borrow_mut().push(words.join("/"));
    }

    /// 「短」だけは、学習していないことにする
    fn forget(&mut self, word: &Candidate) -> bool {
        if word.surface == "短" {
            return false;
        }
        self.forgotten.push(word.surface.clone());
        true
    }

    fn learn_phrase(&mut self, words: &[Candidate]) {
        self.user_data.record_phrase(words);
    }

    fn predict(&self, prefixes: &[String], limit: usize) -> Vec<Vec<Candidate>> {
        self.user_data.predict(prefixes, limit)
    }

    fn forget_phrase(&mut self, words: &[Candidate]) -> bool {
        self.user_data.forget_phrase(words)
    }

    fn convert(
        &self,
        _yomi: &str,
        _force_ranges: Option<&[Range<usize>]>,
    ) -> anyhow::Result<Vec<Vec<Candidate>>> {
        unimplemented!("Session は convert_k_best_with_context だけを使う")
    }

    fn convert_k_best(
        &self,
        _yomi: &str,
        _force_ranges: Option<&[Range<usize>]>,
        _k: usize,
    ) -> anyhow::Result<Vec<KBestPath>> {
        unimplemented!("Session は convert_k_best_with_context だけを使う")
    }

    /// 分節を指定されたら、その範囲をひらがなのまま返す。
    /// 直前の単語があるときは、候補を逆の順に並べる
    fn convert_k_best_with_context(
        &self,
        yomi: &str,
        force_ranges: Option<&[Range<usize>]>,
        k: usize,
        context: &LeftContext,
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
                    let candidates = surfaces.iter().map(|it| Candidate::new(yomi, it, 0.0));
                    if context.is_empty() {
                        candidates.collect()
                    } else {
                        candidates.rev().collect()
                    }
                };
                path(segments.iter().map(candidates).collect())
            })
            .take(k)
            .collect();
        for segment in paths.iter_mut().flat_map(|it| &mut it.segments) {
            segment.sort_by_key(|it| self.forgotten.contains(&it.surface));
        }
        // 複数の経路を求めると、並べ替えで先頭が変わることがある
        if yomi == "とけい" {
            paths.reverse();
        }
        // 知らない読みと、かなにならなかった文字があると、コストが上がる
        let mut cost = 10.0 * yomi.matches(|c: char| c.is_ascii_alphabetic()).count() as f32;
        if paths.is_empty() {
            paths.push(path(vec![hiragana(yomi)]));
            cost += 10.0 * yomi.chars().count() as f32;
        }
        for path in &mut paths {
            path.rerank_cost = cost;
        }
        Ok(paths)
    }
}

pub fn path(segments: Vec<Vec<Candidate>>) -> KBestPath {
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
#[derive(Debug, Clone, Default)]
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
        let learned = Rc::default();
        let engine = FakeEngine {
            forgotten: vec![],
            user_data: UserData::default(),
            learned: Rc::clone(&learned),
        };
        Self::with_engine(Box::new(engine), learned, edit)
    }

    /// `learned` には、`engine` が学習した内容が入る
    pub fn with_engine(
        engine: Box<dyn HenkanEngine>,
        learned: Rc<RefCell<Vec<String>>>,
        edit: impl FnOnce(&mut Config),
    ) -> Self {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let resource = |path: &str| repo.join(path).to_string_lossy().into_owned();
        let mut config = Config {
            romkan: resource("romkan/default.json"),
            keymap: resource("keymap/default.json"),
            live_conversion: false,
            use_prediction: true,
            correct_typos: true,
            ..Default::default()
        };
        edit(&mut config);
        Self {
            session: Session::new(engine, &config, keyval_from_name).unwrap(),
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
        "End" => 0xff57,
        "KP_2" => 0xffb2,
        "KP_3" => 0xffb3,
        "KP_Subtract" => 0xffad,
        "KP_Decimal" => 0xffae,
        "F6" => 0xffc3,
        "F7" => 0xffc4,
        "F8" => 0xffc5,
        "F9" => 0xffc6,
        "F10" => 0xffc7,
        "Muhenkan" => 0xff22,
        "Henkan" => 0xff23,
        "Delete" => 0xffff,
        "Shift_L" => 0xffe1,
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
