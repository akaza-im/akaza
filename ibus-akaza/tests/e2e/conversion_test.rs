use std::fs;

use ibus_sys::engine::IBUS_INPUT_HINT_PRIVATE;
use serial_test::serial;

use super::ibus_client::{
    IBUS_INPUT_HINT_NONE, IBUS_INPUT_PURPOSE_FREE_FORM, IBUS_INPUT_PURPOSE_PASSWORD,
    IBUS_INPUT_PURPOSE_PIN,
};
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

/// パスワードなどの入力欄では変換せず、キーをアプリケーションに渡す
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_keys_pass_through_in_password_field() {
    let ibus = IBusTestHarness::start();

    for purpose in [IBUS_INPUT_PURPOSE_PASSWORD, IBUS_INPUT_PURPOSE_PIN] {
        ibus.client()
            .set_content_type(purpose, IBUS_INPUT_HINT_NONE);
        for key in ["a", "space", "Return"] {
            assert!(!ibus.send_key(key), "purpose={purpose}, key={key}");
        }
        ibus.assert_preedit("");
        ibus.assert_committed("");
    }

    // ほかの入力欄に戻れば、また変換できる
    ibus.client()
        .set_content_type(IBUS_INPUT_PURPOSE_FREE_FORM, IBUS_INPUT_HINT_NONE);
    ibus.type_text("watasi");
    ibus.press("space");
    ibus.press("Return");
    ibus.assert_committed("私");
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

/// Ctrl+Delete で、選んでいる候補の学習内容を忘れる。忘れたことは起動し直しても変わらない
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_forget_candidate() {
    let ibus = IBusTestHarness::start();
    ibus.type_text("kisya");
    ibus.press("space");
    ibus.press("space");
    ibus.assert_preedit("汽車");
    ibus.press("Return");
    ibus.assert_committed("汽車");
    ibus.client().reset();

    // 学習したので「汽車」が先に出る。忘れると「記者」に戻る
    ibus.type_text("kisya");
    ibus.press("space");
    ibus.assert_preedit("汽車");
    // 最後に書かれるファイルなので、これがあれば学習データはすべて保存されている
    let saved = ibus.data_dir().join("compound_dict.v2.bin");
    wait_for_file(&saved).unwrap();
    fs::remove_file(&saved).unwrap();
    ibus.press_with_ctrl("Delete");
    ibus.assert_preedit("記者");
    wait_for_file(&saved).unwrap();

    let restarted = IBusTestHarness::start_with(|data_dir| {
        for name in [
            "encryption.key",
            "unigram.v2.bin",
            "bigram.v2.bin",
            "skip_bigram.v2.bin",
            "compound_dict.v2.bin",
        ] {
            fs::copy(ibus.data_dir().join(name), data_dir.join(name))?;
        }
        Ok(())
    });
    restarted.type_text("kisya");
    restarted.press("space");
    restarted.assert_preedit("記者");
}

/// アプリケーションが「学習しないで」と伝えてきた入力欄では、変換しても学習しない
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_private_field_does_not_learn() {
    let ibus = IBusTestHarness::start();
    let commit_second_candidate = || {
        ibus.type_text("kisya");
        ibus.press("space");
        ibus.assert_preedit("記者");
        ibus.press("space");
        ibus.assert_preedit("汽車");
        ibus.press("Return");
        ibus.assert_preedit("");
    };

    ibus.client()
        .set_content_type(IBUS_INPUT_PURPOSE_FREE_FORM, IBUS_INPUT_HINT_PRIVATE);
    commit_second_candidate();

    // 学習していないので、ほかの入力欄に移っても「記者」が先に出る
    ibus.client()
        .set_content_type(IBUS_INPUT_PURPOSE_FREE_FORM, IBUS_INPUT_HINT_NONE);
    commit_second_candidate();

    // ほかの入力欄で選んだものは学習する
    ibus.client().reset();
    ibus.type_text("kisya");
    ibus.press("space");
    ibus.assert_preedit("汽車");
}

/// 直前に確定した語に続くものとして、候補を選ぶ
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_previous_commit_is_used_as_context() {
    let ibus = IBusTestHarness::start();

    // 文頭では「記者」になる
    ibus.type_text("kisya");
    ibus.press("space");
    ibus.assert_preedit("記者");
    ibus.press("Escape");
    for _ in 0.."kisya".len() {
        ibus.send_key("BackSpace");
    }
    ibus.assert_preedit("");

    // 変換して確定した「の」に続くときは「汽車」になる
    ibus.type_text("watasino");
    ibus.press("space");
    ibus.press("Return");
    ibus.assert_committed("私の");
    ibus.type_text("kisya");
    ibus.press("space");
    ibus.assert_preedit("汽車");
}

/// カーソルの位置が変わったかもしれないときは、直前に確定した語を使わない
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_context_is_forgotten() {
    type Action = fn(&IBusTestHarness);
    let cases: [(&str, Action, &str); 5] = [
        ("何もしない", |_| {}, "汽車"),
        (
            "修飾キーだけを押す",
            |ibus| assert!(!ibus.send_key("Shift_L")),
            "汽車",
        ),
        (
            "アプリケーションに渡るキーを押す",
            |ibus| assert!(!ibus.send_key("Left")),
            "記者",
        ),
        ("フォーカスを移す", |ibus| ibus.client().refocus(), "記者"),
        ("リセットする", |ibus| ibus.client().reset(), "記者"),
    ];
    for (name, action, expected) in cases {
        // 学習の影響を受けないように、毎回起動し直す
        let ibus = IBusTestHarness::start();
        ibus.type_text("no");
        ibus.press("Return");
        ibus.assert_committed("の");
        action(&ibus);
        ibus.type_text("kisya");
        ibus.press("space");
        println!("case: {name}");
        ibus.assert_preedit(expected);
    }
}

/// 設定でオフにすると、直前に確定した語を使わない
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_context_can_be_disabled() {
    let ibus = IBusTestHarness::start_with_config("use_left_context: false\n");
    ibus.type_text("no");
    ibus.press("Return");
    ibus.assert_committed("の");
    ibus.type_text("kisya");
    ibus.press("space");
    ibus.assert_preedit("記者");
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

/// 確定した語句は、起動し直したあとも、読みの途中から選べる
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_prediction_from_saved_phrases() {
    const CONFIG: &str = "use_prediction: true\n";
    let first = IBusTestHarness::start_with_config(CONFIG);
    first.type_text("watasino");
    first.press("space");
    first.press("Return");
    first.assert_committed("私の");
    wait_for_file(&first.data_dir().join("phrase_history.v2.bin")).unwrap();

    let ibus = IBusTestHarness::start_with_config_and(CONFIG, |data_dir| {
        for name in ["encryption.key", "phrase_history.v2.bin"] {
            fs::copy(first.data_dir().join(name), data_dir.join(name))?;
        }
        Ok(())
    });
    ibus.type_text("wata");
    ibus.assert_preedit("わた");
    ibus.press("Tab");
    ibus.assert_preedit("私の");
    ibus.press("Return");
    ibus.assert_committed("私の");
}

/// 予測は既定でオフ。このとき、確定した語句をファイルに残さない
#[test]
#[serial]
#[ignore = "ibus-daemon が必要。--ignored で実行"]
fn test_prediction_is_disabled_by_default() {
    let ibus = IBusTestHarness::start();
    ibus.type_text("watasino");
    ibus.press("space");
    ibus.press("Return");
    ibus.assert_committed("私の");
    // 語句の履歴のあとに書かれるファイルを待つ
    wait_for_file(&ibus.data_dir().join("compound_dict.v2.bin")).unwrap();
    assert!(!ibus.data_dir().join("phrase_history.v2.bin").exists());
    ibus.type_text("wata");
    ibus.assert_preedit("わた");
    ibus.press("space");
    ibus.press("Return");
    ibus.assert_committed("私のわた");
}
