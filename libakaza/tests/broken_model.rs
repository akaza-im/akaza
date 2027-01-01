//! 中身が壊れたモデルで、変換エンジンが落ちないことを確かめる。
//!
//! 読み込みがエラーになるか、変換の結果が変わるだけで済めばよい。

use std::path::Path;

use libakaza::config::EngineConfig;
use libakaza::engine::base::HenkanEngine;
use libakaza::engine::bigram_word_viterbi_engine::BigramWordViterbiEngineBuilder;
use libakaza::graph::reranking::ReRankingWeights;
use libakaza::lm::char_ngram::arpa::Arpa;
use libakaza::lm::char_ngram::table::{Options, build};
use libakaza::lm::system_bigram::MarisaSystemBigramLMBuilder;
use libakaza::lm::system_skip_bigram::MarisaSystemSkipBigramLMBuilder;
use libakaza::lm::system_unigram_lm::MarisaSystemUnigramLMBuilder;

const ARPA: &str = "\\data\\
ngram 1=8
ngram 2=4

\\1-grams:
-3\t<unk>\t0
-9\t<s>\t-0.5
-1\t</s>\t0
-1\t記\t-0.25
-2\t汽\t0
-1\t者\t0
-1\t車\t-0.5
-1\tの\t0

\\2-grams:
-0.5\t記 者
-0.5\t汽 車
-0.25\tの 記
-0.75\t車 </s>

\\end\\
";

fn write_model(dir: &Path) -> anyhow::Result<()> {
    let path = |name: &str| dir.join(name).to_str().unwrap().to_string();

    let mut unigram = MarisaSystemUnigramLMBuilder::default();
    let words = [
        "の/の",
        "汽車/きしゃ",
        "記者/きしゃ",
        "新聞/しんぶん",
        "__BOS__/__BOS__",
    ];
    for (i, word) in words.iter().enumerate() {
        unigram.add(word, 1.0 + i as f32);
    }
    unigram.set_total_words(1000).set_unique_words(5);
    unigram.save(&path("unigram.model"))?;

    let mut bigram = MarisaSystemBigramLMBuilder::default();
    bigram.set_default_edge_cost(5.0);
    let mut skip_bigram = MarisaSystemSkipBigramLMBuilder::default();
    skip_bigram.set_default_skip_cost(5.0);
    for (id1, id2) in [(0, 1), (0, 2), (1, 3), (3, 0), (4, 2), (2, 0)] {
        bigram.add(id1, id2, 0.5 * (id1 + id2) as f32);
        skip_bigram.add(id1, id2, 0.25 * (id1 + id2) as f32);
    }
    bigram.save(&path("bigram.model"))?;
    skip_bigram.save(&path("skip_bigram.model"))?;

    let options = Options {
        prob_bits: 3,
        backoff_bits: 2,
    };
    let table = build(&Arpa::read(ARPA.as_bytes())?, &options)?;
    std::fs::write(path("char_ngram.model"), table)?;
    std::fs::write(
        path("corpus_pairs.model"),
        "の/の\t汽車/きしゃ\n汽車/きしゃ\t__EOS__/__EOS__\n",
    )?;
    std::fs::write(
        path("SKK-JISYO.akaza"),
        ";; okuri-nasi entries.\nきしゃ /汽車/記者/\nしんぶん /新聞/\nの /の/野/\n",
    )?;
    Ok(())
}

/// 変換する。`Err` は、読み込めずにエラーになったとき
fn convert(model: &Path) -> anyhow::Result<String> {
    let engine = BigramWordViterbiEngineBuilder::new(EngineConfig {
        dicts: vec![],
        dict_cache: false,
        model: model.to_str().unwrap().to_string(),
        reranking_weights: ReRankingWeights::default(),
        convert_k: 5,
    })
    .build()?;
    let clauses = engine.convert("しんぶんのきしゃ1にち", None)?;
    Ok(clauses.iter().map(|it| it[0].surface.as_str()).collect())
}

fn check(name: &str) {
    let dir = tempfile::tempdir().unwrap();
    write_model(dir.path()).unwrap();
    assert!(convert(dir.path()).unwrap().starts_with("新聞"));

    let path = dir.path().join(name);
    let good = std::fs::read(&path).unwrap();
    // ファイルごとに 300 か所くらいを書き換える
    for i in (0..good.len()).step_by((good.len() / 300).max(1)) {
        let mut bytes = good.clone();
        bytes[i] ^= [0x01, 0x80, 0xff][i % 3];
        std::fs::write(&path, &bytes).unwrap();
        let _ = convert(dir.path());
        bytes[i..].fill(0);
        std::fs::write(&path, &bytes).unwrap();
        let _ = convert(dir.path());
        std::fs::write(&path, &good[..i]).unwrap();
        let _ = convert(dir.path());
    }
}

#[test]
fn broken_unigram() {
    check("unigram.model");
}

#[test]
fn broken_bigram() {
    check("bigram.model");
}

#[test]
fn broken_skip_bigram() {
    check("skip_bigram.model");
}

#[test]
fn broken_char_ngram() {
    check("char_ngram.model");
}

#[test]
fn broken_corpus_pairs() {
    check("corpus_pairs.model");
}

#[test]
fn broken_dict() {
    check("SKK-JISYO.akaza");
}
