//! 辞書キャッシュを専用の実行ファイルで作る処理のテスト。
//!
//! 専用の実行ファイルにはテストバイナリへのシンボリックリンクを使うので、`main` を自前で持つ（harness = false）。

use std::env;
use std::fs;
use std::path::Path;

use libakaza::config::{DictConfig, DictEncoding, DictType, DictUsage};
use libakaza::dict::cache_process;
use libakaza::dict::system_dicts::{DictSources, SystemDicts};
use libakaza::kana_kanji::base::KanaKanjiDict;
use libakaza::lm::system_unigram_lm::MarisaSystemUnigramLMBuilder;

/// 子プロセスが、自分の起動のされ方を書き込むファイル
const CHILD_LOG_ENV: &str = "TEST_CHILD_LOG";

fn main() {
    if env::var_os("AKAZA_DICT_CACHE_PROCESS").is_some() {
        let args: Vec<String> = env::args().collect();
        fs::write(env::var(CHILD_LOG_ENV).unwrap(), args.join(" ")).unwrap();
        cache_process::init();
        unreachable!("init() must exit in the child process");
    }

    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("child.log");
    // SAFETY: このテストは 1 スレッドで動く
    unsafe {
        env::set_var(CHILD_LOG_ENV, &log);
        env::set_var("XDG_CACHE_HOME", dir.path().join("cache"));
    }

    let unigram = dir.path().join("unigram.model");
    let mut builder = MarisaSystemUnigramLMBuilder::default();
    builder.add("凧/たこ", 1.0);
    builder.set_total_words(1).set_unique_words(1);
    builder.save(unigram.to_str().unwrap()).unwrap();

    let write_dict = |path: &Path, entry: &str| {
        fs::write(path, format!(";; okuri-nasi entries.\n{entry}\n")).unwrap();
        DictSources {
            normal: vec![DictConfig {
                path: path.to_string_lossy().to_string(),
                encoding: DictEncoding::Utf8,
                dict_type: DictType::SKK,
                usage: DictUsage::Normal,
            }],
            single_term: vec![],
            unigram_model: unigram.to_string_lossy().to_string(),
        }
    };
    let tako = write_dict(&dir.path().join("tako"), "たこ /凧/");
    let ika = write_dict(&dir.path().join("ika"), "いか /烏賊/");

    let helper = dir.path().join("helper");
    std::os::unix::fs::symlink(env::current_exe().unwrap(), &helper).unwrap();
    cache_process::init_with_helper(helper.clone());

    // 自分自身ではなく、専用の実行ファイルを引数なしで起動する
    let dicts = SystemDicts::load(&tako).unwrap();
    assert_eq!(dicts.normal.get("たこ"), Some(vec!["凧".to_string()]));
    assert_eq!(fs::read_to_string(&log).unwrap(), helper.to_str().unwrap());

    // 起動できなければ、このプロセス内で作る
    fs::remove_file(&helper).unwrap();
    fs::remove_file(&log).unwrap();
    let dicts = SystemDicts::load(&ika).unwrap();
    assert_eq!(dicts.normal.get("いか"), Some(vec!["烏賊".to_string()]));
    assert!(!log.exists());
    println!("dict_cache_helper: ok");
}
