use std::collections::HashMap;
use std::ops::Range;

use kelp::{ConvOption, hira2kata, z2h};
use log::{error, info};

use libakaza::emoji::{EmojiMatch, EmojiQuery};
use libakaza::engine::base::HenkanEngine;
use libakaza::extend_clause::{extend_left, extend_right};
// 文節伸縮・選択の仕様は docs/clause-extension-behavior.md を参照。
use libakaza::graph::candidate::Candidate;
use libakaza::graph::graph_resolver::KBestPath;
use libakaza::keymap::KeyState;
use libakaza::left_context::LeftContext;
use libakaza::romkan::RomKanConverter;
use libakaza::typo;

use crate::candidate_list::CandidateList;
use crate::frontend::{Frontend, Preedit};
use crate::input_mode::{INPUT_MODE_HALFWIDTH_KATAKANA, INPUT_MODE_KATAKANA, InputMode};

/// サジェストに出す予測の数
const MAX_PREDICTIONS: usize = 3;

/// サジェストに出す絵文字の数
const MAX_EMOJIS: usize = 30;

/// 変換で求める分節パターンの数
const CONVERT_K: usize = 5;

pub struct InputState {
    pub(crate) input_mode: InputMode,
    raw_input: String,
    preedit: String,
    auxiliary_text: String,
    pub(crate) clauses: Vec<Vec<Candidate>>,
    /// 現在選択されている文節
    pub(crate) current_clause: usize,
    // key は、clause 番号。value は、node の index。
    node_selected: HashMap<usize, usize>,
    /// シフト+右 or シフト+左で強制指定された範囲
    pub(crate) force_selected_clause: Vec<Range<usize>>,
    /// ライブコンバージョン
    pub live_conversion: bool,
    /// サジェストによる自動変換中かどうか（Space で明示的に変換した場合は false）
    pub(crate) suggest_active: bool,
    /// サジェスト中に Tab/Up/Down で候補を選択したかどうか
    /// true の場合、preedit に変換結果を表示し、Enter で確定する
    pub(crate) suggest_candidate_selected: bool,
    pub(crate) candidates_visible: bool,
    pub(crate) candidates: CandidateList,
    pub romkan: RomKanConverter,
    pub(crate) engine: Box<dyn HenkanEngine>,
    /// サジェストに、覚えた語句の続きを出すか
    pub(crate) use_prediction: bool,
    /// k-best の分節パターン候補。サジェスト中は、1-best の次に予測を挟む
    segmentation_alternatives: Vec<KBestPath>,
    /// `segmentation_alternatives` に挟んだ予測の数
    prediction_count: usize,
    /// ローマ字の打ち間違いを直した変換結果を、サジェストに出すか
    correct_typos: bool,
    /// 打ち間違いを直したローマ字。あれば、その変換結果が `segmentation_alternatives` の先頭にある
    correction: Option<String>,
    /// 直したローマ字を変換しているときの、直す前の `raw_input`
    typed_input: Option<String>,
    /// 入力の末尾の `:eyes` に当てはまる絵文字。それぞれを最後の文節にした変換結果が
    /// `segmentation_alternatives` にある
    emojis: Vec<EmojiMatch>,
    /// 現在選択中の分節パターン (0 = 1-best)
    current_segmentation: usize,
    /// 直前に確定した単語。次の変換で、文の続きとして候補を選ぶために使う
    pub(crate) left_context: LeftContext,
}

fn next_clause_index(current: usize, len: usize, dir: i32) -> usize {
    if len <= 1 {
        return 0;
    }
    if dir >= 0 {
        if current + 1 >= len { 0 } else { current + 1 }
    } else if current == 0 {
        len - 1
    } else {
        current - 1
    }
}

impl InputState {
    pub fn new(
        input_mode: InputMode,
        live_conversion: bool,
        use_prediction: bool,
        correct_typos: bool,
        romkan: RomKanConverter,
        engine: Box<dyn HenkanEngine>,
    ) -> Self {
        InputState {
            input_mode,
            raw_input: String::new(),
            preedit: String::new(),
            auxiliary_text: String::new(),
            clauses: vec![],
            current_clause: 0,
            node_selected: HashMap::new(),
            force_selected_clause: Vec::new(),
            live_conversion,
            suggest_active: false,
            suggest_candidate_selected: false,
            candidates_visible: false,
            candidates: CandidateList::default(),
            romkan,
            engine,
            use_prediction,
            segmentation_alternatives: Vec::new(),
            prediction_count: 0,
            correct_typos,
            correction: None,
            typed_input: None,
            emojis: Vec::new(),
            current_segmentation: 0,
            left_context: LeftContext::default(),
        }
    }

    /// サジェスト表示すべきかどうかを判定する。
    /// ひらがな2文字以上か、絵文字を探す `:` が入力されている場合に true を返す。
    fn should_suggest(&self) -> bool {
        self.romkan.to_hiragana(&self.raw_input).chars().count() >= 2
            || self.emoji_query().is_some()
    }

    /// 入力の末尾にある、絵文字を探す指示
    fn emoji_query(&self) -> Option<EmojiQuery<'_>> {
        // かな入力や AZIK では、`:` のキーにかなが割り当てられている
        if !matches!(self.romkan.to_hiragana(":").as_str(), ":" | "：") {
            return None;
        }
        EmojiQuery::parse(&self.raw_input)
    }

    /// 絵文字を最後の文節にした変換結果を、`segmentation_alternatives` に加える。
    ///
    /// ショートコードを最後まで入力したときは先頭に、途中のときは、読みの変換結果の 1 つ目の次に置く。
    /// 途中で先頭に置くと、「：」のあとに続けて打った読みを Space で変換できなくなる。
    fn insert_emojis(&mut self) {
        let Some(query) = self.emoji_query() else {
            return;
        };
        let emojis = query.search(MAX_EMOJIS);
        if emojis.is_empty() {
            return;
        }
        let head = if query.head.is_empty() {
            vec![]
        } else {
            match self.convert(query.head) {
                Ok(paths) => paths
                    .into_iter()
                    .next()
                    .map(|it| it.segments)
                    .unwrap_or_default(),
                Err(e) => {
                    error!("insert_emojis: convert failed: {}", e);
                    return;
                }
            }
        };
        let candidates: Vec<_> = emojis
            .iter()
            .map(|it| Candidate::new(query.typed, it.emoji, 0_f32))
            .collect();
        let paths = (0..candidates.len()).map(|i| {
            // Space で変換に移ったあとも、ほかの絵文字を選べるようにする
            let mut clause = candidates.clone();
            clause.rotate_left(i);
            let mut segments = head.clone();
            segments.push(clause);
            KBestPath {
                segments,
                ..Default::default()
            }
        });
        let position = if query.is_exact() {
            0
        } else {
            self.segmentation_alternatives.len().min(1)
        };
        self.segmentation_alternatives
            .splice(position..position, paths);
        self.emojis = emojis;
    }

    /// 変換結果の最後の文節が絵文字なら、一覧に出すショートコードを返す
    fn emoji_shortcode(&self, clauses: &[Vec<Candidate>]) -> Option<&'static str> {
        let surface = &clauses.last()?.first()?.surface;
        let emoji = self.emojis.iter().find(|it| it.emoji == surface)?;
        Some(emoji.shortcode)
    }

    /// 今の変換結果の最後の文節が、絵文字かどうか。その文節の読みは、ひらがなではなく入力した文字
    pub(crate) fn is_emoji_current(&self) -> bool {
        self.emoji_shortcode(&self.clauses).is_some()
    }

    /// サジェストから絵文字を選んでいるかどうか
    pub(crate) fn is_emoji_selected(&self) -> bool {
        self.suggest_active && self.suggest_candidate_selected && self.is_emoji_current()
    }

    /// ライブ変換で、`:` で閉じたショートコードを絵文字にして表示しているかどうか
    pub(crate) fn is_emoji_shown_by_live_conversion(&self) -> bool {
        self.live_conversion && self.is_emoji_closed() && self.is_emoji_current()
    }

    /// `:eyes:` のように、ショートコードを `:` で閉じているかどうか
    pub(crate) fn is_emoji_closed(&self) -> bool {
        self.emoji_query().is_some_and(|it| it.closed)
    }

    pub(crate) fn set_input_mode(&mut self, ui: &mut dyn Frontend, input_mode: &InputMode) {
        self.clear_raw_input(ui);
        self.clear_clauses(ui);
        self.input_mode = *input_mode;
    }

    /// 候補の一覧の `candidate_pos` 番目を選ぶ
    pub fn select_candidate(&mut self, ui: &mut dyn Frontend, candidate_pos: usize) {
        if self.suggest_active {
            // サジェストの一覧に並ぶのは、文節の候補ではなく、入力全体の変換結果
            self.select_suggestion(ui, candidate_pos);
            return;
        }
        self.node_selected
            .insert(self.current_clause, candidate_pos);

        self.on_node_selected_change(ui);
    }

    pub fn clear_raw_input(&mut self, ui: &mut dyn Frontend) {
        self.suggest_active = false;
        self.suggest_candidate_selected = false;
        if !self.raw_input.is_empty() {
            self.raw_input.clear();
            self.on_raw_input_change(ui);
        }
    }

    pub fn get_raw_input(&self) -> &str {
        &self.raw_input
    }

    pub fn clear_force_selected_clause(&mut self, ui: &mut dyn Frontend) {
        if !self.force_selected_clause.is_empty() {
            self.force_selected_clause.clear();
            self.on_force_selected_clause_change(ui);
        }
    }

    pub fn clear_current_clause(&mut self, ui: &mut dyn Frontend) {
        if self.current_clause != 0 {
            self.current_clause = 0;
            self.on_current_clause_change(ui);
        }
    }

    pub(crate) fn append_raw_input(&mut self, ui: &mut dyn Frontend, ch: char) {
        self.raw_input.push(ch);
        self.on_raw_input_change(ui);
    }

    /// バックスペースで一文字削除した場合などに呼ばれる。
    pub(crate) fn set_raw_input(&mut self, ui: &mut dyn Frontend, raw_input: String) {
        if self.raw_input != raw_input {
            info!("set_raw_input: {:?}", raw_input);
            self.raw_input = raw_input;
            self.on_raw_input_change(ui);
        }
    }

    /// サジェストの一覧に、覚えた語句の続きを加える。
    ///
    /// Tab を 1 回押せば選べるように、読み全体の変換結果の 1 つ目のすぐ次に置く。
    fn insert_predictions(&mut self) {
        // 読みが 1 文字も決まっていないうちは、当てはまる語句が多すぎる
        let has_kana = self
            .romkan
            .to_hiragana(&self.raw_input)
            .starts_with(|c: char| !c.is_ascii());
        if !self.use_prediction || !has_kana || self.segmentation_alternatives.is_empty() {
            return;
        }
        let prefixes = self.romkan.possible_prefixes(&self.raw_input);
        let phrases = self.engine.predict(&prefixes, MAX_PREDICTIONS);
        self.prediction_count = phrases.len();
        let paths = phrases.into_iter().map(|words| KBestPath {
            segments: words.into_iter().map(|word| vec![word]).collect(),
            ..Default::default()
        });
        self.segmentation_alternatives.splice(1..1, paths);
    }

    /// 予測を選んでいるかどうか。このとき `clauses` の読みは、入力した読みより長い
    pub(crate) fn is_prediction_selected(&self) -> bool {
        self.suggest_active
            && self.suggest_candidate_selected
            && (1..=self.prediction_count).contains(&self.current_segmentation)
    }

    /// 打ち間違いを直した変換結果を、サジェストの先頭に加える。`cost` は、打ったとおりに変換したときのもの
    fn insert_correction(&mut self, cost: f32) {
        if !self.correct_typos {
            return;
        }
        let engine = self.engine.as_ref();
        let correction = typo::correct_unconverted(
            engine,
            &self.romkan,
            &self.raw_input,
            cost,
            &self.left_context,
        )
        .or_else(|| {
            typo::correct_unnatural(
                engine,
                &self.romkan,
                &self.raw_input,
                cost,
                &self.left_context,
            )
        });
        let Some(correction) = correction else {
            return;
        };

        // Space で変換したときと同じ条件でサジェストを作る。
        match self.convert(&correction) {
            Ok(paths) => {
                if let Some(path) = paths.into_iter().next() {
                    self.correction = Some(correction);
                    self.segmentation_alternatives.insert(0, path);
                }
            }
            Err(e) => error!("insert_correction: convert failed: {}", e),
        }
    }

    /// 打ち間違いを直した変換結果を、サジェストから選んでいるかどうか
    pub(crate) fn is_correction_selected(&self) -> bool {
        self.suggest_candidate_selected && self.is_correction_current()
    }

    /// サジェストのカーソルが、打ち間違いを直した変換結果にあるかどうか。
    /// 選ぶ操作をしていなくても、先頭にあるので `true` になる
    fn is_correction_current(&self) -> bool {
        self.suggest_active && self.correction.is_some() && self.current_segmentation == 0
    }

    /// サジェストのカーソルが打ち間違いを直した変換結果にあれば、直したローマ字を入力したことにする。
    ///
    /// 直したときは `true` を返す。このあと変換し直す必要がある。
    pub(crate) fn accept_correction(&mut self) -> bool {
        if !self.is_correction_current() {
            return false;
        }
        let Some(corrected) = self.correction.take() else {
            return false;
        };
        self.typed_input = Some(std::mem::replace(&mut self.raw_input, corrected));
        self.suggest_active = false;
        self.suggest_candidate_selected = false;
        true
    }

    /// サジェストをやめて、入力した読みの変換に移る。予測と、打ち間違いを直したものは、
    /// 読みが違うので候補から外す
    pub(crate) fn leave_suggest(&mut self) {
        if self.correction.take().is_some() {
            self.segmentation_alternatives.remove(0);
            if self.current_segmentation == 0 {
                self.clauses = self.segmentation_alternatives[0].segments.clone();
                self.node_selected.clear();
                self.current_clause = 0;
            } else {
                self.current_segmentation -= 1;
            }
        }
        if self.is_prediction_selected() {
            self.current_segmentation = 0;
            self.clauses = self.segmentation_alternatives[0].segments.clone();
            self.node_selected.clear();
            self.current_clause = 0;
        } else {
            self.current_segmentation = self
                .current_segmentation
                .saturating_sub(self.prediction_count);
        }
        if self.prediction_count > 0 {
            self.segmentation_alternatives
                .drain(1..=self.prediction_count);
            self.prediction_count = 0;
        }
        self.suggest_candidate_selected = false;
        if std::mem::take(&mut self.suggest_active) {
            // 一覧に並ぶものが、入力全体の変換結果から、文節の候補に変わる
            self.render_candidates_for_conversion();
        }
    }

    /// ローマ字を、今の文節の区切りの指定と文脈で変換する
    fn convert(&self, romaji: &str) -> anyhow::Result<Vec<KBestPath>> {
        self.engine.convert_k_best_with_context(
            &self.romkan.to_hiragana(romaji),
            Some(&self.force_selected_clause),
            CONVERT_K,
            &self.left_context,
        )
    }

    pub(crate) fn henkan(&mut self, ui: &mut dyn Frontend) -> anyhow::Result<()> {
        self.prediction_count = 0;
        self.correction = None;
        self.emojis.clear();
        if self.get_raw_input().is_empty() {
            self.segmentation_alternatives.clear();
            self.current_segmentation = 0;
            self.set_clauses(ui, vec![]);
        } else {
            let yomi = self.get_raw_input().to_string();

            // 先頭が大文字なケースと、URL っぽい文字列のときは変換処理を実施しない。
            if (self.romkan.is_latin_input(&yomi) && self.force_selected_clause.is_empty())
                || yomi.starts_with("https://")
                || yomi.starts_with("http://")
            {
                self.segmentation_alternatives.clear();
                self.current_segmentation = 0;
                let clauses = vec![Vec::from([Candidate::new(
                    yomi.as_str(),
                    yomi.as_str(),
                    0_f32,
                )])];
                self.set_clauses(ui, clauses);
            } else {
                let paths = self.convert(&yomi)?;
                self.segmentation_alternatives = paths;
                self.current_segmentation = 0;
                if self.force_selected_clause.is_empty() {
                    self.insert_emojis();
                }
                // 絵文字を探しているときは、`:` のあとが読みとは限らない
                if self.suggest_active
                    && self.force_selected_clause.is_empty()
                    && self.emojis.is_empty()
                {
                    self.insert_predictions();
                    // 選び直した第 1 候補ではなく、一番安い候補のコストで自然さを比べる
                    let costs = self
                        .segmentation_alternatives
                        .iter()
                        .map(|it| it.rerank_cost);
                    if let Some(cost) = costs.reduce(f32::min)
                        && self.prediction_count == 0
                    {
                        self.insert_correction(cost);
                    }
                }
                let clauses = self
                    .segmentation_alternatives
                    .first()
                    .map(|p| p.segments.clone())
                    .unwrap_or_default();
                self.set_clauses(ui, clauses);
                if self.suggest_active {
                    // `osen` と `osenn` のように、変換結果が同じでも予測は変わることがある
                    self.render_candidates();
                }
            };

            self.adjust_current_clause(ui);
        }
        Ok(())
    }

    pub fn set_auxiliary_text(&mut self, ui: &mut dyn Frontend, auxiliary_text: &str) {
        if self.auxiliary_text != auxiliary_text {
            self.auxiliary_text = auxiliary_text.to_string();
            self.on_auxiliary_text_change(ui);
        }
    }

    pub fn set_clauses(&mut self, ui: &mut dyn Frontend, clause: Vec<Vec<Candidate>>) {
        if self.clauses != clause {
            self.clauses = clause;
            self.clear_node_selected(ui);
            // When force_selected_clause is active (e.g. Shift+→/←),
            // keep the current clause selection to match typical IME behavior.
            if self.force_selected_clause.is_empty() {
                self.clear_current_clause(ui);
            }
            self.on_clauses_change(ui);
        }
    }

    pub fn clear_node_selected(&mut self, ui: &mut dyn Frontend) {
        if !self.node_selected.is_empty() {
            self.node_selected.clear();
            self.on_node_selected_change(ui);
        }
    }

    /// 変換しているときに backspace を入力した場合。
    /// 変換候補をクリアして、Conversion から Composition 状態に戻る。
    /// 打ち間違いを直していたら、打ったとおりの入力に戻す。
    pub fn clear_clauses(&mut self, ui: &mut dyn Frontend) {
        self.leave_suggest();
        if let Some(typed) = self.typed_input.take() {
            self.raw_input = typed;
            // 直した読みの変換結果を、Tab で選べないようにする
            self.segmentation_alternatives.clear();
            self.current_segmentation = 0;
        }
        // 変換をやめるので、区切りの指定を消しても変換し直さない
        self.force_selected_clause.clear();
        if !self.clauses.is_empty() {
            self.clauses.clear();
            self.on_clauses_change(ui);

            // 候補の一覧 を隠す
            self.update_candidates(ui, false);
        }
        self.clear_current_clause(ui);
        self.clear_node_selected(ui);
    }

    /**
     * 現在の候補選択状態から、候補の一覧を構築する。
     */
    fn render_candidates(&mut self) {
        info!("render_candidates");
        if self.suggest_active {
            // サジェスト中は k-best の各分節パターンの変換結果全文を表示する
            let empty = HashMap::new();
            let mut candidates: Vec<_> = self
                .segmentation_alternatives
                .iter()
                .map(|alt| {
                    let text = build_string_from_clauses(&alt.segments, &empty);
                    match self.emoji_shortcode(&alt.segments) {
                        Some(shortcode) => format!("{text} :{shortcode}:"),
                        None => text,
                    }
                })
                .collect();
            if let Some(correction) = &self.correction
                && let Some(candidate) = candidates.first_mut()
            {
                let (fixed, pending) = self.romkan.split_pending_n(&self.raw_input);
                let typed = self.romkan.to_hiragana(fixed) + pending;
                let corrected = self.romkan.to_hiragana(correction);
                candidate.push_str(&format!("（補正: {typed} → {corrected}）"));
            }
            self.candidates.set(candidates);
        } else {
            self.render_candidates_for_conversion();
        }
    }

    /// 選択中の文節の候補で、候補の一覧を構築する
    pub fn render_candidates_for_conversion(&mut self) {
        let candidates = self
            .clauses
            .get(self.current_clause)
            .map(|clause| clause.iter().map(|it| it.surface_with_dynamic()).collect())
            .unwrap_or_default();
        self.candidates.set(candidates);
        // ほかの文節に移って戻ったときも、選んでいた候補から続ける
        let selected = self.node_selected.get(&self.current_clause);
        self.candidates
            .set_cursor_pos(selected.copied().unwrap_or(0));
    }

    pub fn get_first_candidates(&self) -> Vec<Candidate> {
        collect_first_candidates(&self.clauses, &self.node_selected)
    }

    /// 選択中の文節で選んでいる候補
    pub(crate) fn selected_candidate(&self) -> Option<&Candidate> {
        let index = self.node_selected.get(&self.current_clause).unwrap_or(&0);
        self.clauses.get(self.current_clause)?.get(*index)
    }

    /// 学習データが変わったあとに変換し直す。
    ///
    /// 文節の区切りとほかの文節で選んだ候補は、できるだけ残す。選択中の文節は第 1 候補に戻す。
    pub(crate) fn convert_again(&mut self, ui: &mut dyn Frontend) -> anyhow::Result<()> {
        let yomis = |clauses: &[Vec<Candidate>]| -> Vec<String> {
            let yomi = |clause: &Vec<Candidate>| clause.first().map(|it| it.yomi.clone());
            clauses.iter().filter_map(yomi).collect()
        };
        let old_yomis = yomis(&self.clauses);
        let old_selected = self.get_first_candidates();
        let old_clause = self.current_clause;

        self.henkan(ui)?;

        let same = self
            .segmentation_alternatives
            .iter()
            .position(|path| yomis(&path.segments) == old_yomis);
        self.node_selected.clear();
        self.current_clause = 0;
        if let Some(index) = same {
            self.current_segmentation = index;
            self.clauses = self.segmentation_alternatives[index].segments.clone();
            self.current_clause = old_clause;
            for (i, old) in old_selected.iter().enumerate() {
                if i == old_clause {
                    continue;
                }
                let index = self.clauses[i]
                    .iter()
                    .position(|it| it.surface == old.surface);
                self.node_selected.insert(i, index.unwrap_or(0));
            }
        }
        self.on_clauses_change(ui);
        self.update_candidates(ui, !self.candidates.is_empty());
        Ok(())
    }

    fn select_next_clause(&mut self, ui: &mut dyn Frontend, dir: i32) {
        if self.clauses.is_empty() || !self.start_editing_clauses(ui) {
            return;
        }
        let next = next_clause_index(self.current_clause, self.clauses.len(), dir);
        if next != self.current_clause {
            self.current_clause = next;
            self.on_current_clause_change(ui);
        } else {
            self.update_auxiliary_text(ui);
            self.refresh_visible_candidates(ui);
        }
    }

    /// 一個右の文節を選択する
    pub fn select_right_clause(&mut self, ui: &mut dyn Frontend) {
        self.select_next_clause(ui, 1);
    }

    /// 一個左の文節を選択する
    pub fn select_left_clause(&mut self, ui: &mut dyn Frontend) {
        self.select_next_clause(ui, -1);
    }

    pub fn adjust_current_clause(&mut self, ui: &mut dyn Frontend) {
        // [a][bc]
        //    ^^^^
        // 上記の様にフォーカスが当たっている時に extend_clause_left した場合
        // 文節の数がもとより減ることがある。その場合は index error になってしまうので、
        // current_clause を動かす。
        if self.clauses.is_empty() {
            if self.current_clause != 0 {
                self.current_clause = 0;
                self.on_current_clause_change(ui);
            }
        } else if self.current_clause >= self.clauses.len() {
            self.current_clause = self.clauses.len() - 1;
            self.on_current_clause_change(ui);
        }
    }

    pub fn build_string(&self) -> String {
        build_string_from_clauses(&self.clauses, &self.node_selected)
    }

    /// 大文字で始まる入力や URL を、変換せずに入力のまま 1 文節にしているかどうか。
    ///
    /// このとき文節の読みはローマ字なので、変換エンジンに渡すひらがなの読みとは位置が合わない。
    fn is_unconverted_input(&self) -> bool {
        matches!(self.clauses.as_slice(), [clause] if clause.first().is_some_and(|it| {
            it.yomi == self.raw_input && it.yomi != self.romkan.to_hiragana(&self.raw_input)
        }))
    }

    pub fn extend_right(&mut self, ui: &mut dyn Frontend) {
        if self.is_prediction_selected() || self.is_unconverted_input() || self.is_emoji_current() {
            // 予測と絵文字の文節は、入力した読みの範囲と合わない。
            // 変換していない入力は、文節が 1 つだけなので、右には伸ばせない
            return;
        }
        self.start_editing_clauses(ui);
        self.current_segmentation = 0;
        self.force_selected_clause = extend_right(&self.clauses, self.current_clause);
        self.on_force_selected_clause_change(ui);
        self.refresh_visible_candidates(ui);
    }

    pub fn extend_left(&mut self, ui: &mut dyn Frontend) {
        if self.is_prediction_selected() || self.is_emoji_current() {
            return;
        }
        let force_selected_clause = if self.is_unconverted_input() {
            // 縮める操作は、ひらがなとして変換し直す指示とみなす。
            // NHK のようにひらがなにならないものと、1 文字で縮められないものは、そのままにする
            let yomi = self.romkan.to_hiragana(&self.raw_input);
            if yomi.contains(|c: char| c.is_ascii_alphabetic()) || yomi.chars().count() <= 1 {
                return;
            }
            self.start_editing_clauses(ui);
            extend_left(&[vec![Candidate::new(&yomi, &yomi, 0_f32)]], 0)
        } else {
            self.start_editing_clauses(ui);
            extend_left(&self.clauses, self.current_clause)
        };
        self.current_segmentation = 0;
        self.force_selected_clause = force_selected_clause;
        self.on_force_selected_clause_change(ui);
        self.refresh_visible_candidates(ui);
    }

    /// サジェストから選んだ変換結果を、文節ごとに候補を選んだり伸縮したりできるようにする。
    ///
    /// 打ち間違いを直したものは、直したローマ字の変換に移る。予測は、文節が入力した読みの範囲と
    /// 合わないので何もせず、`false` を返す
    fn start_editing_clauses(&mut self, ui: &mut dyn Frontend) -> bool {
        if self.is_prediction_selected() {
            return false;
        }
        if self.accept_correction() {
            if let Err(e) = self.henkan(ui) {
                error!("start_editing_clauses: henkan failed: {}", e);
            }
            self.render_candidates_for_conversion();
        }
        self.leave_suggest();
        true
    }

    /// サジェストの `index` 番目の変換結果を選ぶ
    fn select_suggestion(&mut self, ui: &mut dyn Frontend, index: usize) {
        let Some(path) = self.segmentation_alternatives.get(index) else {
            return;
        };
        self.clauses = path.segments.clone();
        self.current_segmentation = index;
        self.node_selected.clear();
        self.current_clause = 0;
        self.suggest_candidate_selected = true;
        self.candidates.set_cursor_pos(index);
        self.update_candidates(ui, true);
        self.update_preedit(ui);
    }

    /// サジェストの先頭の絵文字をまだ選んでいなければ、それを選んで `true` を返す。
    ///
    /// 先頭は選ばれているように見えるので、次に進む操作では、まず先頭を選ぶ
    fn choose_leading_emoji(&mut self, ui: &mut dyn Frontend) -> bool {
        if !self.suggest_active || self.suggest_candidate_selected || !self.is_emoji_current() {
            return false;
        }
        self.select_suggestion(ui, self.current_segmentation);
        true
    }

    /// サジェスト中に次の k-best パターンを選択する
    pub fn suggest_select_next(&mut self, ui: &mut dyn Frontend) -> bool {
        if self.choose_leading_emoji(ui) {
            return true;
        }
        if self.segmentation_alternatives.len() <= 1 {
            // 選んでいるときは確定していない文字があるので、キーをアプリケーションに渡さない
            return self.suggest_candidate_selected;
        }
        if self.candidates.cursor_down() {
            self.select_suggestion(ui, self.candidates.cursor_pos());
        }
        true
    }

    /// サジェスト中に前の k-best パターンを選択する
    pub fn suggest_select_prev(&mut self, ui: &mut dyn Frontend) -> bool {
        if self.segmentation_alternatives.len() <= 1 {
            // 選んでいるときは確定していない文字があるので、キーをアプリケーションに渡さない
            return self.suggest_candidate_selected;
        }
        if self.candidates.cursor_up() {
            self.select_suggestion(ui, self.candidates.cursor_pos());
        }
        true
    }

    /// Tab キーで分節パターンを切り替える
    /// 切り替え候補がない場合は false を返す
    pub fn cycle_segmentation(&mut self, ui: &mut dyn Frontend) -> bool {
        if self.choose_leading_emoji(ui) {
            return true;
        }
        if self.segmentation_alternatives.len() <= 1 {
            return false;
        }
        self.current_segmentation =
            (self.current_segmentation + 1) % self.segmentation_alternatives.len();
        self.clauses = self.segmentation_alternatives[self.current_segmentation]
            .segments
            .clone();
        self.node_selected.clear();
        self.current_clause = 0;
        self.on_clauses_change(ui);
        // サジェスト中は 候補の一覧 のカーソルを現在の分節パターンに合わせる
        if self.suggest_active {
            self.suggest_candidate_selected = true;
            self.candidates.set_cursor_pos(self.current_segmentation);
            self.update_candidates(ui, true);
            self.update_preedit(ui);
        } else {
            self.refresh_visible_candidates(ui);
        }
        true
    }

    pub fn on_force_selected_clause_change(&mut self, ui: &mut dyn Frontend) {
        if let Err(e) = self.henkan(ui) {
            error!("on_force_selected_clause_change: henkan failed: {}", e);
        }
    }

    pub fn on_clauses_change(&mut self, ui: &mut dyn Frontend) {
        self.update_preedit(ui);
        self.update_auxiliary_text(ui);
        self.render_candidates();
    }

    pub fn on_raw_input_change(&mut self, ui: &mut dyn Frontend) {
        // unicode character の境界じゃないところに force_selected が入った状態で hanken
        // すると落ちる。
        // なので、先にクリアする必要がある。
        self.clear_force_selected_clause(ui);

        // 前の入力の分節パターンを捨てる。残すと、次に変換するまでの間に Tab で選べてしまう。
        self.segmentation_alternatives.clear();
        self.prediction_count = 0;
        self.correction = None;
        self.emojis.clear();
        self.typed_input = None;
        self.current_segmentation = 0;

        if self.live_conversion {
            if let Err(e) = self.henkan(ui) {
                error!("on_raw_input_change: henkan failed: {}", e);
            }
        } else if self.should_suggest() {
            // サジェストモード: ひらがな2文字以上で候補を表示
            // henkan 内で on_clauses_change → render_preedit が呼ばれるため、
            // 先に suggest_active をセットしておく
            self.suggest_active = true;
            self.suggest_candidate_selected = false;
            if let Err(e) = self.henkan(ui) {
                error!("on_raw_input_change: suggest henkan failed: {}", e);
            }
            // `:` で閉じたら、絵文字を選んだものとして扱う
            self.suggest_candidate_selected = self.is_emoji_closed() && self.is_emoji_current();
        } else if !self.clauses.is_empty() {
            // まだ2文字未満: clauses をクリア
            self.suggest_active = false;
            self.suggest_candidate_selected = false;
            self.clauses.clear();
            self.on_clauses_change(ui);
        }

        self.clear_current_clause(ui);
        self.clear_node_selected(ui);

        self.update_preedit(ui);
        // 「にほn」と「にほん」のように、変換結果が同じでも読みの表示は変わることがある
        self.update_auxiliary_text(ui);

        let visible = !self.live_conversion && !self.candidates.is_empty();
        self.update_candidates(ui, visible);
    }

    pub fn on_current_clause_change(&mut self, ui: &mut dyn Frontend) {
        self.update_preedit(ui);
        self.render_candidates();

        self.update_auxiliary_text(ui);

        // 候補があれば、選択肢を表示させる。
        let visible = !self.candidates.is_empty();
        self.update_candidates(ui, visible);
    }

    pub fn update_auxiliary_text(&mut self, ui: &mut dyn Frontend) {
        // -- auxiliary text(ポップアップしてるやつのほう)
        if self.suggest_active {
            // サジェスト中は入力全体のひらがなを表示。末尾の n は preedit と同じ扱いにする
            let (fixed, pending) = self.romkan.split_pending_n(&self.raw_input);
            let yomi = self.romkan.to_hiragana(fixed) + pending;
            self.set_auxiliary_text(ui, &yomi);
        } else if let Some(clause) = self.clauses.get(self.current_clause) {
            if let Some(first) = clause.first() {
                self.set_auxiliary_text(ui, &first.yomi.clone());
            } else {
                self.set_auxiliary_text(ui, "");
            }
        } else {
            self.set_auxiliary_text(ui, "");
        }
    }

    fn on_auxiliary_text_change(&self, ui: &mut dyn Frontend) {
        self.render_auxiliary_text(ui);
    }

    pub fn update_preedit(&mut self, ui: &mut dyn Frontend) {
        if self.live_conversion {
            if self.clauses.is_empty() {
                ui.hide_preedit();
            } else {
                self.preedit = self.build_string();
                self.render_preedit(ui);
            }
        } else if self.suggest_active && self.suggest_candidate_selected {
            // サジェスト中に Tab/Up/Down で候補を選択した → 変換結果を表示
            self.preedit = self.build_string();
            self.render_preedit(ui);
        } else if self.suggest_active {
            // サジェスト中だがまだ候補を選択していない → ひらがな表示のまま
            self.preedit = self.precomposition_preedit();
            self.render_preedit(ui);
        } else if self.clauses.is_empty() {
            // live conversion じゃなくて、変換中じゃないとき。
            self.preedit = self.precomposition_preedit();
            self.render_preedit(ui);
        } else {
            // live conversion じゃなくて、変換中のとき。
            self.preedit = self.build_string();
            self.render_preedit(ui);
        }
    }

    pub fn render_preedit(&self, ui: &mut dyn Frontend) {
        let len = self.preedit.chars().count();
        // サジェスト中（候補未選択時）は preedit がひらがなで clauses が漢字のため、
        // clauses から強調の開始位置を計算するとずれる。
        // この場合は 0 にして通常の Composition と同じスタイルにする。
        let start = if self.suggest_active && !self.suggest_candidate_selected {
            0
        } else {
            self.clauses
                .iter()
                .filter_map(|c| c.first())
                .map(|c| c.surface.chars().count())
                .sum()
        };
        ui.update_preedit(Preedit {
            text: &self.preedit,
            // 選択中の候補が第 1 候補より短いと、start が全体の長さを超える
            highlight: start.min(len)..len,
        });
    }

    pub(crate) fn get_key_state(&self) -> KeyState {
        // キー入力状態を返す。
        if self.raw_input.is_empty() {
            // 未入力状態。
            KeyState::PreComposition
        } else if self.is_emoji_selected()
            && self.is_emoji_closed()
            && self.current_segmentation == 0
        {
            // `:eyes:` と閉じただけで、候補を選ぶ操作はしていない
            // → Space キーで、次の候補に進まずに変換に移る
            KeyState::Composition
        } else if self.suggest_active && self.suggest_candidate_selected {
            // サジェスト中に候補を選択した → Conversion として扱う
            // → Enter で commit_candidate が効く
            KeyState::Conversion
        } else if self.suggest_active {
            // サジェスト中だが候補未選択 → Composition を維持
            // → Space キーで update_candidates が効く
            KeyState::Composition
        } else if !self.clauses.is_empty() {
            // 変換している状態。候補の一覧 が表示されている状態
            KeyState::Conversion
        } else {
            // preedit になにか入っていて、まだ変換を実施していない状態
            KeyState::Composition
        }
    }

    fn render_auxiliary_text(&self, ui: &mut dyn Frontend) {
        let visible = self.candidates_visible
            && !self.auxiliary_text.is_empty()
            && !self.raw_input.is_empty();
        ui.update_auxiliary_text(visible.then_some(self.auxiliary_text.as_str()));
    }

    /// 候補の一覧の表示を更新する
    pub fn update_candidates(&mut self, ui: &mut dyn Frontend, visible: bool) {
        let visibility_changed = self.candidates_visible != visible;
        self.candidates_visible = visible;
        ui.update_candidates(&self.candidates, visible);
        if visibility_changed {
            // 読みは候補の一覧が出ているときだけ表示するので、一緒に出し入れする
            self.render_auxiliary_text(ui);
        }
    }

    /// 候補の一覧が出ていれば、今の内容で表示し直す。出ていなければ、隠したままにする
    fn refresh_visible_candidates(&mut self, ui: &mut dyn Frontend) {
        if self.candidates_visible {
            self.update_candidates(ui, !self.candidates.is_empty());
        }
    }

    fn on_node_selected_change(&mut self, ui: &mut dyn Frontend) {
        self.update_preedit(ui);
        self.update_auxiliary_text(ui);
    }

    /// 変換していない入力を、確定するときの文字列にする
    pub fn precomposition_text(&self) -> String {
        // 先頭文字が大文字な場合は、そのまま返す。
        // "IME" などと入力された場合は、それをそのまま返すようにする。
        if self.romkan.is_latin_input(&self.raw_input) {
            return self.raw_input.clone();
        }
        self.to_kana_in_input_mode(&self.raw_input)
    }

    /// 変換していない入力を、入力中に表示する文字列にする。
    ///
    /// hogen と入力された場合は "ほげn" と表示する。hogena となったら "ほげな"、
    /// hogenn となったら "ほげん" になるので、先に「ん」と表示すると、あとで変わって気持ち悪く感じる。
    fn precomposition_preedit(&self) -> String {
        if self.romkan.is_latin_input(&self.raw_input) {
            return self.raw_input.clone();
        }
        let (fixed, pending) = self.romkan.split_pending_n(&self.raw_input);
        self.to_kana_in_input_mode(fixed) + pending
    }

    /// ローマ字を、入力モードに合わせてひらがなかカタカナにする
    fn to_kana_in_input_mode(&self, romaji: &str) -> String {
        let hiragana = self.romkan.to_hiragana(romaji);
        if self.input_mode == INPUT_MODE_KATAKANA {
            hira2kata(&hiragana, ConvOption::default())
        } else if self.input_mode == INPUT_MODE_HALFWIDTH_KATAKANA {
            z2h(
                &hira2kata(&hiragana, ConvOption::default()),
                ConvOption::default(),
            )
        } else {
            hiragana
        }
    }
}

/// clauses と node_selected から、各文節の選択された候補を集める。
/// InputState に依存しないため、単体テストが可能。
fn collect_first_candidates(
    clauses: &[Vec<Candidate>],
    node_selected: &HashMap<usize, usize>,
) -> Vec<Candidate> {
    let mut targets: Vec<Candidate> = Vec::new();
    for (i, candidates) in clauses.iter().enumerate() {
        if candidates.is_empty() {
            error!(
                "[BUG] get_first_candidates: clause {} has no candidates, skipping.",
                i
            );
            continue;
        }
        let idx = node_selected.get(&i).unwrap_or(&0);
        let safe_idx = if *idx >= candidates.len() {
            error!(
                "[BUG] get_first_candidates: node_selected index out of bounds: clause={}, idx={}, candidates.len()={}. Using index 0 as fallback.",
                i,
                idx,
                candidates.len()
            );
            0
        } else {
            *idx
        };
        targets.push(candidates[safe_idx].clone());
    }
    targets
}

/// clauses と node_selected から、変換結果の文字列を構築する。
/// InputState に依存しないため、単体テストが可能。
fn build_string_from_clauses(
    clauses: &[Vec<Candidate>],
    node_selected: &HashMap<usize, usize>,
) -> String {
    let mut result = String::new();
    for (clauseid, nodes) in clauses.iter().enumerate() {
        let idex = if let Some(i) = node_selected.get(&clauseid) {
            *i
        } else {
            0
        };

        // インデックスが範囲外の場合、安全に0番目の候補にフォールバック
        let safe_idex = if idex >= nodes.len() {
            error!(
                "[BUG] node_selected index out of bounds: clauseid={}, idex={}, nodes.len()={}. Using index 0 as fallback.",
                clauseid,
                idex,
                nodes.len()
            );
            0
        } else {
            idex
        };

        result += &nodes[safe_idex].surface_with_dynamic();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(yomi: &str, surface: &str) -> Candidate {
        Candidate::new(yomi, surface, 0_f32)
    }

    // --- collect_first_candidates tests ---

    #[test]
    fn test_collect_first_candidates_normal() {
        let clauses = vec![
            vec![candidate("きょう", "今日"), candidate("きょう", "京")],
            vec![candidate("は", "は"), candidate("は", "葉")],
        ];
        let node_selected = HashMap::new();
        let result = collect_first_candidates(&clauses, &node_selected);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].surface, "今日");
        assert_eq!(result[1].surface, "は");
    }

    #[test]
    fn test_collect_first_candidates_with_selection() {
        let clauses = vec![
            vec![candidate("きょう", "今日"), candidate("きょう", "京")],
            vec![candidate("は", "は"), candidate("は", "葉")],
        ];
        let mut node_selected = HashMap::new();
        node_selected.insert(0, 1); // 2番目の候補を選択
        let result = collect_first_candidates(&clauses, &node_selected);
        assert_eq!(result[0].surface, "京");
        assert_eq!(result[1].surface, "は");
    }

    #[test]
    fn test_collect_first_candidates_index_out_of_bounds() {
        let clauses = vec![vec![candidate("きょう", "今日")]];
        let mut node_selected = HashMap::new();
        node_selected.insert(0, 99); // 範囲外
        let result = collect_first_candidates(&clauses, &node_selected);
        // panic せず、0番目にフォールバック
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].surface, "今日");
    }

    #[test]
    fn test_collect_first_candidates_empty_clause() {
        let clauses: Vec<Vec<Candidate>> = vec![
            vec![candidate("きょう", "今日")],
            vec![], // 空の文節
            vec![candidate("です", "です")],
        ];
        let node_selected = HashMap::new();
        let result = collect_first_candidates(&clauses, &node_selected);
        // 空の文節はスキップされる
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].surface, "今日");
        assert_eq!(result[1].surface, "です");
    }

    #[test]
    fn test_collect_first_candidates_empty_clauses() {
        let clauses: Vec<Vec<Candidate>> = vec![];
        let node_selected = HashMap::new();
        let result = collect_first_candidates(&clauses, &node_selected);
        assert!(result.is_empty());
    }

    // --- build_string_from_clauses tests ---

    #[test]
    fn test_build_string_normal() {
        let clauses = vec![
            vec![candidate("きょう", "今日"), candidate("きょう", "京")],
            vec![candidate("は", "は")],
        ];
        let node_selected = HashMap::new();
        let result = build_string_from_clauses(&clauses, &node_selected);
        assert_eq!(result, "今日は");
    }

    #[test]
    fn test_build_string_with_selection() {
        let clauses = vec![
            vec![candidate("きょう", "今日"), candidate("きょう", "京")],
            vec![candidate("は", "は"), candidate("は", "葉")],
        ];
        let mut node_selected = HashMap::new();
        node_selected.insert(0, 1);
        node_selected.insert(1, 1);
        let result = build_string_from_clauses(&clauses, &node_selected);
        assert_eq!(result, "京葉");
    }

    #[test]
    fn test_build_string_index_out_of_bounds() {
        let clauses = vec![
            vec![candidate("きょう", "今日")],
            vec![candidate("は", "は")],
        ];
        let mut node_selected = HashMap::new();
        node_selected.insert(0, 50); // 範囲外
        let result = build_string_from_clauses(&clauses, &node_selected);
        // panic せず、0番目にフォールバック
        assert_eq!(result, "今日は");
    }

    #[test]
    fn test_build_string_empty_clauses() {
        let clauses: Vec<Vec<Candidate>> = vec![];
        let node_selected = HashMap::new();
        let result = build_string_from_clauses(&clauses, &node_selected);
        assert_eq!(result, "");
    }

    #[test]
    fn test_next_clause_index_right_wraps() {
        assert_eq!(next_clause_index(0, 2, 1), 1);
        assert_eq!(next_clause_index(1, 2, 1), 0);
    }

    #[test]
    fn test_next_clause_index_left_wraps() {
        assert_eq!(next_clause_index(0, 2, -1), 1);
        assert_eq!(next_clause_index(1, 2, -1), 0);
    }

    #[test]
    fn test_next_clause_index_single() {
        assert_eq!(next_clause_index(0, 1, 1), 0);
        assert_eq!(next_clause_index(0, 1, -1), 0);
    }
}
