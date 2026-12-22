use serial_test::serial;

use super::test_harness::IBusTestHarness;

/// 変換せずに Enter を押すと、ひらがなのまま確定する
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_commit_hiragana() {
    let ibus = IBusTestHarness::start();

    ibus.type_text("watasi");
    ibus.assert_preedit("わたし");
    ibus.assert_committed("");

    ibus.press("Return");
    ibus.assert_committed("わたし");
    ibus.assert_preedit("");
}

/// スペースで変換し、Enter で確定する
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_convert_and_commit() {
    let ibus = IBusTestHarness::start();

    ibus.type_text("watasi");
    ibus.press("space");
    ibus.assert_preedit("私");
    ibus.assert_committed("");

    ibus.press("Return");
    ibus.assert_committed("私");
    ibus.assert_preedit("");
}

/// 複数の文節からなる文を変換する
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_convert_sentence() {
    let ibus = IBusTestHarness::start();

    ibus.type_text("watasinonamaehanakanodesu");
    ibus.press("space");
    ibus.press("Return");
    ibus.assert_committed("私の名前は中野です");
}

/// スペースをもう一度押すと、次の候補に切り替わる
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_select_next_candidate() {
    let ibus = IBusTestHarness::start();

    ibus.type_text("kisya");
    ibus.press("space");
    ibus.assert_preedit("記者");
    ibus.press("space");
    ibus.assert_preedit("汽車");
    ibus.press("Return");
    ibus.assert_committed("汽車");
}

/// 変換中に次の文字を打つと、選んでいた候補が確定して入力が続く
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_typing_commits_current_candidate() {
    let ibus = IBusTestHarness::start();

    ibus.type_text("watasi");
    ibus.press("space");
    ibus.type_text("no");
    ibus.assert_committed("私");
    ibus.assert_preedit("の");
}

/// 未入力のときの Enter は IME が消費せず、アプリケーションに渡る
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_enter_passes_through_when_empty() {
    let ibus = IBusTestHarness::start();

    assert!(!ibus.send_key("Return"));
    ibus.assert_committed("");
}
