use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use log::{info, warn};

use crate::config::DictConfig;
use crate::dict::cache_process;
use crate::dict::loader::{cache_path, load_dicts, load_dicts_with_cache, open_fresh_cache};
use crate::kana_kanji::marisa_kana_kanji_dict::MarisaKanaKanjiDict;
use crate::kana_trie::base::KanaTrie;
use crate::kana_trie::cedarwood_kana_trie::CedarwoodKanaTrie;
use crate::kana_trie::marisa_kana_trie::MarisaKanaTrie;

const NORMAL_CACHE: &str = "kana_kanji_cache.marisa";
const SINGLE_TERM_CACHE: &str = "single_term_cache.marisa";
const KANA_TRIE_CACHE: &str = "kana_trie_cache.marisa";

/// 変換エンジンが使うシステム辞書一式
pub struct SystemDicts {
    pub normal: MarisaKanaKanjiDict,
    pub single_term: MarisaKanaKanjiDict,
    /// `normal` と `single_term` の読みの共通接頭辞探索に使う
    pub kana_trie: Arc<Mutex<dyn KanaTrie>>,
}

impl SystemDicts {
    /// キャッシュから読み込む。キャッシュが古ければ、先に作り直す。
    ///
    /// 作り直しは子プロセスで行う。子プロセスを使えないときは、このプロセス内で行う。
    pub fn load(normal: &[DictConfig], single_term: &[DictConfig]) -> Result<Self> {
        if let Some(dicts) = Self::open_fresh_cache(normal, single_term)? {
            return Ok(dicts);
        }
        match cache_process::build_cache(normal, single_term) {
            Ok(true) => {
                if let Some(dicts) = Self::open_fresh_cache(normal, single_term)? {
                    return Ok(dicts);
                }
                warn!("Dictionary cache is still stale. Rebuilding in this process");
            }
            Ok(false) => {}
            Err(err) => warn!("{err:?}. Rebuilding dictionary cache in this process"),
        }
        Self::load_or_build_cache(normal, single_term)
    }

    /// キャッシュを使わず、メモリ上に構築する
    pub fn build_in_memory(normal: &[DictConfig], single_term: &[DictConfig]) -> Result<Self> {
        let normal = MarisaKanaKanjiDict::build(load_dicts(normal)?)?;
        let single_term = MarisaKanaKanjiDict::build(load_dicts(single_term)?)?;
        let mut kana_trie = CedarwoodKanaTrie::default();
        for yomi in normal.yomis().iter().chain(&single_term.yomis()) {
            kana_trie.update(yomi);
        }
        Ok(Self {
            normal,
            single_term,
            kana_trie: Arc::new(Mutex::new(kana_trie)),
        })
    }

    /// すべてのキャッシュが最新なら読み込む。1 つでも古ければ `None`
    fn open_fresh_cache(normal: &[DictConfig], single_term: &[DictConfig]) -> Result<Option<Self>> {
        let Some(normal) = open_fresh_cache(normal, NORMAL_CACHE)? else {
            return Ok(None);
        };
        let Some(single_term) = open_fresh_cache(single_term, SINGLE_TERM_CACHE)? else {
            return Ok(None);
        };
        let Some(kana_trie) = Self::open_fresh_kana_trie()? else {
            return Ok(None);
        };
        Ok(Some(Self {
            normal,
            single_term,
            kana_trie: Arc::new(Mutex::new(kana_trie)),
        }))
    }

    /// 古いキャッシュを、このプロセス内で作り直して読み込む
    pub(crate) fn load_or_build_cache(
        normal: &[DictConfig],
        single_term: &[DictConfig],
    ) -> Result<Self> {
        let normal = load_dicts_with_cache(normal, NORMAL_CACHE)?;
        let single_term = load_dicts_with_cache(single_term, SINGLE_TERM_CACHE)?;
        let kana_trie = match Self::open_fresh_kana_trie()? {
            Some(kana_trie) => kana_trie,
            None => {
                let mut yomis = normal.yomis();
                yomis.extend(single_term.yomis());
                MarisaKanaTrie::build_and_save(yomis, &cache_path(KANA_TRIE_CACHE)?)?
            }
        };
        Ok(Self {
            normal,
            single_term,
            kana_trie: Arc::new(Mutex::new(kana_trie)),
        })
    }

    /// kana_trie は辞書の読みだけで決まるので、どちらの辞書キャッシュよりも新しければ最新とみなす
    fn open_fresh_kana_trie() -> Result<Option<MarisaKanaTrie>> {
        let path = cache_path(KANA_TRIE_CACHE)?;
        let mtime = |path: &str| Path::new(path).metadata().and_then(|m| m.modified()).ok();
        let Some(kana_trie_mtime) = mtime(&path) else {
            return Ok(None);
        };
        for dict_cache in [NORMAL_CACHE, SINGLE_TERM_CACHE] {
            if mtime(&cache_path(dict_cache)?).is_none_or(|it| kana_trie_mtime < it) {
                return Ok(None);
            }
        }
        match MarisaKanaTrie::load(&path) {
            Ok(kana_trie) => Ok(Some(kana_trie)),
            Err(err) => {
                info!("Cannot load {path}: {err}");
                Ok(None)
            }
        }
    }
}
