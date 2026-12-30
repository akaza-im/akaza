use std::fs;
use std::path::Path;

use anyhow::bail;
use log::{error, info};
use rayon::prelude::*;
use walkdir::WalkDir;

use crate::corpus_reader::aozora_bunko::AozoraBunkoProcessor;
use crate::corpus_reader::base::{CorpusReader, write_success_file};
use crate::corpus_reader::wikipedia_extracted::ExtractedWikipediaProcessor;
use crate::tokenizer::base::AkazaTokenizer;
use crate::tokenizer::vibrato::VibratoTokenizer;

pub fn tokenize(
    reader: String,
    system_dict: String,
    user_dict: Option<String>,
    kana_preferred: bool,
    reading_table: Option<String>,
    src_dir: &str,
    dst_dir: &str,
) -> anyhow::Result<()> {
    info!("tokenize: {} => {}", src_dir, dst_dir);

    let mut tokenizer = VibratoTokenizer::new(system_dict.as_str(), user_dict)?;
    if let Some(path) = reading_table {
        tokenizer = tokenizer.with_reading_table(&path)?;
    }
    let file_list = get_file_list(Path::new(src_dir), Path::new(dst_dir))?;

    let errors: Vec<(String, anyhow::Error)> = match reader.as_str() {
        "jawiki" => {
            let processor = ExtractedWikipediaProcessor::new()?;
            file_list
                .par_iter()
                .map(|(src, dst)| {
                    info!("GOT: {:?} {:?}", src, dst);
                    let result = processor.process_file(
                        Path::new(src),
                        Path::new(dst),
                        &mut (|f| tokenizer.tokenize(f, kana_preferred)),
                    );
                    (src.clone(), result)
                })
                .collect::<Vec<_>>()
                .into_iter()
                .filter_map(|(src, result)| match result {
                    Ok(()) => None,
                    Err(e) => {
                        error!("Failed to tokenize {}: {:#}", src, e);
                        Some((src, e))
                    }
                })
                .collect()
        }
        "aozora_bunko" => {
            let processor = AozoraBunkoProcessor::new()?;
            file_list
                .par_iter()
                .map(|(src, dst)| {
                    info!("GOT: {:?} {:?}", src, dst);
                    let result = processor.process_file(
                        Path::new(src),
                        Path::new(dst),
                        &mut (|f| tokenizer.tokenize(f, kana_preferred)),
                    );
                    (src.clone(), result)
                })
                .collect::<Vec<_>>()
                .into_iter()
                .filter_map(|(src, result)| match result {
                    Ok(()) => None,
                    Err(e) => {
                        error!("Failed to tokenize {}: {:#}", src, e);
                        Some((src, e))
                    }
                })
                .collect()
        }
        _ => bail!("Unknown reader :{}", reader),
    };

    if !errors.is_empty() {
        let file_list: Vec<&str> = errors.iter().map(|(src, _)| src.as_str()).collect();
        bail!(
            "{} file(s) failed to tokenize: {}",
            errors.len(),
            file_list.join(", ")
        );
    }

    write_success_file(Path::new(dst_dir))?;

    Ok(())
}

fn get_file_list(src_dir: &Path, dst_dir: &Path) -> anyhow::Result<Vec<(String, String)>> {
    let mut result: Vec<(String, String)> = Vec::new();

    for src_file in WalkDir::new(src_dir)
        .into_iter()
        .filter_map(|file| file.ok())
        .filter(|file| file.metadata().unwrap().is_file())
    {
        let src_path = src_file.path();
        let dirname = src_path.parent().unwrap().file_name().unwrap();
        fs::create_dir_all(dst_dir.join(dirname))?;
        let output_file = dst_dir.join(dirname).join(src_path.file_name().unwrap());

        result.push((
            src_file.path().to_string_lossy().to_string(),
            output_file.as_path().to_string_lossy().to_string(),
        ));
    }
    Ok(result)
}
