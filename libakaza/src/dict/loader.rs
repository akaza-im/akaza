use std::collections::HashMap;
use std::path::Path;
use std::time::SystemTime;

use anyhow::Result;
use encoding_rs::{EUC_JP, UTF_8};
use log::{error, info};

use crate::config::{DictConfig, DictEncoding, DictType};
use crate::dict::merge_dict::merge_dict;
use crate::dict::skk::read::read_skkdict;

pub fn load_dicts(dict_configs: &[DictConfig]) -> Result<HashMap<String, Vec<String>>> {
    let mut dicts: Vec<HashMap<String, Vec<String>>> = Vec::new();
    for dict_config in dict_configs {
        match load_dict(dict_config) {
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
