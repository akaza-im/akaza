use std::collections::HashMap;

use anyhow::Result;
use kelp::{ConvOption, h2z, hira2kata, z2h};
use log::{error, info, trace, warn};

use libakaza::config::{Config, SpaceStyle};
use libakaza::engine::base::HenkanEngine;
use libakaza::graph::candidate::Candidate;
use libakaza::keymap::{KeyState, Keymap};
use libakaza::romkan::RomKanConverter;

use crate::commands::{Command, commands_map};
use crate::frontend::Frontend;
use crate::input_mode::INPUT_MODE_HIRAGANA;
use crate::input_mode::InputMode;
use crate::key;
use crate::keymap::KeyvalMap;
use crate::state::InputState;

/// 入力中の 1 つの状態と、それに対する操作。
///
/// キー入力やクリックを受け取り、結果を [`Frontend`] に伝える。
pub struct Session {
    // ==== 設定 ====
    keymap: KeyvalMap,
    command_map: HashMap<&'static str, Command>,
    space_style: SpaceStyle,
    /// 直前に確定した語を次の変換に使うか。使わないときは `left_context` を常に空にしておく
    use_left_context: bool,
    /// 確定した語句を覚えて、続きを予測するか
    use_prediction: bool,

    // ==== 現在の入力状態を保持 ====
    state: InputState,
    /// 学習してほしくない入力欄にいるか
    private: bool,
    /// 変換した直後で、まだ候補を選ぶ操作をしていないか
    just_converted: bool,
}

impl Session {
    /// `keyval_from_name` は、キーマップに書かれた `Return` のような X11 のキー名を keyval に変換する。
    /// 知らない名前には `None` を返す。
    pub fn new(
        engine: Box<dyn HenkanEngine>,
        config: &Config,
        keyval_from_name: impl Fn(&str) -> Option<u32>,
    ) -> Result<Self> {
        let romkan = RomKanConverter::new_with_styles(
            config.romkan.as_str(),
            config.punctuation_style,
            config.symbol_style,
        )?;
        let keymap = Keymap::load(config.keymap.as_str())?;

        Ok(Session {
            state: InputState::new(
                INPUT_MODE_HIRAGANA,
                config.live_conversion,
                config.use_prediction,
                config.correct_typos,
                romkan,
                engine,
            ),
            command_map: commands_map(),
            space_style: config.space_style,
            use_left_context: config.use_left_context,
            // ライブ変換ではサジェストを出さないので、使わない語句を残さない
            use_prediction: config.use_prediction && !config.live_conversion,
            keymap: KeyvalMap::new(keymap, keyval_from_name),
            private: false,
            just_converted: false,
        })
    }

    pub fn input_mode(&self) -> InputMode {
        self.state.input_mode
    }
}

impl Session {
    pub(crate) fn process_num_key(&mut self, nn: usize, ui: &mut dyn Frontend) -> bool {
        let idx = if nn == 0 { 9 } else { nn - 1 };

        if self.just_converted {
            // 「会議は」を変換して「3時」と続けて打てるように、確定してから数字を入力する。
            // テンキーの数字は、未入力のときと同じくアプリケーションが入力する
            self.commit_candidate(ui);
            false
        } else if self.state.candidates_visible {
            self.select_candidate_in_current_page(ui, idx)
        } else {
            info!("ignore process_num_key. candidates are not visible.");
            false
        }
    }

    /// 今のページの `index` 番目の候補を選ぶ。候補がなければ `false` を返す。
    fn select_candidate_in_current_page(&mut self, ui: &mut dyn Frontend, index: usize) -> bool {
        trace!("select_candidate_in_current_page: {}", index);

        if !self.state.candidates.set_cursor_pos_in_current_page(index) {
            info!("No candidate at {} in the current page", index);
            return false;
        }
        self.state
            .select_candidate(ui, self.state.candidates.cursor_pos());
        // 候補の一覧 の表示を更新する
        self.state.update_candidates(ui, true);

        true
    }
}

impl Session {
    pub fn process_key_event(
        &mut self,
        ui: &mut dyn Frontend,
        keyval: u32,
        keycode: u32,
        modifiers: u32,
    ) -> bool {
        let just_converted = self.just_converted;
        let handled = self.handle_key_event(ui, keyval, keycode, modifiers);
        let is_release = modifiers & key::RELEASE_MASK != 0;
        if just_converted && !is_release && !is_modifier_key(keyval) {
            self.just_converted = false;
        }
        if !handled
            && !is_release
            && is_editing_key(keyval)
            && modifiers & (key::CONTROL_MASK | key::MOD1_MASK | key::MOD4_MASK | key::SUPER_MASK)
                == 0
            && !self.state.get_raw_input().is_empty()
        {
            // 割り当てた操作がなくても、確定していない文字があるうちは、カーソルや入力欄を動かさない
            return true;
        }
        if !handled && !is_release && !is_modifier_key(keyval) {
            // 改行やカーソル移動、文字の削除など、アプリケーションが処理するキーのあとは、
            // 直前に確定した語の続きとは限らない
            self.clear_left_context();
        }
        handled
    }

    /// 直前に確定した語を忘れ、次の変換を文頭から始まるものとして扱う。
    pub fn clear_left_context(&mut self) {
        self.state.left_context.clear();
    }

    /// 学習してほしくない入力欄かどうかを伝える。`true` の間は、確定した内容を学習せず、
    /// 覚えた語句の予測も出さない。
    ///
    /// ほかの操作の前に、毎回呼んでよい。
    pub fn set_private(&mut self, private: bool) {
        if private == self.private {
            return;
        }
        if !private && !self.state.get_raw_input().is_empty() {
            // 学習してほしくない欄で打った内容が残っている間は、欄が変わっても学習しない
            return;
        }
        self.private = private;
        // 前に確定した文が、画面を見ているほかの人に見えないようにする
        self.state.use_prediction = self.use_prediction && !private;
        // 前の欄で確定した語とのつながりを、次の欄で学習しない
        self.clear_left_context();
    }

    fn handle_key_event(
        &mut self,
        ui: &mut dyn Frontend,
        keyval: u32,
        keycode: u32,
        modifiers: u32,
    ) -> bool {
        trace!(
            "process_key_event: keyval={}, keycode={}, modifiers={}",
            keyval, keycode, modifiers
        );

        // ignore key release event
        if modifiers & key::RELEASE_MASK != 0 {
            return false;
        }
        let key_state = self.state.get_key_state();

        trace!("KeyState={:?}", key_state);
        if let Some(callback) = self
            .keymap
            .get(
                &key_state,
                keyval,
                modifiers
                    & (key::CONTROL_MASK
                        | key::SHIFT_MASK
                        | key::META_MASK
                        | key::HYPER_MASK
                        | key::MOD1_MASK
                        | key::MOD2_MASK
                        | key::MOD3_MASK
                        | key::MOD4_MASK
                        | key::MOD5_MASK),
            )
            .cloned()
            && self.run_callback_by_name(ui, callback.as_str())
        {
            return true;
        }

        // 空白スタイルが全角で、変換対象が無いときは全角空白を確定する。
        // （変換対象があるときの Space はキーマップの変換操作が優先される）
        if should_commit_fullwidth_space(
            self.space_style,
            keyval,
            modifiers,
            !self.state.get_raw_input().is_empty(),
            self.state.input_mode.prop_name,
        ) {
            self.commit_string(ui, "\u{3000}");
            return true;
        }

        match self.state.input_mode.prop_name {
            "InputMode.Hiragana" | "InputMode.Katakana" | "InputMode.HalfWidthKatakana" => {
                if modifiers & (key::CONTROL_MASK | key::MOD1_MASK) != 0 {
                    return false;
                }

                // 入力の途中では、テンキーの数字と記号も読みに入れる。アプリケーションに渡すと、
                // 確定していない文字より前に入ってしまう
                let keyval = match keypad_char(keyval) {
                    Some(ch)
                        if !self.state.get_raw_input().is_empty()
                            && self.state.romkan.to_hiragana("3") == "3" =>
                    {
                        ch as u32
                    }
                    _ => keyval,
                };
                if ('!' as u32) <= keyval && keyval <= ('~' as u32) {
                    trace!(
                        "Insert new character to preedit: '{}'",
                        self.state.get_raw_input()
                    );

                    if self.state.candidates_visible
                        && !self.state.suggest_active
                        && !self.state.suggest_candidate_selected
                    {
                        // 変換の途中に別の文字が入力された。
                        // よって、現在の preedit 文字列は確定させる。
                        // （サジェスト中はまだ Composition なので確定しない）
                        self.commit_candidate(ui);
                    } else if self.state.is_prediction_selected()
                        || self.state.is_emoji_selected()
                        || self.state.is_emoji_shown_by_live_conversion()
                    {
                        // 打っていない部分まで選んでいるので、続きの文字は予測や絵文字のあとに入力する
                        self.commit_candidate(ui);
                    }

                    if self.state.is_correction_selected() {
                        // 打ち間違いを直した変換結果を選んだので、直したローマ字に続ける
                        self.state.accept_correction();
                    }

                    // 文字列を追加する。
                    let Some(ch) = keyval_to_char(keyval) else {
                        warn!("Invalid keyval: 0x{:X}", keyval);
                        return false;
                    };
                    self.state.append_raw_input(ui, ch);

                    return true;
                }
            }
            "InputMode.Alphanumeric" => return false,
            "InputMode.FullWidthAlnum" => {
                if ('!' as u32) <= keyval
                    && keyval <= ('~' as u32)
                    && (modifiers & (key::CONTROL_MASK | key::MOD1_MASK)) == 0
                {
                    let option = ConvOption {
                        ascii: true,
                        digit: true,
                        ..Default::default()
                    };
                    let Some(ch) = keyval_to_char(keyval) else {
                        warn!("Invalid keyval: 0x{:X}", keyval);
                        return false;
                    };
                    let text = h2z(ch.to_string().as_str(), option);
                    ui.commit_text(&text);
                    self.clear_left_context();
                    return true;
                }
            }
            _ => {
                warn!("Unknown prop: {}", self.state.input_mode.prop_name);
                return false;
            }
        }

        false // not proceeded
    }

    pub(crate) fn erase_character_before_cursor(&mut self, ui: &mut dyn Frontend) {
        if self.state.is_prediction_selected()
            || self.state.is_correction_selected()
            || (self.state.is_emoji_selected() && !self.state.is_emoji_closed())
        {
            // 予測や絵文字、打ち間違いを直したものを選ぶのをやめて、入力した読みに戻す。読みは消さない
            self.state.on_raw_input_change(ui);
            return;
        }

        if !self.state.live_conversion
            && !self.state.suggest_active
            && !self.state.clauses.is_empty()
        {
            // ライブ変換でもサジェスト中でもない時で変換フェーズな時に一文字消した場合は、変換状態から変換前の状態に戻す。

            // 変換候補をクリアする
            self.state.clear_clauses(ui);
            return;
        }

        // サイゴの一文字をけずるが、子音が先行しているばあいは、子音もついでにとる。
        self.state.set_raw_input(
            ui,
            self.state
                .romkan
                .remove_last_char(self.state.get_raw_input()),
        )
    }
}

impl Session {
    /**
     * 入力モードの変更
     */
    pub fn set_input_mode(&mut self, ui: &mut dyn Frontend, input_mode: &InputMode) {
        info!("Changing input mode to : {:?}", input_mode);

        // 入力中の内容を、表示しているとおりに確定する。
        // サジェストの表示中は、選んでいない候補が `clauses` に入っている
        self.commit(ui);

        ui.update_input_mode(input_mode);

        // 実際に input_mode を設定する
        self.state.set_input_mode(ui, input_mode);
    }

    pub(crate) fn run_callback_by_name(
        &mut self,
        ui: &mut dyn Frontend,
        function_name: &str,
    ) -> bool {
        if let Some(function) = self.command_map.get(function_name) {
            info!("Calling function '{}'", function_name);
            function(self, ui)
        } else {
            error!("Unknown function '{}'", function_name);
            false
        }
    }

    pub fn commit_string(&mut self, ui: &mut dyn Frontend, text: &str) {
        if self.use_left_context && !text.is_empty() {
            let yomi = self.state.romkan.to_hiragana(self.state.get_raw_input());
            let candidates = self.state.get_first_candidates();
            match committed_words(text, &yomi, candidates) {
                Some(words) => self.state.left_context.push(&words),
                None => self.clear_left_context(),
            }
        }

        ui.commit_text(text);
        self.clear_input(ui);
    }

    fn clear_input(&mut self, ui: &mut dyn Frontend) {
        self.state.clear_raw_input(ui);
        self.state.update_candidates(ui, false);
        self.state.set_auxiliary_text(ui, "");
    }

    /// 入力中の内容を、表示しているとおりに確定する
    pub fn commit(&mut self, ui: &mut dyn Frontend) {
        match self.state.get_key_state() {
            KeyState::PreComposition => {}
            KeyState::Composition => self.commit_preedit(ui),
            KeyState::Conversion => self.commit_candidate(ui),
        }
    }

    /// 入力中の内容を、確定せずに捨てる。直前に確定した語も忘れる
    pub fn reset(&mut self, ui: &mut dyn Frontend) {
        self.clear_input(ui);
        self.clear_left_context();
    }

    /// 変換結果を確定し、学習する。学習してほしくない入力欄では、確定だけをする。
    ///
    /// ひらがなのまま確定する [`Self::commit_preedit`] では学習しない。サジェストの表示中は、
    /// 選んでいない候補が `clauses` に入っているため。
    pub fn commit_candidate(&mut self, ui: &mut dyn Frontend) {
        let mut words = self.state.get_first_candidates();
        let has_emoji = self.state.is_emoji_current();
        if has_emoji {
            // 絵文字の読みはひらがなではないので、学習しても変換に使えない
            words.pop();
        }
        if !self.private && !words.is_empty() {
            self.state
                .engine
                .learn_with_context(&words, &self.state.left_context);
            if self.use_prediction {
                self.state.engine.learn_phrase(&words);
            }
        }
        self.commit_string(ui, self.state.build_string().as_str());
        if has_emoji {
            self.clear_left_context();
        }
    }

    /// 選んでいる候補について学習した内容を忘れ、変換し直す。
    ///
    /// 1 語を選べるのは候補の一覧で文節の候補を選んでいるときだけなので、ほかのときは何もしない。
    /// サジェストの候補は入力全体の変換結果で、どの語を忘れるのか決められない。
    /// ただし予測を選んでいるときは、その語句を予測に出さないようにする。
    pub(crate) fn forget_candidate(&mut self, ui: &mut dyn Frontend) {
        if self.state.is_prediction_selected() {
            let words = self.state.get_first_candidates();
            self.state.engine.forget_phrase(&words);
            self.state.on_raw_input_change(ui);
            return;
        }
        if self.state.suggest_active || !self.state.candidates_visible {
            return;
        }
        let Some(word) = self.state.selected_candidate().cloned() else {
            return;
        };
        if !self.state.engine.forget(&word) {
            self.state.set_auxiliary_text(
                ui,
                &format!("「{}」は学習していません", word.surface_with_dynamic()),
            );
            return;
        }
        self.state.left_context.forget(&word);
        if let Err(e) = self.state.convert_again(ui) {
            error!("forget_candidate: {}", e);
        }
    }

    // space key を押して、最初に変換に入る時の処理。
    pub(crate) fn update_candidates(&mut self, ui: &mut dyn Frontend) -> bool {
        if self.state.get_raw_input().is_empty() {
            return false;
        }

        if self.state.suggest_active && !self.state.accept_correction() {
            // サジェスト中は既に clauses があるので、そのまま Conversion に遷移
            self.state.leave_suggest();
        } else {
            if let Err(e) = self.state.henkan(ui) {
                error!("update_candidates: henkan failed: {}", e);
                return false;
            }
        }
        if self.state.clauses.is_empty() {
            // たぶん到達しないはず
            return true;
        }

        // Conversion 用の 候補の一覧 を再構築（文節内の候補一覧）
        self.state.render_candidates_for_conversion();

        // -- auxiliary text(ポップアップしてるやつのほう)
        if let Some(clause) = self.state.clauses.get(self.state.current_clause)
            && let Some(first) = clause.first()
        {
            let current_yomi = first.yomi.clone();
            self.state.set_auxiliary_text(ui, &current_yomi);
        }

        // preedit を変換結果表示に更新
        self.state.update_preedit(ui);

        // 明示的に変換しているので、候補の一覧 を表示する。
        self.state.update_candidates(ui, true);
        self.just_converted = true;

        true
    }

    /// 前の変換候補を選択する。
    pub(crate) fn cursor_up(&mut self, ui: &mut dyn Frontend) -> bool {
        if self.state.suggest_active {
            return self.suggest_select_prev(ui);
        }
        if self.state.candidates.cursor_up() {
            self.state
                .select_candidate(ui, self.state.candidates.cursor_pos());

            // 候補の一覧 の表示を更新する
            self.state.update_candidates(ui, true);
        }
        true
    }

    /// 次の変換候補を選択する。
    pub fn cursor_down(&mut self, ui: &mut dyn Frontend) -> bool {
        if self.state.suggest_active {
            return self.suggest_select_next(ui);
        }
        if self.state.candidates.cursor_down() {
            self.state
                .select_candidate(ui, self.state.candidates.cursor_pos());
            // 候補の一覧 の表示を更新する
            self.state.update_candidates(ui, true);
        }
        true
    }

    /// サジェスト中に次の k-best パターンを選択する
    fn suggest_select_next(&mut self, ui: &mut dyn Frontend) -> bool {
        self.state.suggest_select_next(ui)
    }

    /// サジェスト中に前の k-best パターンを選択する
    fn suggest_select_prev(&mut self, ui: &mut dyn Frontend) -> bool {
        self.state.suggest_select_prev(ui)
    }

    pub fn page_up(&mut self, ui: &mut dyn Frontend) -> bool {
        // 画面のボタンから呼ばれたときも、候補を選ぶ操作をしたことにする
        self.just_converted = false;
        if self.state.candidates.page_up() {
            self.state
                .select_candidate(ui, self.state.candidates.cursor_pos());
            // 候補の一覧 の表示を更新する
            self.state.update_candidates(ui, true);
            true
        } else {
            false
        }
    }

    pub fn page_down(&mut self, ui: &mut dyn Frontend) -> bool {
        self.just_converted = false;
        if self.state.candidates.page_down() {
            self.state
                .select_candidate(ui, self.state.candidates.cursor_pos());
            // 候補の一覧 の表示を更新する
            self.state.update_candidates(ui, true);
            true
        } else {
            false
        }
    }

    /// 選択する分節を右にずらす。
    pub(crate) fn cursor_right(&mut self, ui: &mut dyn Frontend) {
        // 分節がない場合は、何もしない。
        if self.state.clauses.is_empty() {
            return;
        }

        self.state.select_right_clause(ui);
    }

    /// 選択する分節を左にずらす。
    pub(crate) fn cursor_left(&mut self, ui: &mut dyn Frontend) {
        // 分節がなければ何もしない
        if self.state.clauses.is_empty() {
            return;
        }

        self.state.select_left_clause(ui);
    }

    /// 文節の選択範囲を右方向に広げる
    pub fn extend_clause_right(&mut self, ui: &mut dyn Frontend) -> Result<()> {
        self.state.extend_right(ui);

        // -- auxiliary text(ポップアップしてるやつのほう)
        if let Some(clause) = self.state.clauses.get(self.state.current_clause)
            && let Some(first) = clause.first()
        {
            let current_yomi = first.yomi.clone();
            self.state.set_auxiliary_text(ui, &current_yomi);
        }

        Ok(())
    }

    /// 分節パターンを切り替える
    /// 切り替え候補がない場合は false を返す（キーをアプリに渡す）
    pub fn cycle_segmentation(&mut self, ui: &mut dyn Frontend) -> bool {
        self.state.cycle_segmentation(ui)
    }

    /// 文節の選択範囲を左方向に広げる
    pub fn extend_clause_left(&mut self, ui: &mut dyn Frontend) -> Result<()> {
        self.state.extend_left(ui);

        // -- auxiliary text(ポップアップしてるやつのほう)
        if let Some(clause) = self.state.clauses.get(self.state.current_clause)
            && let Some(first) = clause.first()
        {
            let current_yomi = first.yomi.clone();
            self.state.set_auxiliary_text(ui, &current_yomi);
        }

        Ok(())
    }

    /// 今のページの `index` 番目の候補がクリックされた
    pub fn click_candidate(&mut self, ui: &mut dyn Frontend, index: usize) {
        info!("click_candidate: {}", index);
        if self.select_candidate_in_current_page(ui, index) {
            self.commit_candidate(ui)
        }
    }

    /// 一覧全体の `index` 番目の候補を選んで確定する。候補がなければ何もしない
    pub fn commit_candidate_at(&mut self, ui: &mut dyn Frontend, index: usize) {
        if self.state.candidates.set_cursor_pos(index) {
            self.state.select_candidate(ui, index);
            self.commit_candidate(ui);
        }
    }

    /// convert selected word/characters to full-width hiragana (standard hiragana): ホワイト → ほわいと
    pub fn convert_to_full_hiragana(&mut self, ui: &mut dyn Frontend) -> Result<()> {
        info!("Convert to full hiragana");
        let hira = self.state.romkan.to_hiragana(self.state.get_raw_input());
        self.convert_to_single(ui, hira.as_str(), hira.as_str())
    }

    /// convert to full-width katakana (standard katakana): ほわいと → ホワイト
    pub fn convert_to_full_katakana(&mut self, ui: &mut dyn Frontend) -> Result<()> {
        let hira = self.state.romkan.to_hiragana(self.state.get_raw_input());
        let kata = hira2kata(hira.as_str(), ConvOption::default());
        self.convert_to_single(ui, hira.as_str(), kata.as_str())
    }

    /// convert to half-width katakana (standard katakana): ほわいと → ﾎﾜｲﾄ
    pub fn convert_to_half_katakana(&mut self, ui: &mut dyn Frontend) -> Result<()> {
        let hira = self.state.romkan.to_hiragana(self.state.get_raw_input());
        let kata = z2h(
            hira2kata(hira.as_str(), ConvOption::default()).as_str(),
            ConvOption::default(),
        );
        self.convert_to_single(ui, hira.as_str(), kata.as_str())
    }

    /// convert to full-width romaji, all-capitals, proper noun capitalization (latin script inside
    /// Japanese text): ホワイト → ｈｏｗａｉｔｏ → ＨＯＷＡＩＴＯ → Ｈｏｗａｉｔｏ
    pub fn convert_to_full_romaji(&mut self, ui: &mut dyn Frontend) -> Result<()> {
        let hira = self.state.romkan.to_hiragana(self.state.get_raw_input());
        let romaji = h2z(
            self.state.get_raw_input(),
            ConvOption {
                kana: true,
                digit: true,
                ascii: true,
                ..Default::default()
            },
        );
        self.convert_to_single(ui, hira.as_str(), romaji.as_str())
    }

    /// convert to half-width romaji, all-capitals, proper noun capitalization (latin script like
    /// standard English): ホワイト → howaito → HOWAITO → Howaito
    pub fn convert_to_half_romaji(&mut self, ui: &mut dyn Frontend) -> Result<()> {
        let hira = self.state.romkan.to_hiragana(self.state.get_raw_input());
        let romaji = z2h(
            self.state.get_raw_input(),
            ConvOption {
                kana: true,
                digit: true,
                ascii: true,
                ..Default::default()
            },
        );
        self.convert_to_single(ui, hira.as_str(), romaji.as_str())
    }

    /// 特定の1文節の文章を候補として表示する。
    /// F6 などを押した時用。
    fn convert_to_single(
        &mut self,
        ui: &mut dyn Frontend,
        yomi: &str,
        surface: &str,
    ) -> Result<()> {
        // サジェスト中でも、ここからは変換中として扱う
        self.state.leave_suggest();

        // 候補を設定
        let candidate = Candidate::new(yomi, surface, 0_f32);
        self.state.clear_force_selected_clause(ui);
        self.state
            .set_clauses(ui, vec![Vec::from([candidate.clone()])]);
        // 変換結果が変わらなくても、カタカナなどで表示していた読みを変換結果にする
        self.state.update_preedit(ui);

        // 補助テキストに読みを設定
        self.state.set_auxiliary_text(ui, &candidate.yomi);

        // 候補の一覧 を表示させる
        self.state.update_candidates(ui, true);

        Ok(())
    }

    pub(crate) fn commit_preedit(&mut self, ui: &mut dyn Frontend) {
        if self.state.is_emoji_selected() {
            // `:eyes:` と閉じたときは、絵文字を表示している
            self.commit_candidate(ui);
            return;
        }
        self.commit_string(ui, &self.state.precomposition_text());
    }

    pub fn escape(&mut self, ui: &mut dyn Frontend) {
        trace!("escape");

        if self.state.live_conversion {
            self.state.clear_raw_input(ui);
        } else if self.state.suggest_active {
            // サジェスト中は clauses をクリアして suggest_active をリセット
            self.state.clear_clauses(ui);
        } else {
            // 変換候補の分節をクリアする。
            self.state.clear_clauses(ui);
        }
    }
}

/// 全角空白を確定すべきキーイベントかどうか。
///
/// 空白スタイルが全角で、変換対象（未確定入力）が無く、かな入力モードで
/// 修飾キーの付いていない通常の Space が押されたときだけ true になる。
/// Super+Space などのショートカットや、変換中の Space（変換操作）は
/// 消費しない。CapsLock（LOCK）と NumLock（MOD2）のロック状態だけは
/// 修飾キーとして扱わない。
fn should_commit_fullwidth_space(
    space_style: SpaceStyle,
    keyval: u32,
    modifiers: u32,
    has_composition: bool,
    input_mode_prop_name: &str,
) -> bool {
    space_style == SpaceStyle::Fullwidth
        && keyval == (' ' as u32)
        && modifiers
            & (key::SHIFT_MASK
                | key::CONTROL_MASK
                | key::MOD1_MASK
                | key::MOD3_MASK
                | key::MOD4_MASK
                | key::MOD5_MASK
                | key::SUPER_MASK
                | key::HYPER_MASK
                | key::META_MASK)
            == 0
        && !has_composition
        && matches!(
            input_mode_prop_name,
            "InputMode.Hiragana" | "InputMode.Katakana" | "InputMode.HalfWidthKatakana"
        )
}

/// 確定した文字列を、次の変換の文脈にする単語の並びにする。
///
/// 変換せずに確定したときは `candidates` が確定した文字列と一致しないので、全体を 1 語とみなす。
/// 読みがない（全角空白など、変換と関係のない）文字列では `None` を返す。
fn committed_words(text: &str, yomi: &str, candidates: Vec<Candidate>) -> Option<Vec<Candidate>> {
    let surface: String = candidates
        .iter()
        .map(|it| it.surface_with_dynamic())
        .collect();
    if surface == text {
        Some(candidates)
    } else if yomi.is_empty() {
        None
    } else {
        Some(vec![Candidate::new(yomi, text, 0_f32)])
    }
}

/// Shift や Ctrl のように、単独では何も入力しないキーかどうか。
fn is_modifier_key(keyval: u32) -> bool {
    matches!(
        keyval,
        // Shift_L から Hyper_R まで
        0xffe1..=0xffee
        // ISO_Level3_Shift など
        | 0xfe01..=0xfe13
        // Mode_switch と Num_Lock
        | 0xff7e | 0xff7f
    )
}

/// カーソルや入力欄を移動したり、カーソルの後ろの文字を消したりするキーかどうか
fn is_editing_key(keyval: u32) -> bool {
    matches!(
        keyval,
        // Tab と Shift+Tab
        0xff09 | 0xff89 | 0xfe20
        // Home から End までと、テンキーの同じキー
        | 0xff50..=0xff57 | 0xff95..=0xff9c
        // Delete
        | 0xff9f | 0xffff
    )
}

/// テンキーの数字と記号 (KP_Multiply から KP_9 までと KP_Equal)
fn keypad_char(keyval: u32) -> Option<char> {
    match keyval {
        0xffaa..=0xffb9 | 0xffbd => char::from_u32(keyval - 0xff80),
        _ => None,
    }
}

/// keyval を char に安全に変換する
///
/// 無効な Unicode コードポイントの場合は None を返す
fn keyval_to_char(keyval: u32) -> Option<char> {
    char::from_u32(keyval)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_committed_words() {
        let candidates = vec![
            Candidate::new("わたし", "私", 1.0),
            Candidate::new("の", "の", 1.0),
        ];
        // 変換結果を確定したときは、文節ごとの単語になる
        assert_eq!(
            committed_words("私の", "わたしの", candidates.clone()),
            Some(candidates.clone())
        );
        // サジェストの候補が出ていても、ひらがなで確定したら候補は使わない
        assert_eq!(
            committed_words("わたしの", "わたしの", candidates),
            Some(vec![Candidate::new("わたしの", "わたしの", 0.0)])
        );
        // 全角空白など
        assert_eq!(committed_words("\u{3000}", "", vec![]), None);
    }

    #[test]
    fn test_is_modifier_key() {
        // Shift_L, Control_R, Num_Lock, ISO_Level3_Shift
        for keyval in [0xffe1, 0xffe4, 0xff7f, 0xfe03] {
            assert!(is_modifier_key(keyval), "{keyval:#x}");
        }
        // a, BackSpace, Return, Left, Delete
        for keyval in [0x61, 0xff08, 0xff0d, 0xff51, 0xffff] {
            assert!(!is_modifier_key(keyval), "{keyval:#x}");
        }
    }

    #[test]
    fn test_should_commit_fullwidth_space() {
        let space = ' ' as u32;
        let hiragana = "InputMode.Hiragana";
        // 未入力・修飾キーなしの通常の Space だけが全角空白になる。
        assert!(should_commit_fullwidth_space(
            SpaceStyle::Fullwidth,
            space,
            0,
            false,
            hiragana
        ));
        // CapsLock / NumLock のロック状態は修飾キーとして扱わない。
        assert!(should_commit_fullwidth_space(
            SpaceStyle::Fullwidth,
            space,
            key::LOCK_MASK | key::MOD2_MASK,
            false,
            hiragana
        ));
        // 変換中（未確定入力あり）の Space は変換操作に譲る。
        assert!(!should_commit_fullwidth_space(
            SpaceStyle::Fullwidth,
            space,
            0,
            true,
            hiragana
        ));
        // 修飾キー付き Space（Super+Space などのショートカット）は消費しない。
        for modifiers in [
            key::SHIFT_MASK,
            key::CONTROL_MASK,
            key::MOD1_MASK,
            key::MOD3_MASK,
            key::MOD4_MASK,
            key::MOD5_MASK,
            key::SUPER_MASK,
            key::HYPER_MASK,
            key::META_MASK,
        ] {
            assert!(!should_commit_fullwidth_space(
                SpaceStyle::Fullwidth,
                space,
                modifiers,
                false,
                hiragana
            ));
        }
        // 半角スタイル・Space 以外・英数モードでは確定しない。
        assert!(!should_commit_fullwidth_space(
            SpaceStyle::Halfwidth,
            space,
            0,
            false,
            hiragana
        ));
        assert!(!should_commit_fullwidth_space(
            SpaceStyle::Fullwidth,
            'a' as u32,
            0,
            false,
            hiragana
        ));
        assert!(!should_commit_fullwidth_space(
            SpaceStyle::Fullwidth,
            space,
            0,
            false,
            "InputMode.Alphanumeric"
        ));
    }

    #[test]
    fn test_keyval_to_char_valid() {
        // 通常のASCII文字
        assert_eq!(keyval_to_char('a' as u32), Some('a'));
        assert_eq!(keyval_to_char('Z' as u32), Some('Z'));
        assert_eq!(keyval_to_char('0' as u32), Some('0'));

        // 日本語文字
        assert_eq!(keyval_to_char('あ' as u32), Some('あ'));
        assert_eq!(keyval_to_char('漢' as u32), Some('漢'));
    }

    #[test]
    fn test_keyval_to_char_invalid() {
        // サロゲートペア範囲（無効）
        assert_eq!(keyval_to_char(0xD800), None);
        assert_eq!(keyval_to_char(0xDFFF), None);

        // Unicodeの範囲外
        assert_eq!(keyval_to_char(0x110000), None);
        assert_eq!(keyval_to_char(0xFFFFFFFF), None);
    }

    #[test]
    fn test_commands_map_not_empty() {
        // コマンドマップが空でないことを確認
        let commands = commands_map();
        assert!(!commands.is_empty(), "Command map should not be empty");
        assert!(
            commands.len() > 20,
            "Command map should have at least 20 commands"
        );
    }

    #[test]
    fn test_commands_map_contains_essential_commands() {
        // 必須コマンドが登録されていることを確認
        let commands = commands_map();

        let essential_commands = vec![
            "commit_candidate",
            "commit_preedit",
            "escape",
            "page_up",
            "page_down",
            "set_input_mode_hiragana",
            "set_input_mode_alnum",
            "update_candidates",
            "erase_character_before_cursor",
            "cursor_up",
            "cursor_down",
            "cursor_left",
            "cursor_right",
        ];

        for cmd in essential_commands {
            assert!(
                commands.contains_key(cmd),
                "Command map should contain '{}' command",
                cmd
            );
        }
    }

    #[test]
    fn test_commands_map_contains_number_commands() {
        // 数字キーコマンドが全て登録されていることを確認
        let commands = commands_map();

        for i in 0..=9 {
            let cmd_name = format!("press_number_{}", i);
            assert!(
                commands.contains_key(cmd_name.as_str()),
                "Command map should contain '{}' command",
                cmd_name
            );
        }
    }

    #[test]
    fn test_commands_map_contains_conversion_commands() {
        // 変換系コマンドが登録されていることを確認
        let commands = commands_map();

        let conversion_commands = vec![
            "convert_to_full_hiragana",
            "convert_to_full_katakana",
            "convert_to_half_katakana",
            "convert_to_full_romaji",
            "convert_to_half_romaji",
        ];

        for cmd in conversion_commands {
            assert!(
                commands.contains_key(cmd),
                "Command map should contain '{}' command",
                cmd
            );
        }
    }

    #[test]
    fn test_commands_map_contains_commit_and_pass_through_commands() {
        // Home/End で確定してキーをアプリケーションへ通すコマンドが
        // 登録されていることを確認
        let commands = commands_map();

        assert!(commands.contains_key("commit_candidate_and_pass_through"));
        assert!(commands.contains_key("commit_preedit_and_pass_through"));
    }

    #[test]
    fn test_commands_map_contains_clause_extension_commands() {
        // 文節伸縮コマンドが登録されていることを確認
        let commands = commands_map();

        assert!(commands.contains_key("extend_clause_right"));
        assert!(commands.contains_key("extend_clause_left"));
    }
}
