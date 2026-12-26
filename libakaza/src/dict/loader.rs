use std::path::Path;
use std::time::Instant;

use anyhow::Result;
use encoding_rs::{EUC_JP, UTF_8};
use log::{error, info};

use crate::config::{DictConfig, DictEncoding, DictType};
use crate::dict::candidates::{Candidates, CandidatesBuilder};
use crate::dict::skk::read::{SkkDict, read_text};

/// 設定された順に辞書を読み込み、候補を読みごとにまとめて `f` に渡す。
///
/// 候補は辞書のテキストを直接参照するので、返さずに `f` の中だけで使わせる。
pub(crate) fn with_candidates<T>(
    dict_configs: &[DictConfig],
    f: impl FnOnce(&Candidates) -> T,
) -> T {
    // 1 つの辞書の読み込みに失敗しても、ほかの辞書は使えるように、処理は続ける
    let texts: Vec<_> = dict_configs
        .iter()
        .filter_map(|dict| log_error(dict, load_text(dict)).map(|text| (dict, text)))
        .collect();
    let dicts: Vec<SkkDict> = texts
        .iter()
        .filter_map(|(dict, text)| log_error(dict, SkkDict::parse(text)))
        .collect();

    let mut builder = CandidatesBuilder::default();
    for dict in &dicts {
        dict.add_to(&mut builder);
    }
    f(&builder.build())
}

fn log_error<T>(dict: &DictConfig, result: Result<T>) -> Option<T> {
    result
        .inspect_err(|err| error!("Cannot load dictionary: {dict:?}. {err}"))
        .ok()
}

fn load_text(dict: &DictConfig) -> Result<String> {
    let encoding = match &dict.encoding {
        DictEncoding::EucJp => EUC_JP,
        DictEncoding::Utf8 => UTF_8,
    };
    match dict.dict_type {
        DictType::SKK => {
            let start = Instant::now();
            let text = read_text(Path::new(&dict.path), encoding)?;
            info!("Read {dict:?} in {:?}", start.elapsed());
            Ok(text)
        }
    }
}
