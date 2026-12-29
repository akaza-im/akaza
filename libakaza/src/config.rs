/*
---
dicts:
  - path: /usr/share/skk/SKK-JISYO.okinawa
    encoding: euc-jp
    dict_type: skk
 */
use std::fmt::Display;
use std::fmt::Formatter;
use std::fs::File;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use log::{info, warn};
use serde::{Deserialize, Serialize};

use DictEncoding::Utf8;

use crate::config::DictUsage::{Normal, SingleTerm};
use crate::graph::reranking::ReRankingWeights;
use crate::resource::detect_resource_path;

#[derive(Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Config {
    /// ローマ字かな変換テーブルの指定
    /// "default", "kana", etc.
    #[serde(default = "default_romkan")]
    pub romkan: String,

    /// キーマップテーブルの指定
    /// "default", "atok", etc.
    #[serde(default = "default_keymap")]
    pub keymap: String,

    #[serde(default = "default_engine_config")]
    pub engine: EngineConfig,

    /// ライブ変換
    #[serde(default = "default_live_conversion")]
    pub live_conversion: bool,

    /// 句読点スタイル。省略時はローマ字テーブルの既定に従う。
    #[serde(default)]
    pub punctuation_style: PunctuationStyle,

    /// 記号スタイル。省略時はローマ字テーブルの既定に従う。
    #[serde(default)]
    pub symbol_style: SymbolStyle,

    /// 空白入力時の全角/半角。省略時は半角（従来の挙動）。
    #[serde(default)]
    pub space_style: SpaceStyle,

    /// 直前に確定した語を次の変換に使う。省略時は使う。
    /// 詳細は docs/adr/0012 と docs/adr/0017 を参照。
    #[serde(default = "default_use_left_context")]
    pub use_left_context: bool,

    /// 確定した語句を覚え、サジェストにその続きを出す。省略時は覚えず、出さない。
    /// 詳細は docs/adr/0018 を参照。
    #[serde(default)]
    pub use_prediction: bool,

    /// ローマ字の打ち間違いを直して変換する。省略時は直す。
    /// 詳細は docs/adr/0020 を参照。
    #[serde(default = "default_correct_typos")]
    pub correct_typos: bool,

    /// 学習データの暗号鍵の置き場所。Linux 版だけで使う。詳細は docs/adr/0019 を参照。
    #[serde(default)]
    pub encryption_key_storage: EncryptionKeyStorage,
}

/// 学習データの暗号鍵の置き場所。
#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Default)]
pub enum EncryptionKeyStorage {
    /// `~/.local/share/akaza/encryption.key`
    #[default]
    File,
    /// Secret Service (GNOME Keyring / KWallet)
    SecretService,
}

/// 句読点スタイル（`.` と `,` の変換先）。
#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Default)]
pub enum PunctuationStyle {
    /// ローマ字テーブルの既定に従う（従来の挙動）。
    #[default]
    TableDefault,
    /// `、。`
    Japanese,
    /// `,.`
    Western,
    /// `、.`
    JapaneseCommaWesternPeriod,
    /// `,。`
    WesternCommaJapanesePeriod,
}

impl PunctuationStyle {
    /// (`,` の変換先, `.` の変換先)。テーブル既定の場合は `None`。
    pub fn mapping(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::TableDefault => None,
            Self::Japanese => Some(("、", "。")),
            Self::Western => Some((",", ".")),
            Self::JapaneseCommaWesternPeriod => Some(("、", ".")),
            Self::WesternCommaJapanesePeriod => Some((",", "。")),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::TableDefault => "TableDefault",
            Self::Japanese => "Japanese",
            Self::Western => "Western",
            Self::JapaneseCommaWesternPeriod => "JapaneseCommaWesternPeriod",
            Self::WesternCommaJapanesePeriod => "WesternCommaJapanesePeriod",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        [
            Self::TableDefault,
            Self::Japanese,
            Self::Western,
            Self::JapaneseCommaWesternPeriod,
            Self::WesternCommaJapanesePeriod,
        ]
        .into_iter()
        .find(|style| style.id() == id)
    }

    pub fn label_jp(self) -> &'static str {
        match self {
            Self::TableDefault => "テーブル既定",
            Self::Japanese => "、。",
            Self::Western => ",.",
            Self::JapaneseCommaWesternPeriod => "、.",
            Self::WesternCommaJapanesePeriod => ",。",
        }
    }
}

/// 記号スタイル（`[`、`]`、`/` の変換先）。
#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Default)]
pub enum SymbolStyle {
    /// ローマ字テーブルの既定に従う（従来の挙動）。
    #[default]
    TableDefault,
    /// `「」・`
    Japanese,
    /// `[]/`
    Western,
    /// `「」/`
    JapaneseBracketWesternSlash,
    /// `[]・`
    WesternBracketJapaneseSlash,
}

impl SymbolStyle {
    /// (`[` の変換先, `]` の変換先, `/` の変換先)。テーブル既定の場合は `None`。
    pub fn mapping(self) -> Option<(&'static str, &'static str, &'static str)> {
        match self {
            Self::TableDefault => None,
            Self::Japanese => Some(("「", "」", "・")),
            Self::Western => Some(("[", "]", "/")),
            Self::JapaneseBracketWesternSlash => Some(("「", "」", "/")),
            Self::WesternBracketJapaneseSlash => Some(("[", "]", "・")),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::TableDefault => "TableDefault",
            Self::Japanese => "Japanese",
            Self::Western => "Western",
            Self::JapaneseBracketWesternSlash => "JapaneseBracketWesternSlash",
            Self::WesternBracketJapaneseSlash => "WesternBracketJapaneseSlash",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        [
            Self::TableDefault,
            Self::Japanese,
            Self::Western,
            Self::JapaneseBracketWesternSlash,
            Self::WesternBracketJapaneseSlash,
        ]
        .into_iter()
        .find(|style| style.id() == id)
    }

    pub fn label_jp(self) -> &'static str {
        match self {
            Self::TableDefault => "テーブル既定",
            Self::Japanese => "「」・",
            Self::Western => "[]/",
            Self::JapaneseBracketWesternSlash => "「」/",
            Self::WesternBracketJapaneseSlash => "[]・",
        }
    }
}

/// 空白入力時のスタイル。
#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Default)]
pub enum SpaceStyle {
    /// 半角空白（従来の挙動）。
    #[default]
    Halfwidth,
    /// 全角空白。
    Fullwidth,
}

impl SpaceStyle {
    pub fn id(self) -> &'static str {
        match self {
            Self::Halfwidth => "Halfwidth",
            Self::Fullwidth => "Fullwidth",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        [Self::Halfwidth, Self::Fullwidth]
            .into_iter()
            .find(|style| style.id() == id)
    }

    pub fn label_jp(self) -> &'static str {
        match self {
            Self::Halfwidth => "半角",
            Self::Fullwidth => "全角",
        }
    }
}

fn default_romkan() -> String {
    detect_resource_path("romkan", "default.json").unwrap()
}

fn default_keymap() -> String {
    detect_resource_path("keymap", "default.json").unwrap()
}

fn default_engine_config() -> EngineConfig {
    EngineConfig {
        dicts: find_default_dicts(),
        dict_cache: true,
        model: default_model(),
        reranking_weights: ReRankingWeights::default(),
        convert_k: default_convert_k(),
    }
}

fn find_default_dicts() -> Vec<DictConfig> {
    let mut dicts: Vec<DictConfig> = Vec::new();

    if let Ok(dir) = crate::xdg_dirs::BaseDirectories::with_prefix("skk")
        && let Some(file) = dir.find_data_files("SKK-JISYO.L").next()
    {
        dicts.push(DictConfig {
            path: file.to_string_lossy().to_string(),
            encoding: DictEncoding::EucJp,
            dict_type: DictType::SKK,
            usage: Normal,
        });
    }

    info!("default dictionaries: {:?}", dicts);

    dicts
}

fn default_live_conversion() -> bool {
    false
}

fn default_correct_typos() -> bool {
    true
}

fn default_use_left_context() -> bool {
    true
}

/// romkan / keymap のファイルは YAML から JSON に移行した (#543)。
/// 移行前に保存された設定が `.yml` を指しているとき、同じ場所に `.json` があればそちらを使う。
/// なければ元のパスを返し、読み込み側でエラーにする。詳細は docs/adr/0010 を参照。
fn migrate_yaml_path(path: String) -> String {
    let is_yaml = Path::new(&path)
        .extension()
        .is_some_and(|ext| ext == "yml" || ext == "yaml");
    if !is_yaml {
        return path;
    }
    let json = Path::new(&path).with_extension("json");
    if !json.is_file() {
        return path;
    }
    let json = json.to_string_lossy().to_string();
    warn!("{} is no longer supported. Use {} instead.", path, json);
    json
}

impl Config {
    pub fn load_from_file(path: &str) -> Result<Self> {
        let file = File::open(path)?;
        let reader = BufReader::new(file);
        let mut config: Config = serde_saphyr::from_reader(reader)?;
        config.romkan = migrate_yaml_path(config.romkan);
        config.keymap = migrate_yaml_path(config.keymap);
        config.engine.reranking_weights = config.engine.reranking_weights.migrate_old_default();
        Ok(config)
    }

    pub fn file_name() -> Result<PathBuf> {
        let basedir = crate::xdg_dirs::BaseDirectories::with_prefix("akaza")?;
        Ok(basedir.get_config_file("config.yml"))
    }

    pub fn save(&self) -> Result<()> {
        let file_name = Self::file_name()?;
        let yml = serde_saphyr::to_string(self)?;
        if let Some(parent) = file_name.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("Cannot create config dir: {}", parent.display()))?;
        }
        info!("Write to file: {}", file_name.display());
        let mut fp = File::create(&file_name)
            .with_context(|| format!("Cannot open config file: {}", file_name.display()))?;
        fp.write_all(yml.as_bytes())
            .with_context(|| format!("Cannot write config file: {}", file_name.display()))?;
        Ok(())
    }

    pub fn load() -> Result<Self> {
        let configfile = Self::file_name()?;
        let config = match Config::load_from_file(configfile.to_str().unwrap()) {
            Ok(config) => config,
            Err(err) => {
                warn!(
                    "Cannot load configuration file: {} {}",
                    configfile.to_string_lossy(),
                    err
                );
                let config: Config = serde_saphyr::from_str("").unwrap();
                info!("Loaded default configuration: {:?}", config);
                return Ok(config);
            }
        };
        info!(
            "Loaded config file: {}, {:?}",
            configfile.to_string_lossy(),
            config
        );
        Ok(config)
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, Default, Clone)]
pub struct EngineConfig {
    pub dicts: Vec<DictConfig>,

    /// 辞書のキャッシュ機能のオンオフ設定
    #[serde(default = "default_dict_cache")]
    pub dict_cache: bool,

    /// Model の指定
    /// "default", etc.
    #[serde(default = "default_model")]
    pub model: String,

    /// リランキング重み（省略時はデフォルト値 = 従来と同じ挙動）
    #[serde(default)]
    pub reranking_weights: ReRankingWeights,

    /// convert() で評価する k-best パス数。
    /// 大きいほど候補パターンは増えるが変換が遅くなる（速度/品質のトレードオフ）。
    /// 省略時は 10（従来と同じ挙動）。
    #[serde(default = "default_convert_k")]
    pub convert_k: usize,
}

fn default_dict_cache() -> bool {
    true
}

fn default_convert_k() -> usize {
    10
}

fn default_model() -> String {
    detect_resource_path("model", "default").unwrap()
}

#[derive(Debug, PartialEq, Serialize, Deserialize, Default, Clone)]
pub struct DictConfig {
    #[serde(default = "default_path")]
    pub path: String,

    /// Encoding of the dictionary
    /// Default: UTF-8
    #[serde(default = "default_encoding")]
    pub encoding: DictEncoding,

    #[serde(default = "default_dict_type")]
    pub dict_type: DictType,

    #[serde(default = "default_dict_usage")]
    pub usage: DictUsage,
}

fn default_path() -> String {
    "".to_string()
}

fn default_encoding() -> DictEncoding {
    Utf8
}

fn default_dict_type() -> DictType {
    DictType::SKK
}

fn default_dict_usage() -> DictUsage {
    DictUsage::Disabled
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Default)]
pub enum DictEncoding {
    EucJp,
    #[default]
    Utf8,
}

impl Display for DictEncoding {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl DictEncoding {
    pub fn from(s: &str) -> Result<DictEncoding> {
        match s {
            "EUC-JP" | "EucJp" => Ok(DictEncoding::EucJp),
            "UTF-8" | "Utf8" => Ok(DictEncoding::Utf8),
            _ => bail!("Unknown encoding: {:?}", s),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Utf8 => "UTF-8",
            DictEncoding::EucJp => "EUC-JP",
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Default)]
pub enum DictType {
    #[default]
    SKK,
}

impl Display for DictType {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl DictType {
    pub fn as_str(&self) -> &'static str {
        match self {
            &DictType::SKK => "SKK",
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Default)]
pub enum DictUsage {
    #[default]
    Normal,
    SingleTerm,
    Disabled,
}

impl DictUsage {
    pub fn from(s: &str) -> Result<DictUsage> {
        match s {
            "Normal" => Ok(Normal),
            "SingleTerm" => Ok(SingleTerm),
            "Disabled" => Ok(DictUsage::Disabled),
            _ => bail!("Unknown name: {:?}", s),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Normal => "Normal",
            SingleTerm => "SingleTerm",
            DictUsage::Disabled => "Disabled",
        }
    }

    pub fn text_jp(&self) -> &'static str {
        match self {
            Normal => "通常辞書",
            SingleTerm => "単項",
            DictUsage::Disabled => "無効",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config() -> Config {
        Config {
            romkan: "/usr/share/akaza/romkan/default.json".to_string(),
            keymap: "atok".to_string(),
            engine: EngineConfig {
                dicts: vec![
                    DictConfig {
                        path: "/usr/share/skk/SKK-JISYO.L".to_string(),
                        encoding: DictEncoding::EucJp,
                        dict_type: DictType::SKK,
                        usage: Normal,
                    },
                    DictConfig {
                        path: "/home/user/日本語 辞書.txt".to_string(),
                        encoding: Utf8,
                        dict_type: DictType::SKK,
                        usage: SingleTerm,
                    },
                ],
                dict_cache: true,
                model: "/usr/share/akaza/model/default".to_string(),
                reranking_weights: ReRankingWeights {
                    bigram_weight: 1.1,
                    length_weight: 2.0,
                    unknown_bigram_weight: 0.3,
                    skip_bigram_weight: 0.2,
                    single_token_unk_discount: 0.5,
                },
                convert_k: 10,
            },
            live_conversion: true,
            punctuation_style: PunctuationStyle::Western,
            symbol_style: SymbolStyle::Japanese,
            space_style: SpaceStyle::Fullwidth,
            use_left_context: true,
            use_prediction: true,
            correct_typos: true,
            encryption_key_storage: EncryptionKeyStorage::SecretService,
        }
    }

    /// serde_yaml 0.9 が出力していた形式と同じ YAML を出すことを確認する。
    /// config.yml の見た目と、辞書キャッシュの鮮度判定キー（DictConfig のシリアライズ結果）を
    /// 変えないためのテスト。
    #[test]
    fn test_serialize_compatible_with_serde_yaml() {
        let expected = "\
romkan: /usr/share/akaza/romkan/default.json
keymap: atok
engine:
  dicts:
  - path: /usr/share/skk/SKK-JISYO.L
    encoding: EucJp
    dict_type: SKK
    usage: Normal
  - path: /home/user/日本語 辞書.txt
    encoding: Utf8
    dict_type: SKK
    usage: SingleTerm
  dict_cache: true
  model: /usr/share/akaza/model/default
  reranking_weights:
    bigram_weight: 1.1
    length_weight: 2.0
    unknown_bigram_weight: 0.3
    skip_bigram_weight: 0.2
    single_token_unk_discount: 0.5
  convert_k: 10
live_conversion: true
punctuation_style: Western
symbol_style: Japanese
space_style: Fullwidth
use_left_context: true
use_prediction: true
correct_typos: true
encryption_key_storage: SecretService
";
        let config = sample_config();
        let yml = serde_saphyr::to_string(&config).unwrap();
        assert_eq!(yml, expected);
        let parsed: Config = serde_saphyr::from_str(&yml).unwrap();
        assert_eq!(parsed, config);
    }

    /// 既存ユーザーの手書き config.yml（省略・ドキュメント開始記号・数値の書き方の揺れ）を読めること。
    #[test]
    fn test_load_hand_written_config() {
        let yml = r#"---
romkan: /x/romkan.json
keymap: "010"
engine:
  dicts:
    - path: /usr/share/skk/SKK-JISYO.okinawa
      encoding: EucJp
      dict_type: SKK
      usage: Normal
    - path: /tmp/user-dict
  reranking_weights:
    bigram_weight: 1
    length_weight: 2.0
    unknown_bigram_weight: 1.0
"#;
        let config: Config = serde_saphyr::from_str(yml).unwrap();
        assert_eq!(config.romkan, "/x/romkan.json");
        assert_eq!(config.keymap, "010");
        assert!(!config.live_conversion);
        assert_eq!(config.punctuation_style, PunctuationStyle::TableDefault);
        assert_eq!(config.symbol_style, SymbolStyle::TableDefault);
        assert_eq!(config.space_style, SpaceStyle::Halfwidth);
        assert!(config.use_left_context);
        assert!(!config.use_prediction);
        assert_eq!(config.encryption_key_storage, EncryptionKeyStorage::File);
        assert_eq!(config.engine.dicts.len(), 2);
        assert_eq!(config.engine.dicts[0].encoding, DictEncoding::EucJp);
        assert_eq!(config.engine.dicts[1].encoding, Utf8);
        assert_eq!(config.engine.dicts[1].usage, DictUsage::Disabled);
        assert!(config.engine.dict_cache);
        assert_eq!(config.engine.convert_k, 10);
        assert_eq!(config.engine.reranking_weights.bigram_weight, 1.0);
        assert_eq!(config.engine.reranking_weights.skip_bigram_weight, 0.0);
        assert_eq!(
            config.engine.reranking_weights.single_token_unk_discount,
            1.0
        );
    }

    /// `.yml` を指す古い設定は、同じ場所に `.json` があるときだけ読み替えること。
    #[test]
    fn test_load_config_with_legacy_yaml_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = |name: &str| dir.path().join(name).to_string_lossy().to_string();
        std::fs::write(path("default.json"), "{}")?;

        let load = |romkan: &str, keymap: &str| -> Result<Config> {
            let yml = format!(
                "romkan: {}\nkeymap: {}\nengine:\n  dicts: []\n  model: /x/model\n",
                path(romkan),
                path(keymap)
            );
            std::fs::write(path("config.yml"), yml)?;
            Config::load_from_file(&path("config.yml"))
        };

        let config = load("default.yml", "default.yaml")?;
        assert_eq!(config.romkan, path("default.json"));
        assert_eq!(config.keymap, path("default.json"));

        // 対応する .json がない自作テーブルと、もともと .json のものは変えない
        let config = load("custom.yml", "default.json")?;
        assert_eq!(config.romkan, path("custom.yml"));
        assert_eq!(config.keymap, path("default.json"));
        Ok(())
    }

    /// 設定ファイルが読めなかったときに使う空ドキュメントからデフォルト値が作れること。
    #[test]
    fn test_empty_document_uses_defaults() {
        let config: Config = serde_saphyr::from_str("").unwrap();
        assert_eq!(config.romkan, default_romkan());
        assert_eq!(config.keymap, default_keymap());
        assert!(!config.live_conversion);
        assert!(config.use_left_context);
        assert!(!config.use_prediction);
        assert_eq!(config.engine.convert_k, 10);
    }

    /// 直前に確定した語を使わない設定にできること。
    #[test]
    fn test_disable_left_context() {
        let config: Config = serde_saphyr::from_str("use_left_context: false").unwrap();
        assert!(!config.use_left_context);
        let config: Config = serde_saphyr::from_str("use_prediction: true").unwrap();
        assert!(config.use_prediction);
        assert!(config.correct_typos);
        let config: Config = serde_saphyr::from_str("correct_typos: false").unwrap();
        assert!(!config.correct_typos);
    }
}
