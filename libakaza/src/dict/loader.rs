use std::collections::HashMap;
use std::path::Path;
use std::thread;
use std::time::SystemTime;

use anyhow::Result;
use encoding_rs::{EUC_JP, UTF_8};
use log::{error, info};

use crate::config::{DictConfig, DictEncoding, DictType};
use crate::dict::merge_dict::merge_dict;
use crate::dict::skk::read::read_skkdict;

pub fn load_dicts(dict_configs: &[DictConfig]) -> Result<HashMap<String, Vec<String>>> {
    let mut dicts: Vec<HashMap<String, Vec<String>>> = Vec::new();
    // 辞書ごとに別のスレッドで読む。優先順位は変わらないように、結果は設定の順に並べる
    let loaded: Vec<_> = thread::scope(|scope| {
        let threads: Vec<_> = dict_configs
            .iter()
            .map(|dict_config| scope.spawn(move || load_dict(dict_config)))
            .collect();
        threads.into_iter().map(|it| it.join().unwrap()).collect()
    });
    for (dict_config, loaded) in dict_configs.iter().zip(loaded) {
        match loaded {
            Ok(dict) => {
                dicts.push(dict);
            }
            Err(err) => {
                error!("Cannot load dictionary: {:?}. {}", dict_config, err);
                // 一顧の辞書の読み込みに失敗しても、他の辞書は読み込むべきなので
                // 処理は続行する
            }
        }
    }
    Ok(merge_dict(dicts))
}

pub fn load_dict(dict: &DictConfig) -> Result<HashMap<String, Vec<String>>> {
    info!(
        "Loading dictionary: {} {:?} {}",
        dict.path, dict.encoding, dict.dict_type
    );
    let encoding = match &dict.encoding {
        DictEncoding::EucJp => EUC_JP,
        DictEncoding::Utf8 => UTF_8,
    };

    match dict.dict_type {
        DictType::SKK => {
            let t1 = SystemTime::now();
            let merged = read_skkdict(Path::new(dict.path.as_str()), encoding)?;
            let t2 = SystemTime::now();
            info!(
                "Loaded {}: {} entries in {} msec",
                dict.path,
                merged.len(),
                t2.duration_since(t1).unwrap().as_millis()
            );
            Ok(merged)
        }
    }
}
