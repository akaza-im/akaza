use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use std::time::SystemTime;

use anyhow::Context;
use anyhow::Result;
use encoding_rs::{EUC_JP, UTF_8};
use log::{debug, error, info};

use crate::config::{DictConfig, DictEncoding, DictType};
use crate::dict::merge_dict::merge_dict;
use crate::dict::skk::read::read_skkdict;
use crate::kana_kanji::marisa_kana_kanji_dict::MarisaKanaKanjiDict;

fn try_get_mtime(path: &str) -> Result<u128> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    let mtime = metadata.modified()?;
    let t = mtime.duration_since(SystemTime::UNIX_EPOCH)?;
    Ok(t.as_millis())
}

/// `~/.cache/akaza/<cache_name>` を返す。キャッシュディレクトリがなければ作る。
pub(crate) fn cache_path(cache_name: &str) -> Result<String> {
    let base_dirs = crate::xdg_dirs::BaseDirectories::with_prefix("akaza")
        .with_context(|| "xdg directory with 'akaza' prefix")?;
    base_dirs.create_cache_directory("")?;
    Ok(base_dirs
        .get_cache_file(cache_name)
        .to_string_lossy()
        .to_string())
}

/// 辞書の設定をシリアライズする。キャッシュを作ったときの設定と同じかどうかの判定に使う。
fn serialize_configs(dict_configs: &[DictConfig]) -> Result<String> {
    Ok(serde_saphyr::to_string(&dict_configs)?)
}

/// キャッシュが最新なら読み込む。辞書ファイルか設定が変わっていれば `None`
pub(crate) fn open_fresh_cache(
    dict_configs: &[DictConfig],
    cache_name: &str,
) -> Result<Option<MarisaKanaKanjiDict>> {
    let cache_path = cache_path(cache_name)?;
    let max_dict_mtime = dict_configs
        .iter()
        .map(|it| try_get_mtime(&it.path).unwrap_or(0_u128))
        .max()
        .unwrap_or(0_u128);
    let cache_mtime = try_get_mtime(&cache_path).unwrap_or(0_u128);
    if cache_mtime < max_dict_mtime {
        return Ok(None);
    }

    let dict = match MarisaKanaKanjiDict::load(&cache_path) {
        Ok(dict) => dict,
        Err(err) => {
            info!("Cannot load {:?}: {:?}", cache_path, err);
            return Ok(None);
        }
    };
    let dict_serialized = dict.cache_serialized();
    let config_serialized = serialize_configs(dict_configs)?;
    if dict_serialized != config_serialized {
        info!(
            "DictConfig was modified...: {:?}!={:?}",
            dict_serialized, config_serialized
        );
        return Ok(None);
    }
    debug!("Cache is fresh! {:?} => {}", dict_configs, cache_path);
    Ok(Some(dict))
}

/// - `dict_configs`: 辞書の読み込み設定
/// - `cache_name`: キャッシュファイル名。 `~/.cache/akaza/kana_kanji_cache.marisa` とかにでる。
pub fn load_dicts_with_cache(
    dict_configs: &[DictConfig],
    cache_name: &str,
) -> Result<MarisaKanaKanjiDict> {
    if let Some(dict) = open_fresh_cache(dict_configs, cache_name)? {
        return Ok(dict);
    }

    let cache_path = cache_path(cache_name)?;
    info!("Cache is not fresh! {:?} => {}", dict_configs, cache_path);
    let dicts = load_dicts(dict_configs)?;
    MarisaKanaKanjiDict::build_with_cache(dicts, &cache_path, &serialize_configs(dict_configs)?)
}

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

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};
    use std::{env, thread, time};

    use crate::config::DictUsage;
    use anyhow::Result;
    use log::LevelFilter;
    use tempfile::{NamedTempFile, tempdir};

    use super::*;

    struct EnvVarGuard {
        key: &'static str,
        prev: Option<String>,
    }

    impl EnvVarGuard {
        fn set(key: &'static str, value: &std::path::Path) -> Self {
            let prev = env::var(key).ok();
            // SAFETY: テスト専用。env_lock() で環境変数を触るテスト同士を直列化している。
            unsafe { env::set_var(key, value) };
            Self { key, prev }
        }
    }

    impl Drop for EnvVarGuard {
        fn drop(&mut self) {
            if let Some(value) = &self.prev {
                // SAFETY: テスト専用。env_lock() で環境変数を触るテスト同士を直列化している。
                unsafe { env::set_var(self.key, value) };
            } else {
                // SAFETY: テスト専用。env_lock() で環境変数を触るテスト同士を直列化している。
                unsafe { env::remove_var(self.key) };
            }
        }
    }

    fn env_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    #[test]
    fn test_load_dict_ex() -> Result<()> {
        let _lock = env_lock().lock().unwrap();
        let _ = env_logger::builder()
            .filter_level(LevelFilter::Info)
            .is_test(true)
            .try_init();

        let dictfile = NamedTempFile::new().unwrap();

        let cachedir = tempdir()?;
        info!("tmpdir: {}", cachedir.path().to_str().unwrap());
        let _env_guard = EnvVarGuard::set("XDG_CACHE_HOME", cachedir.path());

        {
            let mut fp = File::create(dictfile.path())?;
            fp.write_all(
                ";; okuri-ari entries.\n\
            ;; okuri-nasi entries.\n\
            たこ /凧/\n"
                    .as_bytes(),
            )?;
        }

        let loaded = load_dicts_with_cache(
            &[DictConfig {
                path: dictfile.path().to_str().unwrap().to_string(),
                encoding: DictEncoding::Utf8,
                dict_type: DictType::SKK,
                usage: DictUsage::Normal,
            }],
            "test",
        )?;
        assert_eq!(loaded.yomis(), vec!["たこ"]);

        // timestamp がずれるように 10msec 休む
        thread::sleep(time::Duration::from_millis(10));

        {
            let mut fp = File::create(dictfile.path())?;
            fp.write_all(
                ";; okuri-ari entries.\n\
            ;; okuri-nasi entries.\n\
            たこ /凧/\n\
            いか /烏賊/\n"
                    .as_bytes(),
            )?;
        }

        // ファイルを書き直したら、キャッシュも読みなおしてほしい。
        let loaded = load_dicts_with_cache(
            &[DictConfig {
                path: dictfile.path().to_str().unwrap().to_string(),
                encoding: DictEncoding::Utf8,
                dict_type: DictType::SKK,
                usage: DictUsage::Normal,
            }],
            "test",
        )?;
        assert_eq!(
            loaded
                .yomis()
                .iter()
                .map(|s| s.to_string())
                .collect::<HashSet<_>>(),
            HashSet::from(["いか".to_string(), "たこ".to_string()])
        );

        let loaded = load_dicts_with_cache(
            &[DictConfig {
                path: dictfile.path().to_str().unwrap().to_string(),
                encoding: DictEncoding::Utf8,
                dict_type: DictType::SKK,
                usage: DictUsage::Normal,
            }],
            "test",
        )?;
        assert_eq!(
            loaded
                .yomis()
                .iter()
                .map(|s| s.to_string())
                .collect::<HashSet<_>>(),
            HashSet::from(["いか".to_string(), "たこ".to_string()])
        );

        Ok(())
    }

    /// 設定ファイルが書き換えられたら読み直す。
    /// 書き換えられたら読み直す。
    #[test]
    fn test_if_config_was_changed() -> Result<()> {
        let _lock = env_lock().lock().unwrap();
        let _ = env_logger::builder()
            .filter_level(LevelFilter::Info)
            .is_test(true)
            .try_init();

        let dict1 = NamedTempFile::new().unwrap();
        let dict2 = NamedTempFile::new().unwrap();

        let cachedir = tempdir()?;
        info!("tmpdir: {}", cachedir.path().to_str().unwrap());
        let _env_guard = EnvVarGuard::set("XDG_CACHE_HOME", cachedir.path());

        {
            let mut fp = File::create(dict1.path())?;
            fp.write_all(
                ";; okuri-ari entries.\n\
            ;; okuri-nasi entries.\n\
            たこ /凧/\n"
                    .as_bytes(),
            )?;
        }

        {
            let mut fp = File::create(dict2.path())?;
            fp.write_all(
                ";; okuri-ari entries.\n\
            ;; okuri-nasi entries.\n\
            えび /海老/\n"
                    .as_bytes(),
            )?;
        }

        // dict1 のみを読んでみる。
        let loaded = load_dicts_with_cache(
            &[DictConfig {
                path: dict1.path().to_str().unwrap().to_string(),
                encoding: DictEncoding::Utf8,
                dict_type: DictType::SKK,
                usage: DictUsage::Normal,
            }],
            "test",
        )?;
        assert_eq!(loaded.yomis(), vec!["たこ"]);

        // dict2 も指定するパターン。
        let loaded = load_dicts_with_cache(
            &[
                DictConfig {
                    path: dict1.path().to_str().unwrap().to_string(),
                    encoding: DictEncoding::Utf8,
                    dict_type: DictType::SKK,
                    usage: DictUsage::Normal,
                },
                DictConfig {
                    path: dict2.path().to_str().unwrap().to_string(),
                    encoding: DictEncoding::Utf8,
                    dict_type: DictType::SKK,
                    usage: DictUsage::Normal,
                },
            ],
            "test",
        )?;
        assert_eq!(
            loaded
                .yomis()
                .iter()
                .map(|s| s.to_string())
                .collect::<HashSet<_>>(),
            HashSet::from(["たこ".to_string(), "えび".to_string()])
        );

        Ok(())
    }
}
