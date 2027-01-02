use akaza_session::key;
use libakaza::config::{SpaceStyle, SymbolStyle};

use super::test_harness::Harness;

/// 英字のまま入力しているときの BackSpace は、1 文字ずつ消す
#[test]
fn test_backspace_in_latin_input() {
    let mut t = Harness::new();
    t.type_text("Go");
    assert_eq!(t.screen.preedit, "Go");
    t.press("BackSpace");
    assert_eq!(t.screen.preedit, "G");
}

#[test]
fn test_suggest_then_commit_hiragana() {
    let mut t = Harness::new();
    t.type_text("kisya");
    // サジェストの候補は出るが、選ぶまではひらがなのまま
    assert_eq!(t.screen.preedit, "きしゃ");
    assert_eq!(t.screen.highlight, 0..3);
    assert_eq!(t.screen.candidates, ["記者", "木社"]);

    t.press("Return");
    assert_eq!(t.screen.committed, "きしゃ");
    assert_eq!(t.screen.preedit, "");
    assert!(t.screen.candidates.is_empty());
    assert_eq!(t.screen.auxiliary_text, None);
}

#[test]
fn test_backspace() {
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("BackSpace");
    assert_eq!(t.screen.preedit, "き");
    t.press("BackSpace");
    assert_eq!(t.screen.preedit, "");
    assert!(!t.send_key("BackSpace"), "空ならアプリケーションに渡す");
}

/// 確定していない文字があるうちは、カーソルや入力欄を動かすキーをアプリケーションに渡さない
#[test]
fn test_navigation_keys_during_input() {
    for key in [
        "Left", "Right", "Up", "Down", "Tab", "S-Left", "S-Right", "S-Tab", "Page_Up", "Delete",
    ] {
        let mut t = Harness::new();
        assert!(!t.send_key(key), "{key}");
        for text in ["k", "kisya"] {
            let mut t = Harness::with_config(|config| config.use_prediction = false);
            t.type_text(text);
            assert!(t.send_key(key), "{text} {key}");
            assert_eq!(t.screen.committed, "", "{text} {key}");
        }
    }

    // ショートカットと、確定してから渡す Home は、これまでどおり渡す
    let mut t = Harness::new();
    t.type_text("kisya");
    assert!(!t.send_key("C-Left"));
    // Super は、IBus では SUPER_MASK も、fcitx5 では MOD4_MASK だけが付く
    for modifiers in [key::MOD4_MASK, key::SUPER_MASK] {
        let handled = (t.session).process_key_event(&mut t.screen, 0xff51, 0, modifiers);
        assert!(!handled, "{modifiers:#x}");
    }
    assert!(!t.send_key("Home"));
    assert_eq!(t.screen.committed, "きしゃ");
}

/// 入力を消したら、消す前の分節パターンは Tab で選べない
#[test]
fn test_tab_after_backspace_ignores_old_suggestion() {
    for cancel_conversion in [false, true] {
        let mut t = Harness::new();
        t.type_text("kisya");
        if cancel_conversion {
            t.press("space");
            t.press("Escape");
        }
        t.press("BackSpace");
        t.press("Tab");
        assert_eq!(t.screen.preedit, "き");
        t.press("Return");
        assert_eq!(t.screen.committed, "き");
        assert!(t.learned().is_empty());
    }
}

#[test]
fn test_select_suggestion() {
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("Tab");
    assert_eq!(t.screen.preedit, "木社");
    assert_eq!(t.screen.cursor_pos, 1);
    t.press("Return");
    assert_eq!(t.screen.committed, "木社");
    assert_eq!(t.learned(), ["木/社"]);
}

#[test]
fn test_convert_and_select_candidate() {
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("space");
    assert_eq!(t.screen.preedit, "記者");
    assert_eq!(t.screen.candidates, ["記者", "汽車"]);
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("きしゃ"));

    t.press("space");
    assert_eq!(t.screen.preedit, "汽車");
    assert_eq!(t.screen.cursor_pos, 1);
    t.press("Return");
    assert_eq!(t.screen.committed, "汽車");
    assert_eq!(t.learned(), ["汽車"]);
}

#[test]
fn test_typing_commits_conversion() {
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("space");
    t.type_text("a");
    assert_eq!(t.screen.committed, "記者");
    assert_eq!(t.screen.preedit, "あ");
}

/// サジェストが出ていない状態から変換しても、候補の一覧と一緒に読みを表示する
#[test]
fn test_show_reading_with_candidates() {
    let mut t = Harness::new();
    t.type_text("ki");
    assert_eq!(t.screen.auxiliary_text, None);
    t.press("space");
    assert_eq!(t.screen.candidates, ["き"]);
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("き"));

    let mut t = Harness::with_config(|config| config.live_conversion = true);
    t.type_text("kisya");
    assert_eq!(t.screen.auxiliary_text, None);
    t.press("space");
    assert_eq!(t.screen.candidates, ["記者", "汽車"]);
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("きしゃ"));
}

#[test]
fn test_escape_returns_to_hiragana() {
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("space");
    t.press("Escape");
    assert_eq!(t.screen.preedit, "きしゃ");
    assert_eq!(t.screen.committed, "");
}

#[test]
fn test_move_between_clauses() {
    let mut t = Harness::new();
    t.type_text("watasino");
    t.press("space");
    assert_eq!(t.screen.preedit, "私の");
    t.press("Right");
    assert_eq!(t.screen.candidates, ["の", "野"]);
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("の"));
    t.press("space");
    assert_eq!(t.screen.preedit, "私野");
    t.press("Return");
    assert_eq!(t.learned(), ["私/野"]);
}

#[test]
fn test_change_clause_length() {
    let mut t = Harness::new();
    t.type_text("watasino");
    t.press("space");
    t.press("S-Left");
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("わた"));
    t.press("S-Right");
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("わたし"));
}

/// 文節の長さを変えたら、候補の一覧も変わった後の文節のものになる
#[test]
fn test_candidates_follow_clause_length() {
    let mut t = Harness::new();
    t.type_text("watasino");
    t.press("space");
    assert_eq!(t.screen.candidates, ["私", "渡し", "わたし"]);
    t.press("space");
    assert_eq!(t.screen.cursor_pos, 1);

    t.press("S-Right");
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("わたしの"));
    assert_eq!(t.screen.candidates, ["わたしの"]);
    assert_eq!(t.screen.cursor_pos, 0);

    t.press("S-Left");
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("わたし"));
    assert_eq!(t.screen.candidates, ["わたし"]);
}

/// Tab で分節パターンを切り替えたら、候補の一覧も切り替えた後の文節のものになる
#[test]
fn test_candidates_follow_segmentation() {
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("space");
    assert_eq!(t.screen.candidates, ["記者", "汽車"]);
    t.press("Tab");
    assert_eq!(t.screen.preedit, "木社");
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("き"));
    assert_eq!(t.screen.candidates, ["木"]);
}

/// 変換した直後の数字は、候補の番号ではなく、続きの文字として入力する
#[test]
fn test_number_after_conversion() {
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("space");
    t.press("2");
    assert_eq!(t.screen.committed, "記者");
    assert_eq!(t.screen.preedit, "2");

    // テンキーの数字は、アプリケーションが確定した文字の後ろに入力する
    const KP_2: u32 = 0xffb2;
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("space");
    assert!(!t.session.process_key_event(&mut t.screen, KP_2, 0, 0));
    assert_eq!(t.screen.committed, "記者");
    assert_eq!(t.screen.preedit, "");

    // Space を離したときや、Shift だけを押したときも、変換した直後のまま
    const RELEASE: u32 = 1 << 30;
    const SHIFT_L: u32 = 0xffe1;
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("space");
    t.session.process_key_event(&mut t.screen, 0x20, 0, RELEASE);
    t.session.process_key_event(&mut t.screen, SHIFT_L, 0, 0);
    t.press("2");
    assert_eq!(t.screen.committed, "記者");
}

/// 候補を選ぶ操作をしたあとは、数字で候補を選べる
#[test]
fn test_select_candidate_by_number() {
    for key in ["space", "Down", "Up"] {
        let mut t = Harness::new();
        t.type_text("kisya");
        t.press("space");
        t.press(key);
        t.press("2");
        assert_eq!(t.screen.committed, "", "{key}");
        assert_eq!(t.screen.preedit, "汽車", "{key}");
    }

    // 候補の一覧のボタンでページを送ったときも同じ
    let mut t = Harness::new();
    t.type_text("kazu");
    t.press("space");
    t.session.page_down(&mut t.screen);
    t.press("2");
    assert_eq!(t.screen.committed, "");
    assert_eq!(t.screen.preedit, "千");

    // 打ち直して変換すると、また文字の入力になる
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("space");
    t.press("space");
    t.press("BackSpace");
    t.press("space");
    t.press("2");
    assert_eq!(t.screen.committed, "記者");
}

/// 候補が 1 ページに収まらないときの選択
#[test]
fn test_candidate_pages() {
    let mut t = Harness::new();
    t.type_text("kazu");
    t.press("space");
    t.press("space");
    t.press("3");
    assert_eq!(t.screen.preedit, "三");

    t.press("Page_Down");
    assert_eq!(t.screen.preedit, "千");
    t.press("1");
    assert_eq!(t.screen.preedit, "百");
    // 2 ページ目に 3 番目はないので、選択は変わらない
    t.session.click_candidate(&mut t.screen, 2);
    assert_eq!(t.screen.committed, "");
    t.session.click_candidate(&mut t.screen, 1);
    assert_eq!(t.screen.committed, "千");
}

/// 選んだ候補が第 1 候補より短くても、強調の範囲が未確定文字列をはみ出さない
#[test]
fn test_highlight_stays_in_preedit() {
    let mut t = Harness::new();
    t.type_text("mijikai");
    t.press("space");
    t.press("space");
    assert_eq!(t.screen.preedit, "短");
    assert_eq!(t.screen.highlight, 1..1);
}

/// 大文字で始まる入力は変換しないが、文節を縮めたら、ひらがなとして変換し直す
#[test]
fn test_change_clause_length_of_uppercase_input() {
    let mut t = Harness::new();
    t.press("S-A");
    t.type_text("kane");
    t.press("space");
    assert_eq!(t.screen.preedit, "Akane");
    // 右に文節がないので伸ばせない
    t.press("S-Right");
    assert_eq!(t.screen.preedit, "Akane");

    t.press("S-Left");
    assert_eq!(t.screen.preedit, "あかね");
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("あか"));
    t.press("S-Left");
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("あ"));
    t.press("Return");
    assert_eq!(t.learned(), ["あ/かね"]);
}

/// ひらがなにならない入力、1 文字の入力、URL は、文節の長さを変えられない
#[test]
fn test_uppercase_input_that_cannot_be_split() {
    for keys in [&["S-N", "S-H", "S-K"][..], &["S-A"]] {
        for change in ["S-Left", "S-Right"] {
            let mut t = Harness::new();
            for key in keys {
                t.press(key);
            }
            let input = keys.concat().replace("S-", "");
            t.press("space");
            t.press(change);
            assert_eq!(t.screen.preedit, input, "{change}");
            t.press("Return");
            assert_eq!(t.screen.committed, input, "{change}");
        }
    }
    let mut t = Harness::new();
    t.type_text("https://a.jp");
    t.press("space");
    t.press("S-Left");
    assert_eq!(t.screen.preedit, "https://a.jp");
}

#[test]
fn test_convert_to_katakana() {
    let mut t = Harness::new();
    t.type_text("ka");
    t.press("F7");
    assert_eq!(t.screen.preedit, "カ");
    t.press("Return");
    assert_eq!(t.screen.committed, "カ");
}

/// サジェストの候補が出ていても、F7 でカタカナになる
#[test]
fn test_convert_suggestion_to_katakana() {
    for select_suggestion in [false, true] {
        let mut t = Harness::new();
        t.type_text("kisya");
        if select_suggestion {
            t.press("Tab");
        }
        t.press("F7");
        assert_eq!(t.screen.preedit, "キシャ");
        assert_eq!(t.screen.candidates, ["キシャ"]);
        assert_eq!(t.screen.auxiliary_text.as_deref(), Some("きしゃ"));
        t.press("Return");
        assert_eq!(t.screen.committed, "キシャ");
        assert_eq!(t.learned(), ["キシャ"]);
    }
}

#[test]
fn test_typing_after_katakana_commits_it() {
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("F7");
    t.type_text("no");
    assert_eq!(t.screen.committed, "キシャ");
    assert_eq!(t.screen.preedit, "の");
}

/// 「な」になるかもしれない n は、「ん」に決まるまでそのまま表示する
#[test]
fn test_pending_n() {
    let mut t = Harness::new();
    for (key, preedit) in [("n", "n"), ("y", "ny"), ("a", "にゃ"), ("n", "にゃn")] {
        t.press(key);
        assert_eq!(t.screen.preedit, preedit);
    }
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("にゃn"));
    // 確定するときは「ん」にする
    t.press("Return");
    assert_eq!(t.screen.committed, "にゃん");

    t.type_text("hogenn");
    assert_eq!(t.screen.preedit, "ほげん");
}

/// 「/」キーは「・」になる。テンキーの「/」は、アプリケーションが半角のまま入力する
#[test]
fn test_slash() {
    let mut t = Harness::new();
    t.type_text("a/i");
    assert_eq!(t.screen.preedit, "あ・い");
    // F10 で、打ったとおりの半角にできる
    t.press("F10");
    assert_eq!(t.screen.preedit, "a/i");
    t.press("Return");
    assert_eq!(t.screen.committed, "a/i");

    const KP_DIVIDE: u32 = 0xffaf;
    assert!(!t.session.process_key_event(&mut t.screen, KP_DIVIDE, 0, 0));
    assert_eq!(t.screen.preedit, "");

    // 数字にはさまれた「/」は、半角のままになる
    t.type_text("12/31");
    assert_eq!(t.screen.preedit, "12/31");
}

/// 数字にはさまれた「-」は、長音にせず半角のまま入力する
#[test]
fn test_hyphen_in_numbers() {
    let mut t = Harness::new();
    // 続きがまだないときは、打ったとおりにする。「2-ru」と続けば「2ーる」になる
    t.type_text("03-");
    assert_eq!(t.screen.preedit, "03-");
    t.type_text("1234");
    assert_eq!(t.screen.preedit, "03-1234");
    t.press("space");
    assert_eq!(t.screen.preedit, "03-1234");
    t.press("Return");
    assert_eq!(t.screen.committed, "03-1234");

    let mut t = Harness::new();
    t.type_text("3ra-menn");
    assert_eq!(t.screen.preedit, "3らーめん");
}

#[test]
fn test_slash_follows_symbol_style() {
    for style in [
        SymbolStyle::Western,
        SymbolStyle::JapaneseBracketWesternSlash,
    ] {
        let mut t = Harness::with_config(|config| config.symbol_style = style);
        t.type_text("/");
        assert_eq!(t.screen.preedit, "/");
    }
}

#[test]
fn test_input_modes() {
    let mut t = Harness::new();
    t.type_text("a");
    // 切り替えると、入力中の文字列は確定する
    t.press("Muhenkan");
    assert_eq!(t.screen.input_mode, Some("InputMode.Alphanumeric"));
    assert!(!t.send_key("a"), "英数モードではアプリケーションに渡す");
    t.press("Henkan");
    assert_eq!(t.screen.input_mode, Some("InputMode.Hiragana"));
    t.type_text("ka");
    assert_eq!(t.screen.preedit, "か");
}

#[test]
fn test_keys_passed_to_application() {
    let mut t = Harness::new();
    for name in ["Return", "BackSpace", "space", "Left", "C-a"] {
        assert!(!t.send_key(name), "{name}");
    }
    let release = key::RELEASE_MASK;
    let handled = t
        .session
        .process_key_event(&mut t.screen, 'a' as u32, 0, release);
    assert!(!handled);
    assert_eq!(t.screen.preedit, "");
}

#[test]
fn test_fullwidth_space() {
    let mut t = Harness::with_config(|config| config.space_style = SpaceStyle::Fullwidth);
    t.press("space");
    assert_eq!(t.screen.committed, "\u{3000}");
}

#[test]
fn test_live_conversion() {
    let mut t = Harness::with_config(|config| config.live_conversion = true);
    t.type_text("kisya");
    assert_eq!(t.screen.preedit, "記者");
    assert!(t.screen.candidates.is_empty());
    t.press("Return");
    assert_eq!(t.screen.committed, "記者");
}

/// サジェストの候補が出ていても、ひらがなのまま確定したら、その候補は学習しない
#[test]
fn test_committing_hiragana_does_not_learn_suggestion() {
    let mut t = Harness::new();
    t.type_text("kisya");
    assert!(!t.screen.candidates.is_empty());
    t.press("Return");
    assert_eq!(t.screen.committed, "きしゃ");
    assert!(t.learned().is_empty());
}

/// 直前に確定した語を、続きとみなせる間だけ次の変換に使う
#[test]
fn test_left_context() {
    type Action = fn(&mut Harness);
    const NOTHING: Action = |_| {};
    let cases: [(&str, bool, Action, &str); 5] = [
        ("設定がオフ", false, NOTHING, "記者"),
        ("設定がオン", true, NOTHING, "汽車"),
        (
            "修飾キーだけを押す",
            true,
            |t| assert!(!t.send_key("Shift_L")),
            "汽車",
        ),
        (
            "アプリケーションに渡るキーを押す",
            true,
            |t| assert!(!t.send_key("Left")),
            "記者",
        ),
        (
            "フロントエンドが文脈を捨てる",
            true,
            |t| t.session.reset(&mut t.screen),
            "記者",
        ),
    ];
    for (name, use_left_context, action, expected) in cases {
        let mut t = Harness::with_config(|config| config.use_left_context = use_left_context);
        t.type_text("no");
        t.press("Return");
        action(&mut t);
        t.type_text("kisya");
        t.press("space");
        assert_eq!(t.screen.preedit, expected, "{name}");
    }
}

/// 学習してほしくない入力欄では、変換はできるが学習はしない
#[test]
fn test_private_field_does_not_learn() {
    let mut t = Harness::new();
    t.session.set_private(true);
    t.type_text("kisya");
    t.press("space");
    t.press("Return");
    assert_eq!(t.screen.committed, "記者");
    assert!(t.learned().is_empty());

    // ほかの入力欄に移れば、また学習する。前の欄で確定した語は文脈に使わない
    t.session.set_private(false);
    t.type_text("kisya");
    t.press("space");
    assert_eq!(t.screen.preedit, "記者");
    t.press("Return");
    assert_eq!(t.learned(), ["記者"]);
}

/// 学習してほしくない入力欄で打った内容は、欄が変わってから確定しても学習しない
#[test]
fn test_input_started_in_private_field_is_not_learned() {
    let mut t = Harness::new();
    t.session.set_private(true);
    t.type_text("kisya");
    t.session.set_private(false);
    t.press("space");
    t.press("Return");
    assert_eq!(t.screen.committed, "記者");
    assert!(t.learned().is_empty());

    t.session.set_private(false);
    t.type_text("kisya");
    t.press("space");
    t.press("Return");
    assert_eq!(t.learned(), ["記者"]);
}

/// Ctrl+Delete で、選んでいる候補の学習内容を忘れて変換し直す
#[test]
fn test_forget_candidate() {
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("space");
    t.press("C-Delete");
    assert_eq!(t.screen.candidates, ["汽車", "記者"]);
    assert_eq!(t.screen.preedit, "汽車");
    assert_eq!(t.screen.cursor_pos, 0);
    assert_eq!(t.screen.committed, "");

    t.press("Return");
    assert_eq!(t.screen.committed, "汽車");
    assert_eq!(t.screen.auxiliary_text, None);
}

/// 文節の区切りと、ほかの文節で選んだ候補は変わらない
#[test]
fn test_forget_candidate_keeps_other_clauses() {
    let mut t = Harness::new();
    t.type_text("watasino");
    t.press("space");
    t.press("space");
    t.press("Right");
    assert_eq!(t.screen.preedit, "渡しの");
    t.press("C-Delete");
    assert_eq!(t.screen.preedit, "渡し野");
    assert_eq!(t.screen.candidates, ["野", "の"]);
    t.press("Left");
    assert_eq!(t.screen.candidates, ["私", "渡し", "わたし"]);

    // Tab で選んだ分節パターンも残る
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("space");
    t.press("Tab");
    t.press("C-Delete");
    assert_eq!(t.screen.preedit, "木社");
    assert_eq!(t.screen.candidates, ["木"]);
}

#[test]
fn test_forget_candidate_that_is_not_learned() {
    let mut t = Harness::new();
    t.type_text("mijikai");
    t.press("space");
    t.press("space");
    t.press("C-Delete");
    assert_eq!(t.screen.preedit, "短");
    assert_eq!(t.screen.candidates, ["短い", "短"]);
    assert_eq!(
        t.screen.auxiliary_text.as_deref(),
        Some("「短」は学習していません")
    );
    // 候補を動かすと、読みの表示に戻る
    t.press("space");
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("みじかい"));
}

/// サジェストを選んでいるときは何も忘れない。変換していなければアプリケーションに渡す
#[test]
fn test_forget_candidate_works_only_in_conversion() {
    let mut t = Harness::new();
    assert!(!t.send_key("C-Delete"));
    t.type_text("kisya");
    assert!(!t.send_key("C-Delete"));
    t.press("Tab");
    t.press("C-Delete");
    assert_eq!(t.screen.candidates, ["記者", "木社"]);
    assert_eq!(t.screen.preedit, "木社");
}

/// サジェストの候補は、クリックや Page Up でも一覧のとおりに選べる
#[test]
fn test_select_suggestion_by_click_and_page_key() {
    let mut t = Harness::new();
    t.type_text("kisya");
    t.session.click_candidate(&mut t.screen, 1);
    assert_eq!(t.screen.committed, "木社");
    assert_eq!(t.learned(), ["木/社"]);

    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("Page_Up");
    assert_eq!(t.screen.cursor_pos, 1);
    assert_eq!(t.screen.preedit, "木社");
    t.press("1");
    assert_eq!(t.screen.preedit, "記者");
    t.press("Return");
    assert_eq!(t.screen.committed, "記者");
}

/// 「私の」を確定して、予測に出る状態にする
fn harness_with_phrase() -> Harness {
    let mut t = Harness::new();
    commit_watasino(&mut t);
    t
}

fn commit_watasino(t: &mut Harness) {
    t.type_text("watasino");
    t.press("space");
    t.press("Return");
    assert_eq!(t.screen.committed, "私の");
    t.screen.committed.clear();
    // 直前の単語があると候補の順が変わるので、文脈を切る
    t.session.clear_left_context();
}

/// 確定した語句は、読みの途中で候補に出て、Tab と Enter で確定できる
#[test]
fn test_predict_learned_phrase() {
    let mut t = harness_with_phrase();
    t.type_text("wata");
    // 選ぶまでは、入力した読みのまま
    assert_eq!(t.screen.preedit, "わた");
    assert_eq!(t.screen.candidates, ["わた", "私の"]);
    assert_eq!(t.screen.cursor_pos, 0);

    t.press("Tab");
    assert_eq!(t.screen.preedit, "私の");
    assert_eq!(t.screen.cursor_pos, 1);
    t.press("Return");
    assert_eq!(t.screen.committed, "私の");
    assert_eq!(t.screen.preedit, "");
    assert!(t.screen.candidates.is_empty());
    assert_eq!(t.learned(), ["私/の", "私/の"]);

    // クリックでも同じ
    t.type_text("wata");
    t.session.click_candidate(&mut t.screen, 1);
    assert_eq!(t.screen.committed, "私の私の");
}

/// ローマ字の途中では、続きが合う語句だけを出す
#[test]
fn test_prediction_follows_pending_romaji() {
    for (typed, predicted) in [
        ("w", false),
        ("wat", true),
        ("watas", true),
        ("watak", false),
    ] {
        let mut t = harness_with_phrase();
        t.type_text(typed);
        let has_phrase = t.screen.candidates.iter().any(|it| it == "私の");
        assert_eq!(has_phrase, predicted, "{typed}");
    }
    // 打ち終わったら、続きはない
    let mut t = harness_with_phrase();
    t.type_text("watasino");
    assert_eq!(t.screen.candidates, ["私の"]);
}

/// 予測を無視して変換や確定をしても、これまでと変わらない
#[test]
fn test_ignoring_prediction() {
    let mut t = harness_with_phrase();
    t.type_text("wata");
    t.press("space");
    assert_eq!(t.screen.candidates, ["わた"]);
    assert_eq!(t.screen.preedit, "わた");
    let preedit = t.screen.preedit.clone();
    t.press("Tab");
    assert_eq!(
        t.screen.preedit, preedit,
        "変換中の分節パターンに予測は混ざらない"
    );
    t.press("Return");
    assert_eq!(t.screen.committed, "わた");

    for key in ["F7", "Escape"] {
        for select in [false, true] {
            let mut t = harness_with_phrase();
            t.type_text("wata");
            if select {
                t.press("Tab");
            }
            t.press(key);
            let expected = if key == "F7" { "ワタ" } else { "わた" };
            assert_eq!(t.screen.preedit, expected);
            t.press("Tab");
            assert_eq!(t.screen.preedit, expected);
            t.press("Return");
            assert_eq!(t.screen.committed, expected);
        }
    }
}

/// 予測を選んだあとの操作
#[test]
fn test_keys_after_selecting_prediction() {
    let select = || {
        let mut t = harness_with_phrase();
        t.type_text("wata");
        t.press("Tab");
        assert_eq!(t.screen.preedit, "私の");
        t
    };

    // 続けて入力すると、予測を確定してから次の入力が始まる
    let mut t = select();
    t.type_text("ki");
    assert_eq!(t.screen.committed, "私の");
    assert_eq!(t.screen.preedit, "き");

    // 選ぶのをやめると、入力した読みに戻る
    let mut t = select();
    t.press("BackSpace");
    assert_eq!(t.screen.committed, "");
    assert_eq!(t.screen.preedit, "わた");
    assert_eq!(t.screen.candidates, ["わた", "私の"]);
    assert_eq!(t.screen.cursor_pos, 0);
    t.press("BackSpace");
    assert_eq!(t.screen.preedit, "わ");

    // 打っていない部分は、文節を伸縮できない
    for key in ["S-Right", "S-Left"] {
        let mut t = select();
        t.press(key);
        assert_eq!(t.screen.preedit, "私の");
    }
}

/// 予測を選んで Ctrl+Delete を押すと、その語句だけを忘れる
#[test]
fn test_forget_prediction() {
    let mut t = harness_with_phrase();
    t.type_text("wata");
    t.press("Tab");
    t.press("C-Delete");
    assert_eq!(t.screen.preedit, "わた");
    assert_eq!(t.screen.candidates, ["わた"]);
    assert_eq!(t.screen.committed, "");
}

/// 学習しない欄、ひらがなのままの確定、設定でオフにしたときは、語句を覚えない
#[test]
fn test_phrase_is_not_learned() {
    let assert_no_prediction = |t: &mut Harness| {
        t.type_text("wata");
        assert_eq!(t.screen.candidates, ["わた"]);
    };

    let mut t = Harness::new();
    t.session.set_private(true);
    commit_watasino(&mut t);
    t.session.set_private(false);
    assert_no_prediction(&mut t);

    let mut t = Harness::new();
    t.type_text("watasino");
    t.press("Return");
    assert_no_prediction(&mut t);

    let mut t = Harness::with_config(|config| config.use_prediction = false);
    commit_watasino(&mut t);
    assert_no_prediction(&mut t);
}

/// 学習しない欄では、ほかの欄で覚えた語句も出さない
#[test]
fn test_prediction_is_hidden_in_private_field() {
    let mut t = harness_with_phrase();
    t.session.set_private(true);
    t.type_text("wata");
    assert_eq!(t.screen.candidates, ["わた"]);
    t.press("Return");
    t.session.set_private(false);
    t.type_text("wata");
    assert_eq!(t.screen.candidates, ["わた", "私の"]);

    // 設定でオフなら、欄を移ってもオフのまま
    let mut t = Harness::with_config(|config| config.use_prediction = false);
    t.session.set_private(true);
    t.session.set_private(false);
    commit_watasino(&mut t);
    t.type_text("wata");
    assert_eq!(t.screen.candidates, ["わた"]);
}

/// 「わたしの」のつもりで、余分な t を打ったもの
const TYPO: &str = "watashtino";

/// 打ち間違いを直した変換結果が候補の先頭に出て、Space で変換できる
#[test]
fn test_correct_typo() {
    let mut t = Harness::new();
    t.type_text(TYPO);
    // 変換するまでは、打ったとおりに表示する
    assert_eq!(t.screen.preedit, "わたshちの");
    assert_eq!(
        t.screen.candidates,
        ["私の（補正: わたshちの → わたしの）", "わたshちの"]
    );
    assert_eq!(t.screen.cursor_pos, 0);
    t.press("space");
    assert_eq!(t.screen.preedit, "私の");
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("わたし"));
    assert_eq!(t.screen.candidates, ["私", "渡し", "わたし"]);
    t.press("Return");
    assert_eq!(t.screen.committed, "私の");
    assert_eq!(t.learned(), ["私/の"]);

    // 前の打ち間違いは残らない
    t.session.clear_left_context();
    t.type_text("watasino");
    t.press("space");
    t.press("Escape");
    assert_eq!(t.screen.preedit, "わたしの");
}

/// サジェストに出した変換結果と、Space を押したときの変換結果が変わらない
#[test]
fn test_typo_correction_is_same_after_conversion() {
    let mut t = Harness::new();
    t.type_text("tkoei");
    assert_eq!(
        t.screen.candidates,
        ["時計（補正: tこえい → とけい）", "tこえい"]
    );
    t.press("space");
    assert_eq!(t.screen.preedit, "時計");
}

/// 直してほしくないときは、打ったとおりに確定や変換ができる
#[test]
fn test_reject_typo_correction() {
    let typed = "わたshちの";

    // Enter は、表示しているとおりに確定する
    let mut t = Harness::new();
    t.type_text(TYPO);
    t.press("Return");
    assert_eq!(t.screen.committed, typed);
    assert!(t.learned().is_empty());

    // 候補の 2 つ目は、打ったとおりの変換結果
    let mut t = Harness::new();
    t.type_text(TYPO);
    t.press("Tab");
    assert_eq!(t.screen.cursor_pos, 1);
    assert_eq!(t.screen.preedit, typed);
    t.press("Return");
    assert_eq!(t.screen.committed, typed);

    // Space で直したあとは、打ったとおりに戻せる。もう一度変換しても直さない
    for key in ["BackSpace", "Escape"] {
        let mut t = Harness::new();
        t.type_text(TYPO);
        t.press("space");
        t.press(key);
        assert_eq!(t.screen.preedit, typed, "{key}");
        assert_eq!(t.screen.committed, "");
        t.press("space");
        assert_eq!(t.screen.preedit, typed, "{key}");
        assert_eq!(t.screen.candidates, [typed]);
    }

    // 戻したあとの Tab で、直した読みの変換結果が出てきてはいけない
    let mut t = Harness::new();
    t.type_text("kihsa");
    t.press("space");
    assert_eq!(t.screen.preedit, "記者");
    t.press("BackSpace");
    t.send_key("Tab");
    assert_eq!(t.screen.preedit, "きhさ");
    t.press("Return");
    assert_eq!(t.screen.committed, "きhさ");

    // カタカナにするときも、打ったとおりの入力を使う
    let mut t = Harness::new();
    t.type_text(TYPO);
    t.press("F7");
    assert_eq!(t.screen.preedit, "ワタshチノ");
}

/// 直した変換結果を、サジェストの一覧から選んだあとの操作
#[test]
fn test_keys_after_selecting_typo_correction() {
    let select = || {
        let mut t = Harness::new();
        t.type_text(TYPO);
        t.press("Tab");
        t.press("Up");
        assert_eq!(t.screen.cursor_pos, 0);
        assert_eq!(t.screen.preedit, "私の");
        t
    };

    let mut t = select();
    t.press("Return");
    assert_eq!(t.screen.committed, "私の");
    assert_eq!(t.learned(), ["私/の"]);

    // 続きは、直したローマ字に続ける
    let mut t = select();
    t.type_text("ki");
    assert_eq!(t.screen.committed, "");
    assert_eq!(t.screen.preedit, "わたしのき");

    // 選ぶのをやめると、打ったとおりに戻る
    let mut t = select();
    t.press("BackSpace");
    assert_eq!(t.screen.preedit, "わたshちの");
    assert_eq!(
        t.screen.candidates,
        ["私の（補正: わたshちの → わたしの）", "わたshちの"]
    );

    // 文節は、直した読みで伸縮する
    let mut t = select();
    t.press("S-Left");
    assert_eq!(t.screen.preedit, "わたしの");
    let mut t = select();
    t.press("S-Right");
    assert_eq!(t.screen.preedit, "わたしの");

    // クリックでも確定できる
    for (index, expected) in [(0, "私の"), (1, "わたshちの")] {
        let mut t = Harness::new();
        t.type_text(TYPO);
        t.session.click_candidate(&mut t.screen, index);
        assert_eq!(t.screen.committed, expected);
    }
}

/// すべてかなになる入力でも、補正結果と入力どおりの変換を並べる
#[test]
fn test_correct_unnatural_input() {
    // 「みじかい」の a と i を入れ替えて打ったもの
    let typo = "mijikia";
    let typed = "みじきあ";

    let mut t = Harness::new();
    t.type_text(typo);
    assert_eq!(t.screen.preedit, typed);
    assert_eq!(
        t.screen.candidates,
        ["短い（補正: みじきあ → みじかい）", typed]
    );
    t.press("space");
    assert_eq!(t.screen.preedit, "短い");
    assert_eq!(t.screen.candidates, ["短い", "短"]);
    t.press("Return");
    assert_eq!(t.screen.committed, "短い");
    assert_eq!(t.learned(), ["短い"]);

    // 打ったとおりに戻せる。もう一度変換しても直さない
    let mut t = Harness::new();
    t.type_text(typo);
    t.press("space");
    t.press("BackSpace");
    assert_eq!(t.screen.preedit, typed);
    t.press("space");
    assert_eq!(t.screen.preedit, typed);

    // 入力どおりの候補を選んで確定できる
    let mut t = Harness::new();
    t.type_text(typo);
    t.press("Tab");
    assert_eq!(t.screen.preedit, typed);
    t.press("Return");
    assert_eq!(t.screen.committed, typed);

    // 自然に変換できる入力は、直さない
    let mut t = Harness::new();
    t.type_text("watasino");
    t.press("space");
    assert_eq!(t.screen.preedit, "私の");

    let mut t = Harness::with_config(|config| config.correct_typos = false);
    t.type_text(typo);
    t.press("space");
    assert_eq!(t.screen.preedit, typed);
}

/// 設定でオフにしたときと、ライブ変換のときは直さない
#[test]
fn test_typo_correction_is_off() {
    let mut t = Harness::with_config(|config| config.correct_typos = false);
    t.type_text(TYPO);
    assert_eq!(t.screen.candidates, ["わたshちの"]);
    t.press("space");
    assert_eq!(t.screen.preedit, "わたshちの");

    let mut t = Harness::with_config(|config| config.live_conversion = true);
    t.type_text(TYPO);
    assert_eq!(t.screen.preedit, "わたshちの");
}

/// `:` で絵文字の一覧が出て、選んで確定できること
#[test]
fn test_emoji_list() {
    let mut t = Harness::new();
    t.type_text(":");
    assert_eq!(t.screen.preedit, ":");
    assert_eq!(t.screen.candidates[..3], [":", "👍 :+1:", "🙏 :pray:"]);
    t.press("Tab");
    assert_eq!(t.screen.preedit, "👍");
    // 選んだあとの BackSpace は、選ぶのをやめるだけ
    t.press("BackSpace");
    assert_eq!(t.screen.preedit, ":");
    t.press("Tab");
    t.press("Return");
    assert_eq!(t.screen.committed, "👍");
    assert!(t.learned().is_empty());

    // 選ばなければ、これまでどおり「:」を入力できる
    for key in ["Return", "space"] {
        let mut t = Harness::new();
        t.type_text(":");
        t.press(key);
        assert_eq!(t.screen.committed + &t.screen.preedit, ":");
    }
}

/// キーワードで絞り込み、ショートコードを打ち終えたら Space で変換できること
#[test]
fn test_emoji_keyword() {
    let mut t = Harness::new();
    t.type_text(":tada");
    assert_eq!(t.screen.candidates[0], "🎉 :tada:");
    t.press("space");
    assert_eq!(t.screen.preedit, "🎉");
    t.press("Return");
    assert_eq!(t.screen.committed, "🎉");

    // 途中なら、先頭は読みの変換結果のまま
    let mut t = Harness::new();
    t.type_text(":tad");
    assert_eq!(t.screen.candidates[1], "🎉 :tada:");
    t.press("Tab");
    // 選んだあとに続けて打つと、絵文字を確定する
    t.type_text("ki");
    assert_eq!(t.screen.committed, "🎉");
    assert_eq!(t.screen.preedit, "き");
}

/// 絵文字を選ばずに Enter を押したら、打ったとおりの文字を確定すること
#[test]
fn test_emoji_not_selected() {
    for (input, expected) in [
        (":eyes", ":えyえs"),
        ("10:30", "10:30"),
        ("tokei:", "とけい:"),
    ] {
        let mut t = Harness::new();
        t.type_text(input);
        assert_eq!(t.screen.preedit, expected);
        t.press("Return");
        assert_eq!(t.screen.committed, expected);
        assert_eq!(t.screen.preedit, "");
        assert!(t.learned().is_empty());
    }
}

/// 確定していない読みに続けて入力できること。読みの部分だけを学習する
#[test]
fn test_emoji_after_reading() {
    let mut t = Harness::new();
    t.type_text("watasino:eyes");
    assert_eq!(t.screen.candidates[0], "私の👀 :eyes:");
    t.press("space");
    assert_eq!(t.screen.preedit, "私の👀");
    assert_eq!(t.screen.candidates, ["私", "渡し", "わたし"]);
    // 絵文字の読みは変換できないので、文節の伸縮は何もしない
    t.press("S-Right");
    t.press("S-Left");
    assert_eq!(t.screen.preedit, "私の👀");
    t.press("Return");
    assert_eq!(t.screen.committed, "私の👀");
    assert_eq!(t.learned(), ["私/の"]);
}

/// `:eyes:` と閉じたら、その場で絵文字になること
#[test]
fn test_emoji_closed() {
    let mut t = Harness::new();
    t.type_text(":eyes:");
    assert_eq!(t.screen.preedit, "👀");
    t.press("BackSpace");
    assert_ne!(t.screen.preedit, "👀");
    assert_eq!(t.screen.candidates[0], "👀 :eyes:");
    t.type_text(":ki");
    assert_eq!(t.screen.committed, "👀");
    assert_eq!(t.screen.preedit, "き");

    // Space を押しても、ほかの絵文字や読みに変わらない
    for (input, emoji) in [(":eyes:", "👀"), (":tada:", "🎉")] {
        for keys in [&["Return"][..], &["space", "Return"]] {
            let mut t = Harness::new();
            t.type_text(input);
            for key in keys {
                assert_eq!(t.screen.preedit, emoji);
                t.press(key);
            }
            assert_eq!(t.screen.committed, emoji);
            assert!(t.learned().is_empty());
        }
    }

    // 選ぶ操作をすれば、ほかの絵文字に進む
    for key in ["Tab", "Down"] {
        let mut t = Harness::new();
        t.type_text(":eyes:");
        t.press(key);
        assert_eq!(t.screen.preedit, "😍");
        t.press("Return");
        assert_eq!(t.screen.committed, "😍");
    }

    // 矢印は、確定していないうちはアプリケーションに渡さない
    for key in ["Left", "Right"] {
        let mut t = Harness::new();
        t.type_text(":eyes:");
        assert!(t.send_key(key), "{key}");
        assert_eq!(t.screen.preedit, "👀");
    }
}

/// 先頭の絵文字は、最初の Tab か ↓ で選ぶこと。もう一度押すと次に進む
#[test]
fn test_first_move_selects_leading_emoji() {
    for key in ["Tab", "Down"] {
        let mut t = Harness::new();
        t.type_text(":eyes");
        t.press(key);
        assert_eq!(t.screen.preedit, "👀");
        t.press("BackSpace");
        assert_eq!(t.screen.preedit, ":えyえs");
        t.press(key);
        t.press(key);
        assert_eq!(t.screen.preedit, "😍");
    }
}

/// ライブ変換でも、打ち終えたら絵文字になること
#[test]
fn test_emoji_in_live_conversion() {
    let mut t = Harness::with_config(|config| config.live_conversion = true);
    t.type_text(":eyes");
    assert_eq!(t.screen.preedit, "👀");
    t.press("Return");
    assert_eq!(t.screen.committed, "👀");
}

/// ライブ変換で `:` で閉じた絵文字は、続きを打っても読みに戻らないこと
#[test]
fn test_closed_emoji_is_kept_in_live_conversion() {
    for next in ["ki", "1", "-"] {
        let mut t = Harness::with_config(|config| config.live_conversion = true);
        t.type_text(":eyes:");
        assert_eq!(t.screen.preedit, "👀");
        t.type_text(next);
        assert_eq!(t.screen.committed, "👀", "{next}");
    }

    // 閉じていないあいだは、続きを打って絞り込める
    let mut t = Harness::with_config(|config| config.live_conversion = true);
    t.type_text(":eye");
    t.type_text("s");
    assert_eq!(t.screen.committed, "");
    assert_eq!(t.screen.preedit, "👀");

    // 時刻などの「:」は、絵文字として確定しない
    let mut t = Harness::with_config(|config| config.live_conversion = true);
    t.type_text("10:30:15");
    assert_eq!(t.screen.committed, "");
}

/// `:` のキーにかなを割り当てた表では、絵文字を出さない
#[test]
fn test_emoji_is_off_when_colon_is_kana() {
    let mut t = Harness::with_config(|config| {
        config.romkan = config.romkan.replace("default.json", "kana.json");
    });
    t.type_text(":");
    assert_eq!(t.screen.preedit, "ね");
    assert!(t.screen.candidates.is_empty());
}

/// 入力の途中では、テンキーの数字と記号も読みに入る。入力していないときはアプリケーションに渡す
#[test]
fn test_keypad_in_composition() {
    let mut t = Harness::new();
    assert!(!t.send_key("KP_2"));
    t.type_text("dai");
    t.press("KP_2");
    t.press("KP_Decimal");
    t.press("KP_3");
    assert_eq!(t.screen.preedit, "だい2.3");

    // 2 回目の Space のあとは、今までどおり候補の番号になる
    let mut t = Harness::new();
    t.type_text("watasi");
    t.press("space");
    t.press("space");
    t.press("KP_2");
    assert_eq!(t.screen.committed, "わたし");
}

/// かな入力のキーに数字があるときは、テンキーの数字をかなにしない
#[test]
fn test_keypad_in_kana_layout() {
    let mut t = Harness::with_config(|config| {
        config.romkan = config.romkan.replace("default.json", "kana.json");
    });
    t.type_text("3");
    assert_eq!(t.screen.preedit, "あ");
    assert!(!t.send_key("KP_3"));
    assert_eq!(t.screen.preedit, "あ");
}

/// 「A4」のような大文字と数字のあとは、かなとして変換する
#[test]
fn test_uppercase_code_before_kana() {
    let mut t = Harness::new();
    t.type_text("A4saizu");
    assert_eq!(t.screen.preedit, "A4さいず");
    t.press("space");
    assert!(t.screen.preedit.starts_with("A4"), "{}", t.screen.preedit);

    let mut t = Harness::new();
    t.type_text("A4");
    t.press("space");
    assert_eq!(t.screen.preedit, "A4");
}

/// 入力モードを切り替えたら、表示しているとおりに確定する。選んでいないサジェストは使わない
#[test]
fn test_change_input_mode_commits_preedit() {
    for (typed, expected) in [("kisya", "きしゃ"), ("ki", "き")] {
        let mut t = Harness::new();
        t.type_text(typed);
        t.press("Muhenkan");
        assert_eq!(t.screen.committed, expected);
        assert_eq!(t.screen.preedit, "");
        assert!(t.learned().is_empty());
    }

    // 変換していれば、変換結果を確定する
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("space");
    t.press("Muhenkan");
    assert_eq!(t.screen.committed, "記者");
    assert_eq!(t.learned(), ["記者"]);
}

/// サジェストを選んでから文節の長さや位置を変えたら、その文節の候補を選べる
#[test]
fn test_edit_clauses_of_selected_suggestion() {
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("Tab");
    assert_eq!(t.screen.preedit, "木社");
    t.press("S-Right");
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("きし"));
    assert_eq!(t.screen.candidates, ["きし"]);
    // 空白がアプリケーションに渡ると、確定していない文字より前に入る
    t.press("space");
    assert_eq!(t.screen.preedit, "きしゃ");

    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("Tab");
    t.press("Right");
    assert_eq!(t.screen.preedit, "木社");
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("しゃ"));
    assert_eq!(t.screen.candidates, ["社"]);
}

/// 文節の長さを変えたあとも、Escape と BackSpace を 1 回押せば読みに戻る
#[test]
fn test_cancel_after_changing_clause_length() {
    for key in ["Escape", "BackSpace"] {
        let mut t = Harness::new();
        t.type_text("watasino");
        t.press("space");
        t.press("S-Left");
        t.press(key);
        assert_eq!(t.screen.preedit, "わたしの");
        assert!(t.screen.candidates.is_empty());
        t.press("Return");
        assert_eq!(t.screen.committed, "わたしの");
        assert!(t.learned().is_empty());
    }
}

/// ほかの文節に移って戻ったら、選んでいた候補から続ける
#[test]
fn test_return_to_clause_with_selected_candidate() {
    let mut t = Harness::new();
    t.type_text("watasino");
    t.press("space");
    t.press("space");
    assert_eq!(t.screen.preedit, "渡しの");
    t.press("Right");
    assert_eq!(t.screen.cursor_pos, 0);
    t.press("Left");
    assert_eq!(t.screen.cursor_pos, 1);
    t.press("space");
    assert_eq!(t.screen.preedit, "わたしの");
}

/// 数字で候補を選んだら、一覧のカーソルも動く
#[test]
fn test_number_moves_cursor() {
    let mut t = Harness::new();
    t.type_text("kisya");
    t.press("space");
    t.press("space");
    t.press("1");
    assert_eq!(t.screen.preedit, "記者");
    assert_eq!(t.screen.cursor_pos, 0);
}

/// 変換結果が変わらない n を打ったときも、一覧の読みを preedit に合わせる
#[test]
fn test_auxiliary_text_follows_pending_n() {
    let mut t = Harness::new();
    t.type_text("honn");
    assert_eq!(t.screen.preedit, "ほん");
    assert_eq!(t.screen.auxiliary_text.as_deref(), Some("ほん"));
}

/// カタカナモードで、サジェストがひらがなだけのときも、F6 でひらがなになる
#[test]
fn test_convert_to_hiragana_in_katakana_mode() {
    let mut t = Harness::new();
    t.press("C-S-k");
    t.type_text("sora");
    assert_eq!(t.screen.preedit, "ソラ");
    t.press("F6");
    assert_eq!(t.screen.preedit, "そら");
}
