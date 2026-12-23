use std::fs;

use serial_test::serial;

use super::test_harness::{IBusTestHarness, wait_for_file};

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

/// サジェストの候補が出ていても、ひらがなのまま確定したら、その候補は学習しない
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_committing_hiragana_does_not_learn_suggestion() {
    let ibus = IBusTestHarness::start();

    // サジェストの第 1 候補は「記者」
    for _ in 0..3 {
        ibus.type_text("kisya");
        ibus.press("Return");
    }
    ibus.assert_committed("きしゃきしゃきしゃ");

    // 「汽車」を 1 回選べば、次からは「汽車」が先に出る。
    // 「記者」が 3 回学習されていると、「記者」のままになる
    ibus.type_text("kisya");
    ibus.press("space");
    ibus.press("space");
    ibus.assert_preedit("汽車");
    ibus.press("Return");
    ibus.assert_committed("きしゃきしゃきしゃ汽車");
    ibus.type_text("kisya");
    ibus.press("space");
    ibus.assert_preedit("汽車");
}

/// IBus メニューの「ユーザー辞書」で SKK-JISYO.user に登録した単語は、
/// 学習データが保存されたあとも変換できる
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_default_user_dict_with_learned_data() {
    // 変換を確定して、学習データを保存させる
    let first = IBusTestHarness::start();
    first.type_text("watasi");
    first.press("space");
    first.press("Return");
    first.assert_committed("私");
    wait_for_file(&first.data_dir().join("compound_dict.v2.bin")).unwrap();

    // その学習データを引き継ぎ、単語を登録した状態で起動し直す
    let ibus = IBusTestHarness::start_with(|data_dir| {
        for name in ["encryption.key", "compound_dict.v2.bin"] {
            fs::copy(first.data_dir().join(name), data_dir.join(name))?;
        }
        fs::write(
            data_dir.join("SKK-JISYO.user"),
            ";; okuri-ari entries.\n;; okuri-nasi entries.\nあかざ /藜/\n",
        )?;
        Ok(())
    });
    ibus.type_text("akaza");
    ibus.press("space");
    ibus.assert_preedit("藜");
    ibus.press("Return");
    ibus.assert_committed("藜");
}
