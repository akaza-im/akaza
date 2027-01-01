use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

use anyhow::{Context, ensure};
use serde::Deserialize;

use libakaza::corpus::read_corpus_file;
use libakaza::lm::char_ngram::arpa::Arpa;
use libakaza::lm::char_ngram::normalize;
use libakaza::lm::char_ngram::table::{CharNgram, Options, build};

use crate::char_ngram_estimate::estimate;
use crate::char_ngram_text::{Excluded, write_corpus_text};
use crate::utils::get_file_list;

pub struct CharNgramTextOptions<'a> {
    pub src_dir: &'a str,
    pub dst: &'a str,
    pub max_documents: usize,
    pub exclude_anthy: &'a [String],
    pub exclude_training: &'a [String],
    pub exclude_ajimee: Option<&'a str>,
}

/// AJIMEE-Bench の 1 問のうち、学習データから除く文
#[derive(Deserialize)]
struct AjimeeItem {
    context_text: String,
    expected_output: Vec<String>,
}

pub fn char_ngram_text(options: CharNgramTextOptions) -> anyhow::Result<()> {
    let mut excluded = Excluded::default();
    for path in options.exclude_anthy {
        let src = std::fs::read_to_string(path).with_context(|| path.clone())?;
        for line in src.lines().filter(|l| !l.starts_with('#')) {
            // |よみ|よみ| |表記|表記|
            if let Some((_, surface)) = line.split_once(' ') {
                excluded.add(&surface.replace('|', ""));
            }
        }
    }
    for path in options.exclude_training {
        for sentence in read_corpus_file(Path::new(path)).with_context(|| path.clone())? {
            excluded.add(&sentence.surface());
        }
    }
    if let Some(path) = options.exclude_ajimee {
        let file = File::open(path).with_context(|| path.to_string())?;
        let items: Vec<AjimeeItem> = serde_json::from_reader(BufReader::new(file))?;
        for item in items {
            excluded.add(&item.context_text);
            item.expected_output.iter().for_each(|s| excluded.add(s));
        }
    }

    // 並び順はファイルシステムによって違うので、名前の順にする
    let mut files = get_file_list(Path::new(options.src_dir))?;
    files.retain(|f| {
        f.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("wiki_"))
    });
    files.sort();
    ensure!(
        !files.is_empty(),
        "{} に wiki_* がありません",
        options.src_dir
    );

    let mut out = BufWriter::new(File::create(options.dst)?);
    let summary = write_corpus_text(&files, options.max_documents, &excluded, &mut out)?;
    out.flush()?;
    println!(
        "{} 文書、{} 行、{} 文字。評価データと重なる {} 行を除いた",
        summary.documents, summary.lines, summary.chars, summary.excluded_lines
    );
    Ok(())
}

pub fn make_char_ngram(
    src: &str,
    dst: &str,
    prob_bits: u32,
    backoff_bits: u32,
) -> anyhow::Result<()> {
    let file = File::open(src).with_context(|| src.to_string())?;
    let arpa = Arpa::read(BufReader::with_capacity(1 << 20, file))?;
    let data = build(
        &arpa,
        &Options {
            prob_bits,
            backoff_bits,
        },
    )?;
    let counts = CharNgram::open(&data)?.counts();
    std::fs::write(dst, &data)?;
    println!(
        "{dst}: {} バイト、長さごとの n-gram の数 {counts:?}",
        data.len()
    );
    Ok(())
}

pub fn estimate_char_ngram(src: &str, dst: &str, prune: &[u32]) -> anyhow::Result<()> {
    let file = File::open(src).with_context(|| src.to_string())?;
    let out = BufWriter::new(File::create(dst).with_context(|| dst.to_string())?);
    estimate(BufReader::new(file), out, prune)
}

pub fn char_ngram_score(model: &str) -> anyhow::Result<()> {
    let table = CharNgram::open(std::fs::read(model).with_context(|| model.to_string())?)?;
    let mut out = BufWriter::new(std::io::stdout().lock());
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let mut state = table.begin();
        let (mut total, mut unknown) = (0.0, 0);
        for c in normalize(&line).chars() {
            let id = table.char_id(c);
            let prob = table.step(&mut state, id);
            match id {
                Some(_) => total += prob as f64,
                None => unknown += 1,
            }
        }
        writeln!(
            out,
            "{total:.4}\t{unknown}\t{:.4}\t{line}",
            table.end(&state)
        )?;
    }
    out.flush()?;
    Ok(())
}
