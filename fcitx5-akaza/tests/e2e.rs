//! 本物の fcitx5 を起動して、キー入力から確定文字列までを確かめる。
//!
//! 先にアドオンをビルドして、一時的な場所に入れておく。手順は README.md を参照。
//! 環境変数 `FCITX5_AKAZA_PREFIX` にその場所を渡す。dbus モジュールを使える Python が
//! `python3` でなければ、`PYTHON` で指定する。

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

use libakaza::lm::base::SystemUnigramLM;
use libakaza::lm::system_bigram::MarisaSystemBigramLMBuilder;
use libakaza::lm::system_unigram_lm::MarisaSystemUnigramLMBuilder;

#[test]
#[ignore = "fcitx5 が必要。--ignored で実行"]
fn test_fcitx5() {
    let prefix = std::env::var("FCITX5_AKAZA_PREFIX").expect("FCITX5_AKAZA_PREFIX is not set");
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let data = dir.join("data/akaza");
    install_data(&data);
    fs::create_dir(dir.join("runtime")).unwrap();
    fs::create_dir_all(dir.join("config/akaza")).unwrap();
    fs::write(
        dir.join("config/akaza/config.yml"),
        "use_left_context: true\n",
    )
    .unwrap();

    // 普段の設定や、動いている fcitx5 に触らないように、専用の D-Bus とディレクトリを使う
    let status = Command::new("dbus-run-session")
        .arg("--")
        .arg(std::env::var("PYTHON").unwrap_or("python3".to_string()))
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/client.py"))
        .arg(prefix)
        .env("HOME", dir)
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("XDG_RUNTIME_DIR", dir.join("runtime"))
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .status()
        .unwrap();
    assert!(status.success());

    // 学習データは、fcitx5 が終わるときに保存される
    let saved = fs::read_dir(&data)
        .unwrap()
        .filter(|it| {
            let name = it.as_ref().unwrap().file_name();
            name.to_string_lossy().starts_with("unigram.")
        })
        .count();
    assert!(saved > 0, "学習データが保存されていません");
}

/// ローマ字表とキーマップはリポジトリのものを使い、辞書とモデルは小さいものを作る
fn install_data(akaza_dir: &Path) {
    let model_dir = akaza_dir.join("model/default");
    fs::create_dir_all(&model_dir).unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for name in ["romkan", "keymap"] {
        symlink(
            repo.join(name).canonicalize().unwrap(),
            akaza_dir.join(name),
        )
        .unwrap();
    }

    let path = |name: &str| model_dir.join(name).to_string_lossy().into_owned();
    fs::write(
        path("SKK-JISYO.akaza"),
        ";; okuri-ari entries.\n;; okuri-nasi entries.\nきしゃ /記者/汽車/\nの /の/\n",
    )
    .unwrap();
    let mut unigram = MarisaSystemUnigramLMBuilder::default();
    unigram.add("記者/きしゃ", 1.0);
    unigram.add("汽車/きしゃ", 1.2);
    unigram.add("の/の", 0.5);
    unigram.set_total_words(1000).set_unique_words(100);
    unigram.save(&path("unigram.model")).unwrap();

    // 「の」に続くときだけ「汽車」が先に出る
    let ids = unigram.build().unwrap().as_hash_map();
    let mut bigram = MarisaSystemBigramLMBuilder::default();
    bigram.set_default_edge_cost(1.0);
    bigram.add(ids["の/の"].0, ids["汽車/きしゃ"].0, 0.1);
    bigram.save(&path("bigram.model")).unwrap();
}
