//! 辞書キャッシュを子プロセスで作る処理のテスト。
//!
//! 子プロセスはテストバイナリ自身を起動し直したものなので、`main` を自前で持つ（harness = false）。

use std::env;
use std::fs;
use std::path::Path;

use libakaza::config::{DictConfig, DictEncoding, DictType, DictUsage};
use libakaza::dict::cache_process::{self, CacheProcess};
use libakaza::dict::system_dicts::{DictSources, SystemDicts};
use libakaza::kana_kanji::base::KanaKanjiDict;
use libakaza::kana_trie::base::KanaTrie;
use libakaza::lm::base::SystemUnigramLM;
use libakaza::lm::system_unigram_lm::{MarisaSystemUnigramLM, MarisaSystemUnigramLMBuilder};

/// 子プロセスが起動するたびに 1 行追記するファイル
const CHILD_LOG_ENV: &str = "TEST_CHILD_LOG";
/// 設定されていると、子プロセスは何もせずに失敗する
const CHILD_FAIL_ENV: &str = "TEST_CHILD_FAIL";

fn set_env(key: &str, value: impl AsRef<std::ffi::OsStr>) {
    // SAFETY: このテストは 1 スレッドで動く
    unsafe { env::set_var(key, value) };
}

fn write_dict(path: &Path, entry: &str) -> DictConfig {
    fs::write(path, format!(";; okuri-nasi entries.\n{entry}\n")).unwrap();
    DictConfig {
        path: path.to_string_lossy().to_string(),
        encoding: DictEncoding::Utf8,
        dict_type: DictType::SKK,
        usage: DictUsage::Normal,
    }
}

fn main() {
    if env::var_os("AKAZA_DICT_CACHE_PROCESS").is_some() {
        let log = env::var(CHILD_LOG_ENV).unwrap();
        fs::write(&log, fs::read_to_string(&log).unwrap() + "child\n").unwrap();
        if env::var_os(CHILD_FAIL_ENV).is_some() {
            std::process::exit(1);
        }
        cache_process::init();
        unreachable!("init() must exit in the child process");
    }

    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("child.log");
    let children = || fs::read_to_string(&log).unwrap().lines().count();
    fs::write(&log, "").unwrap();
    set_env(CHILD_LOG_ENV, &log);
    set_env("XDG_CACHE_HOME", dir.path().join("cache"));

    let unigram = dir.path().join("unigram.model");
    let unigram = unigram.to_str().unwrap();
    let write_model = |words: &[&str]| {
        let mut builder = MarisaSystemUnigramLMBuilder::default();
        for word in words {
            builder.add(word, 1.0);
        }
        builder.set_total_words(1).set_unique_words(1);
        builder.save(unigram).unwrap();
    };
    write_model(&["凧/たこ"]);

    let load = |normal: &DictConfig, single_term: &DictConfig| {
        SystemDicts::load(&DictSources {
            normal: vec![normal.clone()],
            single_term: vec![single_term.clone()],
            unigram_model: unigram.to_string(),
        })
        .unwrap()
    };

    let tako = write_dict(&dir.path().join("tako"), "たこ /凧/");
    let ika = write_dict(&dir.path().join("ika"), "いか /烏賊/");
    let ebi = write_dict(&dir.path().join("ebi"), "えび /海老/");

    // init() を呼ぶ前は、子プロセスを使わずに作る
    let dicts = load(&tako, &ebi);
    assert_eq!(dicts.normal.get("たこ"), Some(vec!["凧".to_string()]));
    assert_eq!(children(), 0);

    cache_process::init();

    // キャッシュが最新なら、子プロセスは起動しない
    load(&tako, &ebi);
    assert_eq!(children(), 0);

    // キャッシュの中身が壊れていたら、作り直す
    let cache = dir.path().join("cache/akaza/lexicon.cache");
    let mut bytes = fs::read(&cache).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle..].fill(0);
    fs::write(&cache, &bytes).unwrap();
    let dicts = load(&tako, &ebi);
    assert_eq!(dicts.normal.get("たこ"), Some(vec!["凧".to_string()]));
    assert_eq!(children(), 1);
    fs::write(&log, "").unwrap();

    // 設定が変わったら、子プロセスで作り直す
    let dicts = load(&ika, &ebi);
    assert_eq!(dicts.normal.get("いか"), Some(vec!["烏賊".to_string()]));
    assert_eq!(dicts.normal.common_prefix_search("いかだ"), vec!["いか"]);
    assert_eq!(children(), 1);

    let dicts = load(&ika, &tako);
    assert_eq!(dicts.single_term.get("たこ"), Some(vec!["凧".to_string()]));
    assert_eq!(children(), 2);

    // 辞書はそのままでも、モデルが変わったら単語 ID を引き直す。更新日時が古い場合も同じ
    write_model(&["あ/あ", "凧/たこ"]);
    let model_file = fs::File::options().write(true).open(unigram).unwrap();
    model_file.set_modified(std::time::UNIX_EPOCH).unwrap();
    let dicts = load(&ika, &tako);
    assert_eq!(children(), 3);
    let lm = MarisaSystemUnigramLM::load(unigram).unwrap();
    assert_eq!(
        dicts.single_term.get_scored("たこ", &lm)[0].word_id_and_score,
        lm.find("凧/たこ")
    );

    // 待たずに作り始め、終わったらそのまま読み込める
    let sources = DictSources {
        normal: vec![tako.clone()],
        single_term: vec![ebi.clone()],
        unigram_model: unigram.to_string(),
    };
    let wait = |mut process: CacheProcess| {
        loop {
            if let Some(result) = process.try_wait().transpose() {
                break result;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    let process = SystemDicts::start_cache_build(&sources).unwrap();
    wait(process.expect("cache is stale")).unwrap();
    assert_eq!(children(), 4);
    assert!(SystemDicts::start_cache_build(&sources).unwrap().is_none());
    let dicts = load(&tako, &ebi);
    assert_eq!(dicts.normal.get("たこ"), Some(vec!["凧".to_string()]));
    assert_eq!(children(), 4);

    // 子プロセスが失敗したら、待っている側に伝わる
    set_env(CHILD_FAIL_ENV, "1");
    let sources = DictSources {
        normal: vec![ebi.clone()],
        ..sources
    };
    let process = SystemDicts::start_cache_build(&sources).unwrap();
    assert!(wait(process.expect("cache is stale")).is_err());
    assert_eq!(children(), 5);

    // load() は、子プロセスが失敗したらこのプロセス内で作る
    let dicts = load(&ebi, &tako);
    assert_eq!(dicts.normal.get("えび"), Some(vec!["海老".to_string()]));
    assert_eq!(children(), 6);
    println!("dict_cache_process: ok");
}
