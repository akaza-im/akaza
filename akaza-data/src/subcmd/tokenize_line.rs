use std::io::{self, BufRead};

use log::info;

use crate::tokenizer::base::AkazaTokenizer;
use crate::tokenizer::vibrato::VibratoTokenizer;

/// 一行の自然文を `surface/yomi` 形式で出力する。
/// `text` が `Some` の場合は引数の1行を処理し、`None` の場合は stdin から行ごとに処理する。
pub fn tokenize_line(
    system_dict: &str,
    user_dict: Option<String>,
    kana_preferred: bool,
    reading_table: Option<String>,
    text: Option<String>,
) -> anyhow::Result<()> {
    let mut tokenizer = VibratoTokenizer::new(system_dict, user_dict)?;
    if let Some(path) = reading_table {
        tokenizer = tokenizer.with_reading_table(&path)?;
    }

    match text {
        Some(text) => {
            info!("tokenize-line: {}", text);
            let annotated = tokenizer.tokenize(&text, kana_preferred)?;
            println!("{annotated}");
        }
        None => {
            let stdin = io::stdin();
            for line in stdin.lock().lines() {
                let line = line?;
                info!("tokenize-line: {}", line);
                let annotated = tokenizer.tokenize(&line, kana_preferred)?;
                println!("{annotated}");
            }
        }
    }

    Ok(())
}
