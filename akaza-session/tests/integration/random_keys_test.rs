//! ランダムなキー操作を流し、どんな順番で操作しても守られるはずの性質を確かめる。
//!
//! 失敗すると、proptest が短くしたキーの並びを表示する。原因を直したら、その並びを
//! `session_test.rs` にふつうのテストとして足す。
//! 回数を増やすには `PROPTEST_CASES=100000 cargo test --release -p akaza-session --test integration random`

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Once;

use kelp::{ConvOption, h2z, kata2hira, z2h};
use proptest::prelude::*;
use proptest::sample::select;

use libakaza::config::{Config, SpaceStyle};
use libakaza::engine::base::HenkanEngine;
use libakaza::graph::candidate::Candidate;
use libakaza::graph::graph_resolver::KBestPath;
use libakaza::left_context::LeftContext;
use libakaza::romkan::RomKanConverter;
use libakaza::user_side_data::user_data::UserData;

use super::test_harness::{Harness, Screen, path};

/// 候補の区別に使う印。[`reading`] で取り除くと読みに戻る
const MARKS: Range<u32> = 0xe000..0xe010;

/// どんな読みでも変換でき、変換結果から読みがわかる変換エンジン
struct ReversibleEngine {
    user_data: UserData,
    learned: Rc<RefCell<Vec<String>>>,
}

impl ReversibleEngine {
    fn clause(yomi: &str, context: &LeftContext) -> Vec<Candidate> {
        // 1 候補だけのものから、2 ページになるものまで作る
        let count = yomi.bytes().map(usize::from).sum::<usize>() % 13;
        let mut clause = vec![Candidate::new(yomi, yomi, 0.0)];
        clause.extend(MARKS.take(count).map(|mark| {
            let mark = char::from_u32(mark).unwrap();
            Candidate::new(yomi, &format!("{mark}{yomi}"), 0.0)
        }));
        // 第 1 候補の長さと、直前の語の影響を変える
        let shift = (count / 2 + !context.is_empty() as usize) % clause.len();
        clause.rotate_left(shift);
        clause
    }
}

impl HenkanEngine for ReversibleEngine {
    fn learn(&mut self, _candidates: &[Candidate]) {
        unimplemented!()
    }

    fn learn_with_context(&mut self, candidates: &[Candidate], _context: &LeftContext) {
        let text = candidates.iter().map(|it| it.surface.as_str()).collect();
        self.learned.borrow_mut().push(text);
    }

    fn forget(&mut self, word: &Candidate) -> bool {
        word.yomi.chars().count() > 1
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
        unimplemented!()
    }

    fn convert_k_best(
        &self,
        _yomi: &str,
        _force_ranges: Option<&[Range<usize>]>,
        _k: usize,
    ) -> anyhow::Result<Vec<KBestPath>> {
        unimplemented!()
    }

    fn convert_k_best_with_context(
        &self,
        yomi: &str,
        force_ranges: Option<&[Range<usize>]>,
        k: usize,
        context: &LeftContext,
    ) -> anyhow::Result<Vec<KBestPath>> {
        assert!(!yomi.is_empty(), "空の読みを変換しようとした");
        let clause = |range: Range<usize>| Self::clause(&yomi[range], context);
        if let Some(ranges) = force_ranges.filter(|it| !it.is_empty()) {
            let mut end = 0;
            for range in ranges {
                assert_eq!(range.start, end, "文節が連続していない: {ranges:?} {yomi}");
                assert!(range.start < range.end, "空の文節: {ranges:?} {yomi}");
                end = range.end;
            }
            assert_eq!(end, yomi.len(), "文節が読みと合わない: {ranges:?} {yomi}");
            return Ok(vec![path(ranges.iter().cloned().map(clause).collect())]);
        }
        let split = |size: usize| {
            let mut starts: Vec<_> = yomi.char_indices().map(|(i, _)| i).step_by(size).collect();
            starts.push(yomi.len());
            path(starts.windows(2).map(|it| clause(it[0]..it[1])).collect())
        };
        // 同じ区切りになる経路は、本物のエンジンと同じく 1 つにする
        let len = yomi.chars().count();
        let mut paths: Vec<_> = [3, len, 2, 1].map(split).into();
        paths.dedup_by_key(|it| it.segments.len());
        paths.truncate(k);
        // かなにならなかった文字があれば、打ち間違いの補正が働く
        let unconverted = yomi.matches(|c: char| c.is_ascii_lowercase()).count();
        for path in &mut paths {
            path.rerank_cost = 10.0 * unconverted as f32;
        }
        Ok(paths)
    }
}

/// 変換結果やカタカナを、比べられるように、ひらがなと半角の英数字にそろえる
fn reading(text: &str) -> String {
    let text: String = text
        .chars()
        .filter(|c| !MARKS.contains(&u32::from(*c)))
        .collect();
    let kana = ConvOption {
        kana: true,
        ascii: false,
        digit: false,
        ..Default::default()
    };
    let ascii = ConvOption {
        kana: false,
        ascii: true,
        digit: true,
        ..Default::default()
    };
    z2h(&kata2hira(&h2z(&text, kana), ConvOption::default()), ascii)
}

/// 処理中に出た `error!` を、失敗として扱う。内部の矛盾を見つけたときにも出るため
struct ErrorLog;

thread_local! {
    static ERRORS: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}

impl log::Log for ErrorLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() == log::Level::Error
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            ERRORS.with_borrow_mut(|it| it.push(record.args().to_string()));
        }
    }

    fn flush(&self) {}
}

fn harness(edit: impl FnOnce(&mut Config)) -> Harness {
    static LOGGER: Once = Once::new();
    LOGGER.call_once(|| {
        log::set_logger(&ErrorLog).unwrap();
        log::set_max_level(log::LevelFilter::Error);
    });
    let learned = Rc::default();
    let engine = ReversibleEngine {
        user_data: UserData::default(),
        learned: Rc::clone(&learned),
    };
    let t = Harness::with_engine(Box::new(engine), learned, edit);
    ERRORS.take();
    t
}

/// アプリケーションに渡ったキーが入力する文字
fn char_typed_by_application(key: &str) -> Option<char> {
    let key = key.strip_prefix("S-").unwrap_or(key);
    match key {
        "space" => Some(' '),
        "KP_2" => Some('2'),
        "KP_3" => Some('3'),
        "KP_Subtract" => Some('-'),
        "KP_Decimal" => Some('.'),
        _ => key.chars().next().filter(|_| key.chars().count() == 1),
    }
}

/// キーを 1 つ送り、どの設定でも成り立つ性質を確かめる
fn press(t: &mut Harness, key: &str) -> Result<bool, TestCaseError> {
    let before = t.screen.clone();
    let learned = t.learned().len();
    let handled = match key {
        // 入力メソッドフレームワークから呼ばれる操作
        "commit" => {
            t.session.commit(&mut t.screen);
            true
        }
        "click 0" | "click 3" if before.candidates.is_empty() => true,
        "click 0" => {
            t.session.click_candidate(&mut t.screen, 0);
            true
        }
        "click 3" => {
            t.session.click_candidate(&mut t.screen, 3);
            true
        }
        _ => t.send_key(key),
    };
    let errors = ERRORS.take();
    prop_assert!(errors.is_empty(), "{key}: {errors:?}");

    let after = &t.screen;
    let committed = after.committed[before.committed.len()..].to_string();
    if !committed.is_empty() && !before.preedit.is_empty() {
        let is_pending_n = before.preedit.ends_with('n') || before.preedit.ends_with("ny");
        prop_assert!(
            committed == before.preedit || is_pending_n || key.starts_with("click"),
            "{key}: 表示と違うものを確定した: {before:?} -> {after:?}"
        );
    }
    for text in &t.learned()[learned..] {
        prop_assert!(
            committed.starts_with(text.as_str()),
            "{key}: 確定していないものを学習した: {text} {before:?} -> {after:?}"
        );
    }
    if after.preedit.is_empty() {
        prop_assert!(
            after.candidates.is_empty() && after.auxiliary_text.is_none(),
            "{key}: 入力がないのに候補が残っている: {before:?} -> {after:?}"
        );
    }
    if !after.candidates.is_empty() {
        prop_assert!(after.cursor_pos < after.candidates.len());
    }
    if ["Return", "Home", "End", "commit"].contains(&key) {
        prop_assert!(
            after.preedit.is_empty(),
            "{key}: 確定しても入力が残っている: {before:?} -> {after:?}"
        );
    }
    if !handled {
        let is_navigation = [
            "Tab",
            "Left",
            "Right",
            "Up",
            "Down",
            "S-Left",
            "S-Right",
            "Page_Up",
            "Page_Down",
        ]
        .contains(&key);
        prop_assert!(
            !is_navigation || after.preedit.is_empty(),
            "{key}: 確定していない文字があるのに、カーソルや入力欄が動く: {before:?} -> {after:?}"
        );
    }
    if !handled && let Some(c) = char_typed_by_application(key) {
        prop_assert!(
            after.preedit.is_empty(),
            "{key}: 確定していない文字の前に入力される: {before:?} -> {after:?}"
        );
        t.screen.committed.push(c);
    }
    Ok(handled)
}

/// 見えている内容だけを比べるための文字列
fn visible(screen: &Screen) -> String {
    let mut screen = screen.clone();
    screen.input_mode = None;
    if screen.preedit.is_empty() {
        screen.highlight = 0..0;
    }
    if screen.candidates.is_empty() {
        screen.cursor_pos = 0;
    }
    format!("{screen:?}")
}

/// 打ったローマ字と、画面の表示を比べる
struct Checker {
    t: Harness,
    romkan: RomKanConverter,
    /// 確定していないローマ字
    raw: String,
    /// 変換や候補の選択をしたか
    converted: bool,
    /// 変換した直後で、まだ候補を選ぶ操作をしていないか
    just_converted: bool,
}

impl Checker {
    fn new() -> Self {
        let romkan = concat!(env!("CARGO_MANIFEST_DIR"), "/../romkan/default.json");
        Checker {
            t: harness(plain),
            romkan: RomKanConverter::new(romkan).unwrap(),
            raw: String::new(),
            converted: false,
            just_converted: false,
        }
    }

    fn press(&mut self, key: &str) -> Result<(), TestCaseError> {
        let before = self.t.screen.clone();
        let learned_before = self.t.learned().len();
        let handled = press(&mut self.t, key)?;
        let after = self.t.screen.clone();
        let committed = after.committed != before.committed;
        let just_converted = std::mem::take(&mut self.just_converted);
        // 印があるのは、変換結果を表示していたとき。確定したら、そのまま学習する
        if committed && before.preedit.contains(|c| MARKS.contains(&u32::from(c))) {
            prop_assert!(
                self.t.learned().len() == learned_before + 1,
                "{key}: 変換して確定したのに学習していない: {before:?} -> {after:?}"
            );
            let text = self.t.learned().last().unwrap().clone();
            prop_assert!(
                text == before.preedit || key.starts_with("click"),
                "{key}: 学習した内容が表示と違う: {text} {before:?} -> {after:?}"
            );
        }

        let typed = char_typed_by_application(key).filter(|c| *c != ' ');
        if committed {
            self.raw.clear();
        }
        match key {
            "BackSpace" if handled => {
                // 変換していたら、変換をやめるだけのこともある
                if !self.converted || !self.shows_raw(&after) {
                    if self.romkan.is_latin_input(&self.raw) {
                        // 「Go」のように英字のまま表示しているときは、必ず 1 文字だけ消える
                        self.raw.pop();
                    } else {
                        self.raw = self.romkan.remove_last_char(&self.raw);
                    }
                }
                self.converted = false;
            }
            "Escape" => self.converted = false,
            _ => {}
        }
        if committed && before.preedit.is_empty() && after.preedit.is_empty() {
            // 全角英数では、打った文字がすぐに確定する
            let text = &after.committed[before.committed.len()..];
            let typed = char_typed_by_application(key).map(String::from);
            prop_assert_eq!(Some(reading(text).replace('\u{3000}', " ")), typed);
        } else if let Some(c) = typed.filter(|_| handled) {
            // 変換中の数字は、候補の番号になる
            let index = c.to_digit(10).map(|it| (it as usize + 9) % 10);
            let is_selection = self.converted
                && !just_converted
                && !committed
                && !before.candidates.is_empty()
                && index.is_some_and(|it| after.cursor_pos == before.cursor_pos / 10 * 10 + it)
                && self.shows_raw(&after);
            if !is_selection {
                prop_assert!(
                    self.converted || !committed,
                    "{key}: 変換していないのに確定した: {before:?} -> {after:?}"
                );
                self.raw.push(c);
                self.converted = false;
            }
        } else if committed {
            self.converted = false;
        } else if handled
            && !["BackSpace", "Escape", "commit"].contains(&key)
            && !key.starts_with("click")
            // 割り当てた操作がない矢印キーなどは、何も起きない
            && (key == "space" || visible(&before) != visible(&after))
        {
            self.just_converted = key == "space" && !self.converted;
            self.converted = true;
        }
        prop_assert!(
            self.shows_raw(&after),
            "{key}: 入力した {:?} と表示が合わない: {before:?} -> {after:?}",
            self.raw
        );
        if !self.converted
            && let Some(yomi) = &after.auxiliary_text
        {
            prop_assert_eq!(
                reading(yomi),
                reading(&after.preedit),
                "{}: {:?}",
                key,
                after
            );
        }
        if self.converted && !after.candidates.is_empty() {
            prop_assert!(
                after.preedit.contains(&after.candidates[after.cursor_pos]),
                "{key}: 選んでいる候補と表示が合わない: {before:?} -> {after:?}"
            );
        }
        Ok(())
    }

    /// 画面に、打った文字が過不足なく出ているか
    fn shows_raw(&self, screen: &Screen) -> bool {
        let (fixed, pending) = self.romkan.split_pending_n(&self.raw);
        let shown = reading(&screen.preedit);
        [
            self.romkan.to_hiragana(&self.raw),
            self.romkan.to_hiragana(fixed) + pending,
            self.raw.clone(),
        ]
        .iter()
        .any(|it| reading(it) == shown)
    }
}

/// 入力するキー。短い語は、変換や予測が働く読みを作りやすくするために入れている
fn typing() -> impl Strategy<Value = Vec<&'static str>> {
    let word = |it: &[&'static str]| Just(it.to_vec());
    prop_oneof![
        4 => select(&["a", "i", "u", "k", "s", "t", "n", "y", "h", "'"][..]).prop_map(|it| vec![it]),
        3 => select(&["0", "1", "2", "3", "9", "-", ".", ",", "/"][..]).prop_map(|it| vec![it]),
        1 => select(&["KP_2", "KP_3", "KP_Subtract", "KP_Decimal"][..]).prop_map(|it| vec![it]),
        1 => select(&["S-K", "S-A", "S-!", "S-(", "S-)", "[", "]", "S-~", "S-%", "=", "x", "z"][..])
            .prop_map(|it| vec![it]),
        1 => word(&["S-G", "o"]),
        2 => word(&["k", "a", "n", "a"]),
        2 => word(&["n", "i", "h", "o", "n", "n"]),
        1 => word(&["1", "0", "k", "m"]),
    ]
}

fn operation() -> impl Strategy<Value = Vec<&'static str>> {
    prop_oneof![
        4 => Just("space"),
        3 => Just("BackSpace"),
        2 => select(&["Return", "Escape", "Tab"][..]),
        4 => select(&["Left", "Right", "Up", "Down", "S-Left", "S-Right"][..]),
        1 => select(&["Page_Up", "Page_Down", "C-Delete", "Home", "End"][..]),
        1 => select(&["click 0", "click 3", "commit"][..]),
        1 => select(&["F6", "F7", "F8", "F9", "F10"][..]),
    ]
    .prop_map(|it| vec![it])
}

fn mode() -> impl Strategy<Value = Vec<&'static str>> {
    select(&["C-S-j", "C-S-k", "C-S-l", "Muhenkan", "Henkan", "Shift_L"][..])
        .prop_map(|it| vec![it])
}

fn keys() -> impl Strategy<Value = Vec<Vec<&'static str>>> {
    let key = prop_oneof![10 => typing(), 10 => operation(), 1 => mode()];
    prop::collection::vec(key, 0..30)
}

fn keys_with_emoji() -> impl Strategy<Value = Vec<Vec<&'static str>>> {
    let emoji = select(vec![
        vec!["S-:"],
        vec!["S-:", "e", "y", "e", "s"],
        vec!["S-:", "1", "0", "0"],
    ]);
    let key = prop_oneof![10 => typing(), 10 => operation(), 1 => mode(), 2 => emoji];
    prop::collection::vec(key, 0..30)
}

fn plain(config: &mut Config) {
    config.correct_typos = false;
    config.use_prediction = false;
}

proptest! {
    // 失敗した入力は、ファイルに残すかわりに、ふつうのテストとして足す
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    /// 打った文字は、どんな操作をしても、過不足なく表示され、表示されたとおりに確定する
    #[test]
    fn random_keys_keep_typed_text(keys in keys()) {
        let mut checker = Checker::new();
        for key in keys.concat() {
            checker.press(key)?;
        }
    }

    /// 変換を取り消して続きを打つと、はじめからそう打ったときと同じ結果になる。
    /// 確定したあとも、前の操作の影響は残らない
    #[test]
    fn random_keys_leave_no_trace(keys in keys(), live_conversion: bool) {
        let edit = |config: &mut Config| {
            plain(config);
            config.live_conversion = live_conversion;
        };
        let mut t = harness(edit);
        let mut checker = Checker::new();
        for key in keys.concat() {
            press(&mut t, key)?;
            checker.press(key)?;
        }
        press(&mut t, "Escape")?;
        // ライブ変換では、Escape で入力を消す
        let raw = if live_conversion { String::new() } else { checker.raw };
        t.session.clear_left_context();
        let mode = t.session.input_mode();
        let mut fresh = harness(edit);
        fresh.session.set_input_mode(&mut fresh.screen, &mode);
        for c in raw.chars() {
            fresh.send_key(&c.to_string());
        }
        for key in ["k", "a", "n", "space", "Right", "space", "Return", "n", "i", "n", "o", "space"] {
            t.screen.committed.clear();
            fresh.screen.committed.clear();
            press(&mut t, key)?;
            press(&mut fresh, key)?;
            prop_assert_eq!(visible(&t.screen), visible(&fresh.screen));
        }
    }

    /// 打ち間違いの補正、予測、絵文字、ライブ変換を使っても、表示と確定と学習が食い違わない
    #[test]
    fn random_keys_with_all_features(
        keys in keys_with_emoji(),
        live_conversion: bool,
        use_prediction: bool,
        fullwidth_space: bool,
        private: bool,
    ) {
        let mut t = harness(|config| {
            config.live_conversion = live_conversion;
            config.use_prediction = use_prediction;
            if fullwidth_space {
                config.space_style = SpaceStyle::Fullwidth;
            }
        });
        t.session.set_private(private);
        for key in keys.concat() {
            press(&mut t, key)?;
        }
        if private {
            prop_assert!(t.learned().is_empty());
        }
    }
}
