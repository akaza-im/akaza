//! IBus メニューの「ユーザー辞書」で編集する辞書
//!
//! `akaza-conf` で作った辞書は `userdict/` に置かれ、設定ファイルにも登録される。
//! `SKK-JISYO.user` は、辞書を作っていないときにメニューから編集できる既定の辞書で、
//! 設定ファイルには登録されない。変換で使われるように、起動時に設定へ加える。

use std::path::{Path, PathBuf};

use anyhow::Result;

use libakaza::config::{Config, DictConfig, DictEncoding, DictType, DictUsage};

const DEFAULT_USER_DICT: &str = "SKK-JISYO.user";

/// `~/.local/share/akaza`
pub fn data_dir() -> Result<PathBuf> {
    Ok(xdg::BaseDirectories::with_prefix("akaza").create_data_directory("")?)
}

/// `SKK-JISYO.user` があれば、変換に使う辞書に加える。
///
/// 設定ファイルに書かれているときは、その指定に従う。
pub fn add_default_user_dict(config: &mut Config, data_dir: &Path) {
    let dict = default_user_dict(data_dir);
    let dicts = &mut config.engine.dicts;
    if Path::new(&dict.path).is_file() && dicts.iter().all(|it| it.path != dict.path) {
        dicts.push(dict);
    }
}

/// メニューに表示する辞書。1 つもなければ、これから作る `SKK-JISYO.user` を返す。
pub fn find_user_dicts(config: &Config, data_dir: &Path) -> Vec<DictConfig> {
    let default = default_user_dict(data_dir);
    let userdict_dir = data_dir.join("userdict");
    let dicts: Vec<_> = config
        .engine
        .dicts
        .iter()
        .filter(|it| it.path == default.path || Path::new(&it.path).starts_with(&userdict_dir))
        .cloned()
        .collect();
    if dicts.is_empty() {
        vec![default]
    } else {
        dicts
    }
}

fn default_user_dict(data_dir: &Path) -> DictConfig {
    DictConfig {
        path: data_dir
            .join(DEFAULT_USER_DICT)
            .to_string_lossy()
            .into_owned(),
        encoding: DictEncoding::Utf8,
        dict_type: DictType::SKK,
        usage: DictUsage::Normal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(dicts: &[DictConfig]) -> Vec<&str> {
        dicts.iter().map(|it| it.path.as_str()).collect()
    }

    fn dict(path: &Path, usage: DictUsage) -> DictConfig {
        DictConfig {
            path: path.to_string_lossy().into_owned(),
            usage,
            ..Default::default()
        }
    }

    #[test]
    fn test_without_default_user_dict() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        add_default_user_dict(&mut config, dir.path());
        assert!(config.engine.dicts.is_empty());

        // まだなくても、メニューから作れるようにする
        let default = dir.path().join("SKK-JISYO.user");
        assert_eq!(
            paths(&find_user_dicts(&config, dir.path())),
            [default.to_str().unwrap()]
        );
    }

    /// `userdict/` に辞書を作ったあとも、登録済みの単語を使えて編集もできること
    #[test]
    fn test_default_user_dict_with_userdict() {
        let dir = tempfile::tempdir().unwrap();
        let default = dir.path().join("SKK-JISYO.user");
        std::fs::write(&default, "").unwrap();
        let mine = dir.path().join("userdict/mine");
        let mut config = Config::default();
        config.engine.dicts = vec![
            dict(Path::new("/usr/share/skk/SKK-JISYO.L"), DictUsage::Normal),
            dict(&mine, DictUsage::Normal),
        ];

        add_default_user_dict(&mut config, dir.path());
        assert_eq!(config.engine.dicts.len(), 3);
        assert_eq!(
            paths(&find_user_dicts(&config, dir.path())),
            [mine.to_str().unwrap(), default.to_str().unwrap()]
        );
    }

    #[test]
    fn test_default_user_dict_in_config() {
        let dir = tempfile::tempdir().unwrap();
        let default = dir.path().join("SKK-JISYO.user");
        std::fs::write(&default, "").unwrap();
        let mut config = Config::default();
        config.engine.dicts = vec![dict(&default, DictUsage::Disabled)];

        add_default_user_dict(&mut config, dir.path());
        assert_eq!(config.engine.dicts, [dict(&default, DictUsage::Disabled)]);
    }
}
