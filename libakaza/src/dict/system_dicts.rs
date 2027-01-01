use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use log::{info, warn};
use serde::{Deserialize, Serialize};

use crate::atomic_file::replace_file;
use crate::config::DictConfig;
use crate::dict::cache_process::{self, CacheProcess};
use crate::dict::lexicon::{self, Lexicon};
use crate::dict::loader::with_candidates;
use crate::lm::system_unigram_lm::MarisaSystemUnigramLM;
use crate::xdg_dirs::BaseDirectories;

const NORMAL_CACHE: &str = "lexicon.cache";
const SINGLE_TERM_CACHE: &str = "single_term_lexicon.cache";
/// 以前のバージョンが作っていたキャッシュ。使わなくなったので、見つけたら消す。
const OBSOLETE_CACHES: [&str; 3] = [
    "kana_kanji_cache.marisa",
    "single_term_cache.marisa",
    "kana_trie_cache.marisa",
];

/// システム辞書の作成元
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DictSources {
    pub normal: Vec<DictConfig>,
    /// 変換範囲の全体と一致するときだけ使う辞書
    pub single_term: Vec<DictConfig>,
    /// 候補のコストを引く unigram モデルのパス
    pub unigram_model: String,
}

/// 変換エンジンが使うシステム辞書一式
pub struct SystemDicts {
    pub normal: Lexicon,
    pub single_term: Lexicon,
}

impl SystemDicts {
    /// キャッシュから読み込む。キャッシュが古ければ、先に作り直す。
    ///
    /// 作り直しは子プロセスで行う。子プロセスを使えないときは、このプロセス内で行う。
    pub fn load(sources: &DictSources) -> Result<Self> {
        if let Some(dicts) = Self::open_fresh_cache(sources)? {
            return Ok(dicts);
        }
        let built = cache_process::spawn(sources)
            .and_then(|process| process.map(CacheProcess::wait).transpose());
        match built {
            Ok(Some(())) => {
                if let Some(dicts) = Self::open_fresh_cache(sources)? {
                    return Ok(dicts);
                }
                warn!("Dictionary cache is still stale. Rebuilding in this process");
            }
            Ok(None) => {}
            Err(err) => warn!("{err:?}. Rebuilding dictionary cache in this process"),
        }
        Self::build_cache(sources)?;
        match Self::open_fresh_cache(sources)? {
            Some(dicts) => Ok(dicts),
            // 作っている間に辞書ファイルが書き換わったとき。次の起動で作り直される
            None => Self::build_in_memory(sources),
        }
    }

    /// キャッシュが古ければ、子プロセスで作り直し始める。終わるのを待たない。
    ///
    /// 終わったあとに [`Self::load`] を呼ぶと、待たずに読み込める。キャッシュが最新のときと、
    /// 子プロセスを使えないときは `None` を返す。
    pub fn start_cache_build(sources: &DictSources) -> Result<Option<CacheProcess>> {
        if Self::open_fresh_cache(sources)?.is_some() {
            return Ok(None);
        }
        cache_process::spawn(sources)
    }

    /// キャッシュを使わず、メモリ上に構築する
    pub fn build_in_memory(sources: &DictSources) -> Result<Self> {
        let build = |dicts| Lexicon::from_bytes(build_lexicon(dicts, &sources.unigram_model)?);
        Ok(Self {
            normal: build(&sources.normal)?,
            single_term: build(&sources.single_term)?,
        })
    }

    /// すべてのキャッシュが最新なら読み込む。1 つでも古ければ `None`
    fn open_fresh_cache(sources: &DictSources) -> Result<Option<Self>> {
        let open = |dicts, name| open_if_fresh(dicts, &sources.unigram_model, name);
        let Some(normal) = open(&sources.normal, NORMAL_CACHE)? else {
            return Ok(None);
        };
        let Some(single_term) = open(&sources.single_term, SINGLE_TERM_CACHE)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            normal,
            single_term,
        }))
    }

    /// 古いキャッシュを、このプロセス内で作り直す
    pub(crate) fn build_cache(sources: &DictSources) -> Result<()> {
        for (dicts, name) in [
            (&sources.normal, NORMAL_CACHE),
            (&sources.single_term, SINGLE_TERM_CACHE),
        ] {
            if open_if_fresh(dicts, &sources.unigram_model, name)?.is_none() {
                let bytes = build_lexicon(dicts, &sources.unigram_model)?;
                replace_file(&cache_path(name)?, |path| std::fs::write(path, bytes))?;
            }
        }
        for name in OBSOLETE_CACHES {
            let _ = std::fs::remove_file(cache_path(name)?);
        }
        Ok(())
    }
}

fn open_if_fresh(
    dicts: &[DictConfig],
    unigram_model: &str,
    cache_name: &str,
) -> Result<Option<Lexicon>> {
    let path = cache_path(cache_name)?;
    let lexicon = match Lexicon::open(&path) {
        Ok(lexicon) => lexicon,
        Err(err) => {
            info!("Cannot use dictionary cache: {err:?}");
            return Ok(None);
        }
    };
    if lexicon.source_key() != source_key(dicts, unigram_model)?.as_bytes() {
        info!("Dictionaries or models were modified. {path} is stale");
        return Ok(None);
    }
    Ok(Some(lexicon))
}

fn build_lexicon(dicts: &[DictConfig], unigram_model: &str) -> Result<Vec<u8>> {
    // 読み込んでいる間にファイルが変わったら次回作り直せるように、先に取得する
    let source_key = source_key(dicts, unigram_model)?;
    // 何度も開くので、先に 1 回だけ調べる
    MarisaSystemUnigramLM::validate_file(unigram_model)?;
    let open_lm = || MarisaSystemUnigramLM::load_validated(unigram_model);
    with_candidates(dicts, |candidates| {
        lexicon::build(candidates, open_lm, &source_key)
    })
}

/// キャッシュの作成元を表す文字列。これが一致する間だけ、キャッシュを使い続ける。
///
/// 更新日時の新旧は比べない。パッケージで配布されるファイルの更新日時は作成時のものなので、
/// 更新してもキャッシュより古いことがある。モデルと食い違うキャッシュを使うと、単語 ID がずれて
/// 変換結果が壊れる。
fn source_key(dicts: &[DictConfig], unigram_model: &str) -> Result<String> {
    // 数字の正規化などのロジックも結果に影響するので、バージョンも含める
    let mut key = format!("{}\n", env!("CARGO_PKG_VERSION"));
    key.push_str(&serde_saphyr::to_string(&dicts)?);
    let paths = dicts.iter().map(|dict| dict.path.as_str());
    for path in paths.chain([unigram_model]) {
        let stat = std::fs::metadata(path).ok().map(|metadata| {
            let mtime = metadata.modified().unwrap_or(UNIX_EPOCH);
            let mtime = mtime.duration_since(UNIX_EPOCH).unwrap_or_default();
            (metadata.len(), mtime.as_nanos())
        });
        key.push_str(&format!("\n{path}: {stat:?}"));
    }
    Ok(key)
}

/// `~/.cache/akaza/<name>` を返す。キャッシュディレクトリがなければ作る。
fn cache_path(name: &str) -> Result<String> {
    let base_dirs = BaseDirectories::with_prefix("akaza")
        .context("Cannot find xdg directory with 'akaza' prefix")?;
    base_dirs.create_cache_directory("")?;
    Ok(base_dirs.get_cache_file(name).to_string_lossy().to_string())
}
