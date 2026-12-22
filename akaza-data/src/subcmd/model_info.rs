use std::fs::File;
use std::io::{BufRead, BufReader};

use anyhow::Result;
use rsmarisa::Trie;

use libakaza::lm::model_metadata::read_metadata_from_trie;
use libakaza::lm::ngram_table::NgramTable;

/// モデルファイルのメタデータを表示する。
/// n-gram テーブル形式 (bigram / skip-bigram)、marisa-trie 形式 (unigram)、テキスト形式 (SKK-JISYO.*) に対応。
pub fn model_info(path: &str) -> Result<()> {
    println!("File: {}", path);

    if NgramTable::is_ngram_table(path)? {
        let table = NgramTable::open(path)?;
        println!("Type: ngram-table");
        println!("Entries: {}", table.len());
        print!("{}", table.metadata());
        return Ok(());
    }

    // marisa-trie として読み込みを試みる
    let mut trie = Trie::new();
    if trie.load(path).is_ok() {
        println!("Type: marisa-trie");
        println!("Keys: {}", trie.num_keys());
        let metadata = read_metadata_from_trie(&trie);
        print!("{}", metadata);
        return Ok(());
    }

    // テキストファイル（SKK辞書）として読み込み
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    println!("Type: skk-dict");

    let mut found = false;
    for line in reader.lines() {
        let line = line?;
        if !line.starts_with(";;") {
            break;
        }
        let comment = line.trim_start_matches(";;").trim();
        if let Some((key, value)) = comment.split_once(": ") {
            match key {
                "AKAZA_DATA_VERSION" | "BUILD_TIMESTAMP" => {
                    println!("{key}: {value}");
                    found = true;
                }
                _ => {}
            }
        }
    }

    if !found {
        println!("AKAZA_DATA_VERSION: (not set)");
        println!("BUILD_TIMESTAMP: (not set)");
    }

    Ok(())
}
