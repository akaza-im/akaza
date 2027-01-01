use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use anyhow::Result;
use encoding_rs::UTF_8;
use log::{info, warn};
use rustc_hash::FxHashMap;

use crate::dict::skk::read::read_skkdict;
use crate::dict::skk::write::write_skk_dict;
use crate::graph::candidate::Candidate;
use crate::graph::word_node::WordNode;
use crate::kana_trie::cedarwood_kana_trie::CedarwoodKanaTrie;
use crate::left_context::LeftContext;
use crate::numeric_counter::normalize_counter_key_for_user_stats;
use crate::user_side_data::bigram_user_stats::BiGramUserStats;
use crate::user_side_data::pair_index::PairWord;
use crate::user_side_data::phrase_history::PhraseHistory;
use crate::user_side_data::skip_bigram_user_stats::SkipBigramUserStats;
use crate::user_side_data::unigram_user_stats::UniGramUserStats;
use crate::user_side_data::user_stats_utils::{
    read_user_dict_v2, read_user_stats_file, read_user_stats_file_v2, set_aside,
    write_user_dict_v2, write_user_entries_v2, write_user_stats_file, write_user_stats_file_v2,
};

const UNIGRAM_V2_FILE: &str = "unigram.v2.bin";
const BIGRAM_V2_FILE: &str = "bigram.v2.bin";
const SKIP_BIGRAM_V2_FILE: &str = "skip_bigram.v2.bin";
const COMPOUND_DICT_V2_FILE: &str = "compound_dict.v2.bin";
const PHRASE_HISTORY_V2_FILE: &str = "phrase_history.v2.bin";

/// 暗号化して保存するファイルのうち、(文字列, 回数) の列を収めるもの
pub(crate) const ENCRYPTED_STATS_FILES: [&str; 4] = [
    UNIGRAM_V2_FILE,
    BIGRAM_V2_FILE,
    SKIP_BIGRAM_V2_FILE,
    PHRASE_HISTORY_V2_FILE,
];
/// 暗号化して保存するファイルのうち、(読み, 表記の列) の列を収めるもの
pub(crate) const ENCRYPTED_DICT_FILES: [&str; 1] = [COMPOUND_DICT_V2_FILE];

/**
 * ユーザー固有データ
 */
#[derive(Default)]
pub struct UserData {
    /// 読み仮名のトライ。入力変換時に共通接頭辞検索するために使用。
    // ここで marisa-trie ではなく Cedarwood を採用しているのは、ユーザーが
    // 確定するたびに `update()` で新しい読みを追加していくユースケースだから。
    // marisa-trie は build 後 immutable なので向かない。
    //
    // 過去には「FFI していると std::marker::Send を実装できなくてスレッドを
    // またいだ処理が困難」という理由もあったが、rsmarisa (pure Rust 移植) は
    // `Trie`/`Agent` ともに Send なのでこの懸念は解消済み。なお system 辞書側の
    // read-only kana_trie は Lexicon に置き換え済み (起動時間短縮)。
    pub(crate) kana_trie: Arc<Mutex<CedarwoodKanaTrie>>,

    unigram_user_stats: UniGramUserStats,
    bigram_user_stats: BiGramUserStats,
    skip_bigram_user_stats: SkipBigramUserStats,
    /// 予測に使う語句。[`Self::record_phrase`] を呼ばなければ空のまま
    phrase_history: PhraseHistory,
    /// `phrase_history` に、まだ保存していない変更があるか
    phrase_history_changed: bool,

    unigram_path: Option<String>,
    bigram_path: Option<String>,
    skip_bigram_path: Option<String>,
    dict_path: Option<String>,

    // v2 暗号化ファイルパス
    unigram_v2_path: Option<String>,
    bigram_v2_path: Option<String>,
    skip_bigram_v2_path: Option<String>,
    dict_v2_path: Option<String>,
    phrase_history_v2_path: Option<String>,

    encryption_key: Option<Vec<u8>>,

    /// 読み込めなかった v2 ファイル。上書きすると元に戻せないので、保存の前に別名で残す。
    unreadable_v2_paths: Vec<String>,

    pub dict: FxHashMap<String, Vec<String>>,

    pub(crate) need_save: bool,
}

/// v1 または v2 からユーザー統計データを読み込むヘルパー。
/// v2 ファイルが存在すれば v2 を優先し、なければ v1 にフォールバックする。
fn load_user_stats(
    v1_path: &str,
    v2_path: &str,
    key: Option<&[u8]>,
    label: &str,
    unreadable_v2_paths: &mut Vec<String>,
) -> Vec<(String, u32)> {
    // v2 ファイルがあり、鍵もあれば v2 を試す
    if let Some(key) = key
        && Path::new(v2_path).exists()
    {
        match read_user_stats_file_v2(v2_path, key) {
            Ok(dat) => return dat,
            Err(err) => {
                warn!("Cannot load v2 {} data from {}: {}", label, v2_path, err);
                unreadable_v2_paths.push(v2_path.to_string());
            }
        }
    }
    // v1 にフォールバック
    match read_user_stats_file(&v1_path.to_string()) {
        Ok(dat) => dat,
        Err(err) => {
            warn!("Cannot load {} data from {}: {}", label, v1_path, err);
            Vec::new()
        }
    }
}

/// v2 → v1 (compound_dict.v1.txt) → 旧 SKK-JISYO.user の順でフォールバック
fn load_user_dict(
    dict_path: &str,
    dict_v2_path: &str,
    key: Option<&[u8]>,
    unreadable_v2_paths: &mut Vec<String>,
) -> FxHashMap<String, Vec<String>> {
    // v2 暗号化ファイルを試す
    if let Some(key) = key
        && Path::new(dict_v2_path).exists()
    {
        match read_user_dict_v2(dict_v2_path, key) {
            Ok(dict) => return dict,
            Err(err) => {
                warn!("Cannot load v2 dict data from {}: {}", dict_v2_path, err);
                unreadable_v2_paths.push(dict_v2_path.to_string());
            }
        }
    }
    // v1 (compound_dict.v1.txt) にフォールバック
    if Path::new(dict_path).exists() {
        match read_skkdict(Path::new(dict_path), UTF_8) {
            Ok(d) => return d.into_iter().collect(),
            Err(err) => {
                warn!("Cannot load user dict: {:?} {:?}", dict_path, err);
            }
        }
    }
    // 旧 SKK-JISYO.user からのマイグレーション
    if let Some(parent) = Path::new(dict_path).parent() {
        let legacy_path = parent.join("SKK-JISYO.user");
        if legacy_path.exists() {
            info!(
                "Migrating dict from legacy SKK-JISYO.user: {:?}",
                legacy_path
            );
            match read_skkdict(&legacy_path, UTF_8) {
                Ok(d) => return d.into_iter().collect(),
                Err(err) => {
                    warn!("Cannot load legacy user dict: {:?} {:?}", legacy_path, err);
                }
            }
        }
    }
    Default::default()
}

fn build_unigram_stats(dat: Vec<(String, u32)>) -> UniGramUserStats {
    let unique_count = dat.len() as u32;
    let total_count: u32 = dat.iter().map(|f| f.1).sum();
    let mut word_count: FxHashMap<String, u32> = FxHashMap::default();
    for (word, count) in dat {
        word_count.insert(word, count);
    }
    UniGramUserStats::new(unique_count, total_count, word_count)
}

fn build_bigram_stats(dat: Vec<(String, u32)>) -> BiGramUserStats {
    let unique_count = dat.len() as u32;
    let total_count: u32 = dat.iter().map(|f| f.1).sum();
    let mut words_count: FxHashMap<String, u32> = FxHashMap::default();
    for (words, count) in dat {
        words_count.insert(words, count);
    }
    BiGramUserStats::new(unique_count, total_count, words_count)
}

fn build_skip_bigram_stats(dat: Vec<(String, u32)>) -> SkipBigramUserStats {
    let unique_count = dat.len() as u32;
    let total_count: u32 = dat.iter().map(|f| f.1).sum();
    let mut words_count: FxHashMap<String, u32> = FxHashMap::default();
    for (words, count) in dat {
        words_count.insert(words, count);
    }
    SkipBigramUserStats::new(unique_count, total_count, words_count)
}

/// 学習データでの単語の番号。[`UserData::pair_words`] で得る。
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PairWords {
    bigram: PairWord,
    skip_bigram: PairWord,
}

impl PairWords {
    /// 学習データに、この語を含む並びがあるか
    pub(crate) fn has_bigram(&self) -> bool {
        self.bigram.is_known()
    }

    /// 学習データに、この語を含む 1 語飛ばしの並びがあるか
    pub(crate) fn has_skip_bigram(&self) -> bool {
        self.skip_bigram.is_known()
    }
}

impl UserData {
    pub fn load_from_default_path(key: Option<&[u8]>) -> Result<Self> {
        let basedir = crate::xdg_dirs::BaseDirectories::with_prefix("akaza")?;
        let unigram_path = basedir
            .place_data_file(Path::new("unigram.v1.txt"))?
            .to_str()
            .unwrap()
            .to_string();
        let bigram_path = basedir
            .place_data_file(Path::new("bigram.v1.txt"))?
            .to_str()
            .unwrap()
            .to_string();
        let skip_bigram_path = basedir
            .place_data_file(Path::new("skip_bigram.v1.txt"))?
            .to_str()
            .unwrap()
            .to_string();
        let dict_path = basedir
            .place_data_file(Path::new("compound_dict.v1.txt"))?
            .to_str()
            .unwrap()
            .to_string();

        let unigram_v2_path = basedir
            .place_data_file(Path::new(UNIGRAM_V2_FILE))?
            .to_str()
            .unwrap()
            .to_string();
        let bigram_v2_path = basedir
            .place_data_file(Path::new(BIGRAM_V2_FILE))?
            .to_str()
            .unwrap()
            .to_string();
        let skip_bigram_v2_path = basedir
            .place_data_file(Path::new(SKIP_BIGRAM_V2_FILE))?
            .to_str()
            .unwrap()
            .to_string();
        let dict_v2_path = basedir
            .place_data_file(Path::new(COMPOUND_DICT_V2_FILE))?
            .to_str()
            .unwrap()
            .to_string();

        info!(
            "Load user data from default path: unigram={}, bigram={}, skip_bigram={}",
            unigram_path, bigram_path, skip_bigram_path
        );
        let mut user_data = UserData::load(
            &unigram_path,
            &bigram_path,
            &skip_bigram_path,
            &dict_path,
            &unigram_v2_path,
            &bigram_v2_path,
            &skip_bigram_v2_path,
            &dict_v2_path,
            key,
        );
        let phrase_history_v2_path = basedir.place_data_file(Path::new(PHRASE_HISTORY_V2_FILE))?;
        user_data.load_phrase_history(phrase_history_v2_path.to_str().unwrap());
        Ok(user_data)
    }

    /// 中身を `loaded` に置き換える。
    ///
    /// 変換エンジンは `kana_trie` を共有しているので、入れ物はそのまま使う。
    pub fn replace(&mut self, mut loaded: UserData) {
        std::mem::swap(
            &mut *self.kana_trie.lock().unwrap(),
            &mut *loaded.kana_trie.lock().unwrap(),
        );
        loaded.kana_trie = self.kana_trie.clone();
        *self = loaded;
    }

    /// 学習した単語の種類の数
    pub fn unigram_len(&self) -> usize {
        self.unigram_user_stats.word_count.len()
    }

    /// 予測に使う語句を読み込み、以後はこのファイルに保存する。
    ///
    /// 確定した文がそのまま残るので、暗号化の鍵がないときは読み書きしない。
    fn load_phrase_history(&mut self, path: &str) {
        let Some(key) = &self.encryption_key else {
            return;
        };
        self.phrase_history_v2_path = Some(path.to_string());
        if !Path::new(path).exists() {
            return;
        }
        match read_user_stats_file_v2(path, key) {
            Ok(entries) => self.phrase_history = PhraseHistory::new(entries),
            Err(err) => {
                warn!("Cannot load phrase history from {}: {}", path, err);
                self.unreadable_v2_paths.push(path.to_string());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn load(
        unigram_path: &str,
        bigram_path: &str,
        skip_bigram_path: &str,
        dict_path: &str,
        unigram_v2_path: &str,
        bigram_v2_path: &str,
        skip_bigram_v2_path: &str,
        dict_v2_path: &str,
        key: Option<&[u8]>,
    ) -> Self {
        // ユーザーデータが読み込めないことは fatal エラーではない。
        // 初回起動時にはデータがないので。
        // データがなければ初期状態から始める
        let mut unreadable = Vec::new();
        let unigram_dat = load_user_stats(
            unigram_path,
            unigram_v2_path,
            key,
            "unigram",
            &mut unreadable,
        );
        let unigram_user_stats = build_unigram_stats(unigram_dat);

        let bigram_dat =
            load_user_stats(bigram_path, bigram_v2_path, key, "bigram", &mut unreadable);
        let bigram_user_stats = build_bigram_stats(bigram_dat);

        let skip_bigram_dat = load_user_stats(
            skip_bigram_path,
            skip_bigram_v2_path,
            key,
            "skip-bigram",
            &mut unreadable,
        );
        let skip_bigram_user_stats = build_skip_bigram_stats(skip_bigram_dat);

        let dict: FxHashMap<String, Vec<String>> =
            load_user_dict(dict_path, dict_v2_path, key, &mut unreadable);

        // cedarwood トライを構築する。
        // キャッシュせずに動的に構築する方向性。
        let t1 = SystemTime::now();
        let mut yomis = unigram_user_stats
            .word_count
            .keys()
            .flat_map(|it| possible_yomis(it))
            .map(str::to_string)
            .collect::<Vec<_>>();
        // ユーザー辞書の内容も追加
        dict.keys().for_each(|yomi| yomis.push(yomi.to_string()));
        let yomi_len = yomis.len();
        let kana_trie = CedarwoodKanaTrie::build(yomis);
        let t2 = SystemTime::now();
        info!(
            "Built kana trie in {}msec({} entries)",
            t2.duration_since(t1).unwrap().as_millis(),
            yomi_len
        );

        UserData {
            unigram_user_stats,
            bigram_user_stats,
            skip_bigram_user_stats,
            dict,
            kana_trie: Arc::new(Mutex::new(kana_trie)),
            unigram_path: Some(unigram_path.to_string()),
            bigram_path: Some(bigram_path.to_string()),
            skip_bigram_path: Some(skip_bigram_path.to_string()),
            dict_path: Some(dict_path.to_string()),
            unigram_v2_path: Some(unigram_v2_path.to_string()),
            bigram_v2_path: Some(bigram_v2_path.to_string()),
            skip_bigram_v2_path: Some(skip_bigram_v2_path.to_string()),
            dict_v2_path: Some(dict_v2_path.to_string()),
            phrase_history_v2_path: None,
            phrase_history: PhraseHistory::default(),
            phrase_history_changed: false,
            encryption_key: key.map(|k| k.to_vec()),
            unreadable_v2_paths: unreadable,
            need_save: false,
        }
    }

    /// 入力確定した漢字のリストをユーザー統計データとして記録する。
    /// "Surface/Kana" のフォーマットで渡すこと。
    pub fn record_entries(&mut self, candidates: &[Candidate]) {
        self.record_entries_with_context(candidates, &LeftContext::default());
    }

    /// [`Self::record_entries`] に加えて、直前に確定した単語とのつながりも記録する。
    ///
    /// 文頭からのつながりは、文脈があっても記録する。文脈なしで変換するときに使うため。
    pub fn record_entries_with_context(&mut self, candidates: &[Candidate], context: &LeftContext) {
        self.unigram_user_stats.record_entries(candidates);
        self.bigram_user_stats.record_entries(candidates);
        self.bigram_user_stats.record_context(context, candidates);
        self.skip_bigram_user_stats.record_entries(candidates);
        self.skip_bigram_user_stats
            .record_context(context, candidates);

        // 複合語として覚えておくべきものがあれば、学習する。
        candidates
            .iter()
            .filter(|candidate| candidate.compound_word)
            .for_each(|candidate| {
                self.dict
                    .entry(candidate.yomi.to_string())
                    .or_default()
                    .push(candidate.surface.to_string())
            });

        // かなトライを更新する
        let mut kana_trie = self.kana_trie.lock().unwrap();
        candidates
            .iter()
            .map(|it| it.yomi.to_string())
            .for_each(|it| {
                if !kana_trie.contains(it.as_str()) {
                    kana_trie.update(it.as_str())
                }
            });

        self.need_save = true;
    }

    /// 確定した語句を、続きの予測に使うために覚える。
    ///
    /// 文がそのまま残るので、[`Self::record_entries`] とは分けてある。予測を使わないなら呼ばないこと。
    pub fn record_phrase(&mut self, words: &[Candidate]) {
        if self.phrase_history.record(words) {
            self.phrase_history_changed = true;
            self.need_save = true;
        }
    }

    /// 読みが `prefixes` のどれかで始まる語句を、よく使う順に `limit` 個まで返す。
    pub fn predict(&self, prefixes: &[String], limit: usize) -> Vec<Vec<Candidate>> {
        self.phrase_history.predict(prefixes, limit)
    }

    /// 予測に使う語句を忘れる。語句に含まれる単語の学習内容は残る。覚えていなければ `false` を返す。
    pub fn forget_phrase(&mut self, words: &[Candidate]) -> bool {
        let found = self.phrase_history.forget(words);
        self.phrase_history_changed |= found;
        self.need_save |= found;
        found
    }

    /// 単語について学習した内容を忘れる。学習した内容がなければ `false` を返す。
    ///
    /// 単語の回数のほかに、その単語を含む bigram と skip-bigram、予測に使う語句、自動で覚えた
    /// 複合語を消す。
    /// 表記と読みの両方が同じものだけが対象で、同じ読みのほかの単語は変わらない。
    pub fn forget(&mut self, word: &Candidate) -> bool {
        let key = word.key();
        let mut keys = vec![key];
        // 「3回/3かい」のような単語は `<NUM>回/<NUM>かい` として数えている
        keys.extend(normalize_counter_key_for_user_stats(&keys[0]));

        let mut found = self.unigram_user_stats.forget(&keys);
        found |= self.bigram_user_stats.forget(&keys);
        found |= self.skip_bigram_user_stats.forget(&keys);
        if self.phrase_history.forget_word(word) {
            self.phrase_history_changed = true;
            found = true;
        }
        if let Some(surfaces) = self.dict.get_mut(&word.yomi) {
            let len = surfaces.len();
            surfaces.retain(|it| *it != word.surface);
            found |= surfaces.len() != len;
            if surfaces.is_empty() {
                self.dict.remove(&word.yomi);
            }
        }
        if !found {
            return false;
        }

        self.remove_unused_yomi(&word.yomi);
        self.need_save = true;
        true
    }

    /// 単語を登録する。次の変換から候補に出る。すでに登録されていれば `false` を返す。
    pub fn add_word(&mut self, yomi: &str, surface: &str) -> bool {
        if yomi.is_empty() || surface.is_empty() {
            return false;
        }
        let surfaces = self.dict.entry(yomi.to_string()).or_default();
        if surfaces.iter().any(|it| it == surface) {
            return false;
        }
        surfaces.push(surface.to_string());

        let mut kana_trie = self.kana_trie.lock().unwrap();
        if !kana_trie.contains(yomi) {
            kana_trie.update(yomi);
        }
        self.need_save = true;
        true
    }

    /// 登録した単語を消す。学習した内容は残る。登録されていなければ `false` を返す。
    pub fn remove_word(&mut self, yomi: &str, surface: &str) -> bool {
        let Some(surfaces) = self.dict.get_mut(yomi) else {
            return false;
        };
        let len = surfaces.len();
        surfaces.retain(|it| it != surface);
        if surfaces.len() == len {
            return false;
        }
        if surfaces.is_empty() {
            self.dict.remove(yomi);
        }
        self.remove_unused_yomi(yomi);
        self.need_save = true;
        true
    }

    /// その読みの単語がもうなければ、その読みで区切ることをやめる
    fn remove_unused_yomi(&self, yomi: &str) {
        let is_used = self.dict.contains_key(yomi)
            || self
                .unigram_user_stats
                .word_count
                .keys()
                .any(|key| possible_yomis(key).any(|it| it == yomi));
        if !is_used {
            self.kana_trie.lock().unwrap().remove(yomi);
        }
    }

    pub fn write_user_files(&mut self) -> Result<()> {
        if self.need_save {
            info!(
                "Saving user stats file: unigram={:?},{}, bigram={:?},{}, skip_bigram={:?},{}",
                self.unigram_path,
                self.unigram_user_stats.word_count.len(),
                self.bigram_path,
                self.bigram_user_stats.word_count.len(),
                self.skip_bigram_path,
                self.skip_bigram_user_stats.word_count.len(),
            );

            // 読み込めなかったファイルを別名で残せなければ、上書きせずにエラーを返す
            while let Some(path) = self.unreadable_v2_paths.last() {
                let path = Path::new(path);
                if path.try_exists()? {
                    let kept = set_aside(path)?;
                    warn!("Kept unreadable user data as {}", kept.display());
                }
                self.unreadable_v2_paths.pop();
            }

            if let Some(key) = &self.encryption_key {
                // v2 暗号化形式で保存
                if let Some(path) = &self.unigram_v2_path {
                    write_user_stats_file_v2(path, key, &self.unigram_user_stats.word_count)?;
                }
                if let Some(path) = &self.bigram_v2_path {
                    write_user_stats_file_v2(path, key, &self.bigram_user_stats.word_count)?;
                }
                if let Some(path) = &self.skip_bigram_v2_path {
                    write_user_stats_file_v2(path, key, &self.skip_bigram_user_stats.word_count)?;
                }
                // 変更がなければ書かない。予測を使わない環境でファイルを作ったり、
                // ユーザーが消したファイルを元に戻したりしないため
                if let Some(path) = &self.phrase_history_v2_path
                    && self.phrase_history_changed
                {
                    write_user_entries_v2(path, key, &self.phrase_history.entries())?;
                    self.phrase_history_changed = false;
                }
            } else {
                // v1 テキスト形式で保存（鍵なしの場合）
                if let Some(unigram_path) = &self.unigram_path {
                    write_user_stats_file(unigram_path, &self.unigram_user_stats.word_count)?;
                }
                if let Some(bigram_path) = &self.bigram_path {
                    write_user_stats_file(bigram_path, &self.bigram_user_stats.word_count)?;
                }
                if let Some(skip_bigram_path) = &self.skip_bigram_path {
                    write_user_stats_file(
                        skip_bigram_path,
                        &self.skip_bigram_user_stats.word_count,
                    )?;
                }
            }

            if let Some(key) = &self.encryption_key {
                if let Some(path) = &self.dict_v2_path {
                    write_user_dict_v2(path, key, &self.dict)?;
                }
            } else if let Some(dict_path) = &self.dict_path {
                write_skk_dict(dict_path, vec![self.dict.clone().into_iter().collect()])?;
            }

            self.need_save = false;
        }

        Ok(())
    }

    pub fn get_unigram_cost(&self, node: &WordNode) -> Option<f32> {
        self.unigram_user_stats.get_cost(node.key())
    }

    pub fn get_bigram_cost(&self, node1: &WordNode, node2: &WordNode) -> Option<f32> {
        self.bigram_cost(self.pair_words(node1), self.pair_words(node2))
    }

    /// 単語ペアのコストを引くための番号を調べる。同じ単語を何度も引くときは、結果を使い回す。
    pub(crate) fn pair_words(&self, node: &WordNode) -> PairWords {
        PairWords {
            bigram: self.bigram_user_stats.word(node.key()),
            skip_bigram: self.skip_bigram_user_stats.word(node.key()),
        }
    }

    #[inline]
    pub(crate) fn bigram_cost(&self, words1: PairWords, words2: PairWords) -> Option<f32> {
        self.bigram_user_stats
            .get_cost(words1.bigram, words2.bigram)
    }

    #[inline]
    pub(crate) fn skip_bigram_cost(&self, words1: PairWords, words2: PairWords) -> Option<f32> {
        self.skip_bigram_user_stats
            .get_cost(words1.skip_bigram, words2.skip_bigram)
    }
}

/// 学習データのキー「表記/読み」の、読みかもしれない部分をすべて返す。
///
/// 「TCP/IP/てぃーしーぴー」と「大晦日/12/31」のように、「/」は表記にも読みにも入るので、キーだけでは
/// 区切りが決まらない。読みは文節を区切る手がかりに使うだけで、余分にあっても変換の候補は増えないので、
/// 1 つに決めない。
fn possible_yomis(key: &str) -> impl Iterator<Item = &str> {
    (key.match_indices('/'))
        .filter(|(i, _)| *i > 0)
        .map(|(i, _)| &key[i + 1..])
        .filter(|it| !it.is_empty())
}

#[cfg(test)]
mod tests {
    use log::LevelFilter;

    use super::*;

    #[test]
    fn test_record_entries() {
        let _ = env_logger::builder()
            .filter_level(LevelFilter::Trace)
            .is_test(true)
            .try_init();

        let mut user_data = UserData::default();
        let cost1 = user_data.get_unigram_cost(&WordNode::new(
            0,
            "アグリゲーション",
            "あぐりげーしょん",
            None,
            false,
        ));
        assert_eq!(cost1, None);
        user_data.record_entries(&[Candidate::new(
            "あぐりげーしょん",
            "アグリゲーション",
            0_f32,
        )]);
        let cost2 = user_data
            .get_unigram_cost(&WordNode::new(
                0,
                "アグリゲーション",
                "あぐりげーしょん",
                None,
                false,
            ))
            .unwrap();
        user_data.record_entries(&[Candidate::new(
            "あぐりげーしょん",
            "アグリゲーション",
            0_f32,
        )]);
        let cost3 = user_data
            .get_unigram_cost(&WordNode::new(
                0,
                "アグリゲーション",
                "あぐりげーしょん",
                None,
                false,
            ))
            .unwrap();
        info!("{}, {}", cost2, cost3);
        assert!(cost2 > cost3);
    }

    #[test]
    fn test_record_entries_records_bos_eos_bigram() {
        let mut user_data = UserData::default();
        // 「互換」を確定
        user_data.record_entries(&[Candidate::new("ごかん", "互換", 0.0)]);

        // BOS→互換 のユーザー bigram が記録されていること
        let bos_node = WordNode::create_bos();
        let gokan_node = WordNode::new(0, "互換", "ごかん", None, false);
        let bos_cost = user_data.get_bigram_cost(&bos_node, &gokan_node);
        assert!(
            bos_cost.is_some(),
            "BOS→互換 のユーザー bigram が記録されていない"
        );

        // 互換→EOS のユーザー bigram も記録されていること
        let eos_node = WordNode::create_eos(6);
        let eos_cost = user_data.get_bigram_cost(&gokan_node, &eos_node);
        assert!(
            eos_cost.is_some(),
            "互換→EOS のユーザー bigram が記録されていない"
        );
    }

    /// 忘れた単語を含む学習データだけが消え、最初から学習していないのと同じ状態になる
    #[test]
    fn test_forget() {
        let word = |yomi: &str, surface: &str| Candidate::new(yomi, surface, 0.0);
        let others = [word("ごかん", "互換"), word("せい", "性")];
        let sentence = [
            word("わたし", "私"),
            word("の", "の"),
            word("ごかん", "五感"),
            word("を", "を"),
            word("つかう", "使う"),
        ];

        let mut user_data = UserData::default();
        user_data.record_entries(&others);
        for _ in 0..3 {
            user_data.record_entries(&sentence);
        }
        user_data.need_save = false;

        // 表記か読みが違えば、何も消さない
        assert!(!user_data.forget(&word("ごかん", "語幹")));
        assert!(!user_data.forget(&word("ごかんかく", "五感")));
        assert!(!user_data.need_save);

        assert!(user_data.forget(&word("ごかん", "五感")));
        assert!(user_data.need_save);
        assert!(
            !user_data.forget(&word("ごかん", "五感")),
            "もう残っていない"
        );

        let unigram = &user_data.unigram_user_stats.word_count;
        let bigram = &user_data.bigram_user_stats.word_count;
        let skip_bigram = &user_data.skip_bigram_user_stats.word_count;
        for key in unigram
            .keys()
            .chain(bigram.keys())
            .chain(skip_bigram.keys())
        {
            assert!(!key.contains("五感"), "{key}");
        }
        assert_eq!(unigram["を/を"], 3);
        assert_eq!(bigram["私/わたし\tの/の"], 3);
        assert_eq!(bigram["を/を\t使う/つかう"], 3);
        assert_eq!(skip_bigram["の/の\tを/を"], 3);
        assert_eq!(unigram["互換/ごかん"], 1);
        // 「互換」が残っているので、読みも残る
        assert!(user_data.kana_trie.lock().unwrap().contains("ごかん"));

        // コストは、残った学習データを読み込み直したときと同じになる
        let entries = |it: &FxHashMap<String, u32>| it.clone().into_iter().collect::<Vec<_>>();
        let reloaded = UserData {
            unigram_user_stats: build_unigram_stats(entries(unigram)),
            bigram_user_stats: build_bigram_stats(entries(bigram)),
            skip_bigram_user_stats: build_skip_bigram_stats(entries(skip_bigram)),
            ..Default::default()
        };
        let nodes = [
            WordNode::create_bos(),
            WordNode::new(0, "互換", "ごかん", None, false),
            WordNode::new(0, "五感", "ごかん", None, false),
            WordNode::new(0, "を", "を", None, false),
            WordNode::new(0, "使う", "つかう", None, false),
        ];
        for node1 in &nodes {
            assert_eq!(
                user_data.get_unigram_cost(node1),
                reloaded.get_unigram_cost(node1)
            );
            for node2 in &nodes {
                let cost = |data: &UserData| {
                    let (words1, words2) = (data.pair_words(node1), data.pair_words(node2));
                    (
                        data.bigram_cost(words1, words2),
                        data.skip_bigram_cost(words1, words2),
                    )
                };
                assert_eq!(cost(&user_data), cost(&reloaded));
            }
        }

        // もう一度確定すれば、1 回目から数え直す
        user_data.record_entries(&[word("ごかん", "五感")]);
        let bigram = &user_data.bigram_user_stats.word_count;
        assert_eq!(bigram["__BOS__/__BOS__\t五感/ごかん"], 1);
        assert_eq!(user_data.unigram_user_stats.word_count["五感/ごかん"], 1);
    }

    #[test]
    fn test_forget_compound_word() {
        let compound = Candidate {
            compound_word: true,
            ..Candidate::new("あかざかな", "赤座仮名", 0.0)
        };
        let mut user_data = UserData::default();
        for _ in 0..2 {
            user_data.record_entries(std::slice::from_ref(&compound));
        }
        assert!(user_data.forget(&compound));
        assert!(user_data.dict.is_empty());
        assert!(!user_data.kana_trie.lock().unwrap().contains("あかざかな"));
    }

    #[test]
    fn test_add_and_remove_word() {
        let has_yomi = |data: &UserData| data.kana_trie.lock().unwrap().contains("あかざ");
        let mut user_data = UserData::default();

        assert!(user_data.add_word("あかざ", "藜"));
        assert!(user_data.need_save);
        assert!(!user_data.add_word("あかざ", "藜"), "重ねて登録しない");
        assert!(user_data.add_word("あかざ", "赤座"));
        assert_eq!(user_data.dict["あかざ"], ["藜", "赤座"]);
        assert!(has_yomi(&user_data));

        assert!(user_data.remove_word("あかざ", "藜"));
        assert!(!user_data.remove_word("あかざ", "藜"));
        assert!(has_yomi(&user_data));
        assert!(user_data.remove_word("あかざ", "赤座"));
        assert!(user_data.dict.is_empty());
        assert!(!has_yomi(&user_data));

        // 学習した内容があれば、読みは残る
        user_data.add_word("あかざ", "藜");
        user_data.record_entries(&[Candidate::new("あかざ", "藜", 0.0)]);
        assert!(user_data.remove_word("あかざ", "藜"));
        assert!(has_yomi(&user_data));

        assert!(!user_data.add_word("", "藜"));
        assert!(!user_data.add_word("あかざ", ""));
    }

    /// 数字で入力した単語は、数をまとめて学習しているので、まとめて忘れる
    #[test]
    fn test_forget_numeric_word() {
        let mut user_data = UserData::default();
        user_data.record_entries(&[Candidate::new("3だい", "3台", 0.0)]);
        assert!(user_data.forget(&Candidate::new("5だい", "5台", 0.0)));
        assert!(user_data.unigram_user_stats.word_count.is_empty());
        assert!(user_data.bigram_user_stats.word_count.is_empty());
    }

    /// ユーザーが「互換」を多く選択した場合、「五感」よりBOS bigram コストが低くなること
    #[test]
    fn test_bos_bigram_reflects_user_preference() {
        let mut user_data = UserData::default();
        // 「互換」を5回、「五感」を2回確定
        for _ in 0..5 {
            user_data.record_entries(&[Candidate::new("ごかん", "互換", 0.0)]);
        }
        for _ in 0..2 {
            user_data.record_entries(&[Candidate::new("ごかん", "五感", 0.0)]);
        }

        let bos_node = WordNode::create_bos();
        let gokan_node = WordNode::new(0, "互換", "ごかん", None, false);
        let gokan2_node = WordNode::new(0, "五感", "ごかん", None, false);

        let cost_gokan = user_data.get_bigram_cost(&bos_node, &gokan_node).unwrap();
        let cost_gokan2 = user_data.get_bigram_cost(&bos_node, &gokan2_node).unwrap();

        assert!(
            cost_gokan < cost_gokan2,
            "BOS→互換({}) のコストが BOS→五感({}) より低くなるべき",
            cost_gokan,
            cost_gokan2
        );
    }

    #[test]
    fn test_counter_learning_generalizes_across_numbers() {
        let mut user_data = UserData::default();
        user_data.record_entries(&[Candidate::new("3しゅうかん", "3週間", 0.0)]);

        let learned =
            user_data.get_unigram_cost(&WordNode::new(0, "3週間", "3しゅうかん", None, false));
        assert!(learned.is_some());

        let generalized =
            user_data.get_unigram_cost(&WordNode::new(0, "516週間", "516しゅうかん", None, false));
        assert!(generalized.is_some());
    }

    /// 数の表記の選択を、ほかの数にも使う
    #[test]
    fn test_learn_number_style() {
        let cost = |user_data: &UserData, surface| {
            user_data.get_unigram_cost(&WordNode::new(0, surface, "5にん", None, false))
        };
        for (chosen, same, others) in [
            ("3人", "5人", ["５人", "五人"]),
            ("３人", "５人", ["5人", "五人"]),
            ("三人", "五人", ["5人", "５人"]),
        ] {
            let mut user_data = UserData::default();
            user_data.record_entries(&[Candidate::new("3にん", chosen, 0.0)]);
            assert!(cost(&user_data, same).is_some(), "{chosen}");
            for other in others {
                assert!(cost(&user_data, other).is_none(), "{chosen} {other}");
            }
            assert!(user_data.forget(&Candidate::new("5にん", same, 0.0)));
            assert!(cost(&user_data, same).is_none());
        }
    }

    /// かな数詞の読みで確定した助数詞は <NUM> 汎化しない。
    /// 「2台/にだい」を一度学習しただけで「せんだい→1000台」が「仙台」を押しのける退行を防ぐ。
    #[test]
    fn test_kana_counter_learning_does_not_generalize() {
        let mut user_data = UserData::default();
        user_data.record_entries(&[Candidate::new("にだい", "2台", 0.0)]);

        // 学習したリテラルそのものは効く
        let learned = user_data.get_unigram_cost(&WordNode::new(0, "2台", "にだい", None, false));
        assert!(learned.is_some());

        // 別のかな数詞には波及しない
        let other =
            user_data.get_unigram_cost(&WordNode::new(0, "1000台", "せんだい", None, false));
        assert!(other.is_none());
        let other_bigram = user_data.get_bigram_cost(
            &WordNode::create_bos(),
            &WordNode::new(0, "1000台", "せんだい", None, false),
        );
        assert!(other_bigram.is_none());

        // 数字入力の読みにも波及しない（汎化キーは数字入力時のみ記録される）
        let digits = user_data.get_unigram_cost(&WordNode::new(0, "5台", "5だい", None, false));
        assert!(digits.is_none());
    }

    /// 数字入力の読みで確定した助数詞は、数字入力の他の数値には汎化するが、
    /// かな数詞の読みには波及しない。
    #[test]
    fn test_digit_counter_learning_does_not_affect_kana_reading() {
        let mut user_data = UserData::default();
        user_data.record_entries(&[Candidate::new("2だい", "2台", 0.0)]);

        let generalized =
            user_data.get_unigram_cost(&WordNode::new(0, "5台", "5だい", None, false));
        assert!(generalized.is_some());

        let kana = user_data.get_unigram_cost(&WordNode::new(0, "1000台", "せんだい", None, false));
        assert!(kana.is_none());
    }

    #[test]
    fn test_v1_to_v2_migration() {
        use crate::user_side_data::user_stats_utils::write_user_stats_file;
        use tempfile::TempDir;

        let tmpdir = TempDir::new().unwrap();
        let dir = tmpdir.path();

        // v1 ファイルを作成
        let unigram_v1 = dir.join("unigram.v1.txt").to_str().unwrap().to_string();
        let bigram_v1 = dir.join("bigram.v1.txt").to_str().unwrap().to_string();
        let skip_bigram_v1 = dir.join("skip_bigram.v1.txt").to_str().unwrap().to_string();
        let dict_path = dir
            .join("compound_dict.v1.txt")
            .to_str()
            .unwrap()
            .to_string();

        let unigram_v2 = dir.join("unigram.v2.bin").to_str().unwrap().to_string();
        let bigram_v2 = dir.join("bigram.v2.bin").to_str().unwrap().to_string();
        let skip_bigram_v2 = dir.join("skip_bigram.v2.bin").to_str().unwrap().to_string();
        let dict_v2 = dir
            .join("compound_dict.v2.bin")
            .to_str()
            .unwrap()
            .to_string();

        let mut wc: FxHashMap<String, u32> = FxHashMap::default();
        wc.insert("渡し/わたし".to_string(), 3);
        write_user_stats_file(&unigram_v1, &wc).unwrap();
        write_user_stats_file(&bigram_v1, &FxHashMap::default()).unwrap();
        write_user_stats_file(&skip_bigram_v1, &FxHashMap::default()).unwrap();

        let key = [0x42u8; 32];

        // v2 ファイルがないので v1 からロードされる
        let mut user_data = UserData::load(
            &unigram_v1,
            &bigram_v1,
            &skip_bigram_v1,
            &dict_path,
            &unigram_v2,
            &bigram_v2,
            &skip_bigram_v2,
            &dict_v2,
            Some(&key),
        );

        // 保存すると v2 形式で書き出される
        user_data.need_save = true;
        user_data.write_user_files().unwrap();

        // v2 ファイルが作成されていること
        assert!(
            Path::new(&unigram_v2).exists(),
            "v2 unigram file should exist"
        );

        // v2 から再読み込みできること
        let user_data2 = UserData::load(
            &unigram_v1,
            &bigram_v1,
            &skip_bigram_v1,
            &dict_path,
            &unigram_v2,
            &bigram_v2,
            &skip_bigram_v2,
            &dict_v2,
            Some(&key),
        );
        let cost = user_data2.get_unigram_cost(&WordNode::new(0, "渡し", "わたし", None, false));
        assert!(
            cost.is_some(),
            "v2 から読み込んだデータでコストが取得できるべき"
        );
    }

    fn load_from_dir(dir: &Path, key: &[u8]) -> UserData {
        let path = |name: &str| dir.join(name).to_str().unwrap().to_string();
        UserData::load(
            &path("unigram.v1.txt"),
            &path("bigram.v1.txt"),
            &path("skip_bigram.v1.txt"),
            &path("compound_dict.v1.txt"),
            &path("unigram.v2.bin"),
            &path("bigram.v2.bin"),
            &path("skip_bigram.v2.bin"),
            &path("compound_dict.v2.bin"),
            Some(key),
        )
    }

    /// 鍵が変わって読み込めなくなった学習データは、保存しても消えず、別名で残る
    #[test]
    fn test_keep_unreadable_v2_files_on_save() {
        const FILES: [&str; 4] = [
            "unigram.v2.bin",
            "bigram.v2.bin",
            "skip_bigram.v2.bin",
            "compound_dict.v2.bin",
        ];
        let tmpdir = tempfile::TempDir::new().unwrap();
        let dir = tmpdir.path();
        let learn = |key: &[u8], surface: &str| {
            let mut user_data = load_from_dir(dir, key);
            user_data.record_entries(&[Candidate::new("わたし", surface, 0_f32)]);
            user_data.write_user_files().unwrap();
        };
        let read_all = |suffix: &str| {
            FILES.map(|name| std::fs::read(dir.join(format!("{name}{suffix}"))).unwrap())
        };

        learn(&[1u8; 32], "渡し");
        let first = read_all("");

        // 読み込んだだけでは、ファイルを動かさない
        load_from_dir(dir, &[2u8; 32]);
        assert_eq!(read_all(""), first);

        learn(&[2u8; 32], "私");
        assert_eq!(read_all(".unreadable"), first);
        let second = read_all("");

        // 2 回目も、前に残したファイルを上書きしない
        learn(&[3u8; 32], "わたし");
        assert_eq!(read_all(".unreadable"), first);
        assert_eq!(read_all(".unreadable.1"), second);

        // 読み込めたときは、別名のファイルを増やさない
        learn(&[3u8; 32], "わたし");
        assert!(!dir.join("unigram.v2.bin.unreadable.2").exists());
    }

    /// 予測に使う語句は、覚えたときだけファイルを作り、読み込み直しても使える
    #[test]
    fn test_phrase_history_file() {
        let tmpdir = tempfile::TempDir::new().unwrap();
        let dir = tmpdir.path();
        let path = dir.join("phrase_history.v2.bin");
        let load = |key: &[u8]| {
            let mut user_data = load_from_dir(dir, key);
            user_data.load_phrase_history(path.to_str().unwrap());
            user_data
        };
        let words = [
            Candidate::new("おせわ", "お世話", 0.0),
            Candidate::new("に", "に", 0.0),
        ];
        let prefixes = ["おせ".to_string()];
        let key = [1u8; 32];

        let mut user_data = load(&key);
        user_data.record_entries(&words);
        user_data.write_user_files().unwrap();
        assert!(!path.exists());

        user_data.record_phrase(&words);
        assert!(user_data.need_save);
        user_data.write_user_files().unwrap();
        assert_eq!(load(&key).predict(&prefixes, 3), [words.to_vec()]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        // ファイルを消したら、語句を覚えない限り元に戻さない
        let backup = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        user_data.record_entries(&words);
        user_data.write_user_files().unwrap();
        assert!(!path.exists());
        std::fs::write(&path, backup).unwrap();

        // 鍵が変わって読み込めなくなっても、上書きせずに残す
        let mut other = load(&[2u8; 32]);
        assert!(other.predict(&prefixes, 3).is_empty());
        other.record_entries(&words);
        other.write_user_files().unwrap();
        assert!(!path.exists());
        std::fs::rename(dir.join("phrase_history.v2.bin.unreadable"), &path).unwrap();

        // 忘れたことも保存する
        let mut user_data = load(&key);
        assert!(user_data.forget_phrase(&words));
        assert!(!user_data.forget_phrase(&words));
        assert!(user_data.need_save);
        user_data.write_user_files().unwrap();
        assert!(load(&key).predict(&prefixes, 3).is_empty());

        // 単語を忘れたら、その単語を含む語句も出さない
        user_data.record_phrase(&words);
        assert!(user_data.forget(&words[0]));
        assert!(user_data.predict(&prefixes, 3).is_empty());
    }

    /// 予測に使う語句は、暗号化せずに保存することがない
    #[test]
    fn test_phrase_history_is_encrypted() {
        let tmpdir = tempfile::TempDir::new().unwrap();
        let path = tmpdir.path().join("phrase_history.v2.bin");
        let save = |encryption_key: Option<Vec<u8>>| {
            let mut user_data = UserData {
                encryption_key,
                ..Default::default()
            };
            user_data.load_phrase_history(path.to_str().unwrap());
            user_data.record_phrase(&[Candidate::new("おせわ", "お世話", 0.0)]);
            user_data.record_phrase(&[Candidate::new("おせわに", "お世話に", 0.0)]);
            user_data.write_user_files().unwrap();
        };

        // 鍵がなければ、何も書かない
        save(None);
        assert_eq!(std::fs::read_dir(tmpdir.path()).unwrap().count(), 0);

        save(Some(vec![1u8; 32]));
        let data = std::fs::read(&path).unwrap();
        assert!(data.starts_with(b"AKZ\x01"));
        for text in ["お世話", "おせわ"] {
            let text = text.as_bytes();
            assert!(!data.windows(text.len()).any(|it| it == text));
        }
        // 書きかけのファイルなども残らない
        assert_eq!(std::fs::read_dir(tmpdir.path()).unwrap().count(), 1);
    }

    #[test]
    fn test_compound_dict_v2_roundtrip() {
        use tempfile::TempDir;

        let tmpdir = TempDir::new().unwrap();
        let dir = tmpdir.path();

        let unigram_v1 = dir.join("unigram.v1.txt").to_str().unwrap().to_string();
        let bigram_v1 = dir.join("bigram.v1.txt").to_str().unwrap().to_string();
        let skip_bigram_v1 = dir.join("skip_bigram.v1.txt").to_str().unwrap().to_string();
        let dict_path = dir
            .join("compound_dict.v1.txt")
            .to_str()
            .unwrap()
            .to_string();
        let unigram_v2 = dir.join("unigram.v2.bin").to_str().unwrap().to_string();
        let bigram_v2 = dir.join("bigram.v2.bin").to_str().unwrap().to_string();
        let skip_bigram_v2 = dir.join("skip_bigram.v2.bin").to_str().unwrap().to_string();
        let dict_v2 = dir
            .join("compound_dict.v2.bin")
            .to_str()
            .unwrap()
            .to_string();

        let key = [0x42u8; 32];

        // compound_word を含むデータを記録して保存
        let mut user_data = UserData::load(
            &unigram_v1,
            &bigram_v1,
            &skip_bigram_v1,
            &dict_path,
            &unigram_v2,
            &bigram_v2,
            &skip_bigram_v2,
            &dict_v2,
            Some(&key),
        );

        // compound_word を直接追加
        user_data
            .dict
            .entry("ごじょうほう".to_string())
            .or_default()
            .push("ご情報".to_string());
        user_data.need_save = true;
        user_data.write_user_files().unwrap();

        // compound_dict.v2.bin が作成されていること
        assert!(
            Path::new(&dict_v2).exists(),
            "compound_dict.v2.bin should exist"
        );

        // v2 から再読み込みして dict が復元されること
        let user_data2 = UserData::load(
            &unigram_v1,
            &bigram_v1,
            &skip_bigram_v1,
            &dict_path,
            &unigram_v2,
            &bigram_v2,
            &skip_bigram_v2,
            &dict_v2,
            Some(&key),
        );
        assert_eq!(
            user_data2.dict.get("ごじょうほう"),
            Some(&vec!["ご情報".to_string()]),
            "compound_dict が v2 から正しく復元されるべき"
        );
    }

    #[test]
    fn test_legacy_skk_jisyo_user_migration() {
        use crate::dict::skk::write::write_skk_dict;
        use tempfile::TempDir;

        let tmpdir = TempDir::new().unwrap();
        let dir = tmpdir.path();

        // 旧 SKK-JISYO.user にデータを書き込み
        let legacy_path = dir.join("SKK-JISYO.user");
        let mut legacy_dict: FxHashMap<String, Vec<String>> = FxHashMap::default();
        legacy_dict.insert("ごじょうほう".to_string(), vec!["ご情報".to_string()]);
        write_skk_dict(
            legacy_path.to_str().unwrap(),
            vec![legacy_dict.into_iter().collect()],
        )
        .unwrap();

        // compound_dict.v1.txt は存在しない状態で load
        let dict_path = dir
            .join("compound_dict.v1.txt")
            .to_str()
            .unwrap()
            .to_string();
        let dict_v2 = dir
            .join("compound_dict.v2.bin")
            .to_str()
            .unwrap()
            .to_string();
        let unigram_v1 = dir.join("unigram.v1.txt").to_str().unwrap().to_string();
        let bigram_v1 = dir.join("bigram.v1.txt").to_str().unwrap().to_string();
        let skip_bigram_v1 = dir.join("skip_bigram.v1.txt").to_str().unwrap().to_string();
        let unigram_v2 = dir.join("unigram.v2.bin").to_str().unwrap().to_string();
        let bigram_v2 = dir.join("bigram.v2.bin").to_str().unwrap().to_string();
        let skip_bigram_v2 = dir.join("skip_bigram.v2.bin").to_str().unwrap().to_string();

        let user_data = UserData::load(
            &unigram_v1,
            &bigram_v1,
            &skip_bigram_v1,
            &dict_path,
            &unigram_v2,
            &bigram_v2,
            &skip_bigram_v2,
            &dict_v2,
            None,
        );

        // 旧 SKK-JISYO.user からマイグレーションされていること
        assert_eq!(
            user_data.dict.get("ごじょうほう"),
            Some(&vec!["ご情報".to_string()]),
            "旧 SKK-JISYO.user からマイグレーションされるべき"
        );
    }

    /// 空白や「/」を含む語を覚えても、読み直せる。暗号化しないときも同じ
    #[test]
    fn test_words_with_space_and_slash() {
        for key in [None, Some(&[7u8; 32][..])] {
            let dir = tempfile::tempdir().unwrap();
            let path = |name: &str| dir.path().join(name).to_str().unwrap().to_string();
            let load = || {
                UserData::load(
                    &path("unigram.v1.txt"),
                    &path("bigram.v1.txt"),
                    &path("skip_bigram.v1.txt"),
                    &path("compound_dict.v1.txt"),
                    &path(UNIGRAM_V2_FILE),
                    &path(BIGRAM_V2_FILE),
                    &path(SKIP_BIGRAM_V2_FILE),
                    &path(COMPOUND_DICT_V2_FILE),
                    key,
                )
            };
            let words = [
                Candidate::new("にゅーよーく", "New York", 0.0),
                Candidate::new("てぃーしーぴー", "TCP/IP", 0.0),
                Candidate::new("くうはく", "\u{3000}", 0.0),
                // 読みだけ、または表記と読みの両方に「/」がある
                Candidate::new("12/31", "大晦日", 0.0),
                Candidate::new("1/2", "1/2", 0.0),
                Candidate::new("/", "/", 0.0),
            ];
            let mut user_data = load();
            user_data.record_entries(&words);
            user_data.add_word("あんどおあ", "and/or");
            user_data.write_user_files().unwrap();

            let loaded = load();
            for word in &words {
                let node = WordNode::new(0, &word.surface, &word.yomi, None, false);
                assert!(loaded.get_unigram_cost(&node).is_some(), "{word:?}");
                assert!(loaded.kana_trie.lock().unwrap().contains(&word.yomi));
            }
            assert_eq!(loaded.dict["あんどおあ"], ["and/or"]);

            // 登録を消しても、学習した語の読みは残る。どちらもなくなれば消える
            let mut loaded = loaded;
            loaded.add_word("12/31", "年末");
            loaded.remove_word("12/31", "年末");
            assert!(loaded.kana_trie.lock().unwrap().contains("12/31"));
            loaded.forget(&words[3]);
            assert!(!loaded.kana_trie.lock().unwrap().contains("12/31"));
        }
    }
}

/// 学習と保存を、ランダムな順番で繰り返して確かめる
#[cfg(test)]
mod random_tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;
    use proptest::sample::select;

    use super::*;

    #[derive(Clone, Debug)]
    enum Operation {
        Learn(Vec<Candidate>, Vec<Candidate>),
        LearnPhrase(Vec<Candidate>),
        Forget(Candidate),
        ForgetPhrase(Vec<Candidate>),
        AddWord(String, String),
        RemoveWord(String, String),
        SaveAndLoad,
    }

    fn word() -> impl Strategy<Value = Candidate> {
        let words = [
            ("きょう", "今日"),
            ("きょう", "京"),
            ("は", "は"),
            ("わたしの", "私の"),
            ("3かい", "3回"),
            ("4かい", "四階"),
            ("3", "３"),
            ("。", "。"),
            ("にゅーよーく", "New York"),
            ("くうはく", "\u{3000}"),
            ("てぃーしーぴー", "TCP/IP"),
            ("かお", "(;_;)"),
            ("12/31", "大晦日"),
            ("1/2", "1/2"),
            ("ひくいち", "C#\"\\"),
        ];
        (select(words.to_vec()), prop::bool::weighted(0.2)).prop_map(
            |((yomi, surface), compound)| Candidate {
                compound_word: compound,
                ..Candidate::new(yomi, surface, 0.0)
            },
        )
    }

    fn words() -> impl Strategy<Value = Vec<Candidate>> {
        prop::collection::vec(word(), 0..5)
    }

    fn operation() -> impl Strategy<Value = Operation> {
        prop_oneof![
            4 => (words(), words()).prop_map(|(words, context)| Operation::Learn(words, context)),
            2 => words().prop_map(Operation::LearnPhrase),
            2 => word().prop_map(Operation::Forget),
            1 => words().prop_map(Operation::ForgetPhrase),
            1 => word().prop_map(|it| Operation::AddWord(it.yomi, it.surface)),
            1 => word().prop_map(|it| Operation::RemoveWord(it.yomi, it.surface)),
            1 => Just(Operation::SaveAndLoad),
        ]
    }

    fn load(dir: &Path, key: Option<&[u8]>) -> UserData {
        let path = |name: &str| dir.join(name).to_str().unwrap().to_string();
        let mut user_data = UserData::load(
            &path("unigram.v1.txt"),
            &path("bigram.v1.txt"),
            &path("skip_bigram.v1.txt"),
            &path("compound_dict.v1.txt"),
            &path(UNIGRAM_V2_FILE),
            &path(BIGRAM_V2_FILE),
            &path(SKIP_BIGRAM_V2_FILE),
            &path(COMPOUND_DICT_V2_FILE),
            key,
        );
        user_data.load_phrase_history(&path(PHRASE_HISTORY_V2_FILE));
        user_data
    }

    /// 覚えている内容を、比べられる形にする
    fn contents(user_data: &UserData, has_phrases: bool) -> Vec<String> {
        let counts = |name: &str, counts: &FxHashMap<String, u32>| {
            let mut lines: Vec<_> = (counts.iter())
                .map(|(key, count)| format!("{name} {key:?} {count}"))
                .collect();
            lines.sort();
            lines
        };
        let mut lines = counts("unigram", &user_data.unigram_user_stats.word_count);
        lines.extend(counts("bigram", &user_data.bigram_user_stats.word_count));
        lines.extend(counts("skip", &user_data.skip_bigram_user_stats.word_count));
        let dict: BTreeSet<_> = (user_data.dict.iter())
            .flat_map(|(yomi, surfaces)| surfaces.iter().map(move |it| format!("{yomi} {it:?}")))
            .collect();
        lines.extend(dict);
        if has_phrases {
            lines.extend(
                (user_data.phrase_history.entries().iter()).map(|it| format!("phrase {it:?}")),
            );
        }
        // 学習した語と登録した語は、どれも読みで区切れる。「3かい」のような数の読みは、
        // 学習データがなくても区切れるので、比べない
        let kana_trie = user_data.kana_trie.lock().unwrap();
        for yomi in [
            "きょう",
            "にゅーよーく",
            "くうはく",
            "てぃーしーぴー",
            "12/31",
            "1/2",
        ] {
            lines.push(format!("{yomi} {}", kana_trie.contains(yomi)));
        }
        // 変換に使うコストは、回数の合計から計算する
        for (surface, yomi) in [("今日", "きょう"), ("3回", "3かい")] {
            let node = WordNode::new(0, surface, yomi, None, false);
            lines.push(format!("{:?}", user_data.get_unigram_cost(&node)));
            lines.push(format!("{:?}", user_data.get_bigram_cost(&node, &node)));
        }
        lines
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

        /// 保存して読み直しても、覚えている内容は変わらない。暗号化しないときも同じ
        #[test]
        fn random_user_data_survives_save_and_load(
            operations in prop::collection::vec(operation(), 0..12),
            encrypted: bool,
        ) {
            let dir = tempfile::tempdir().unwrap();
            let key = encrypted.then_some(&[7u8; 32][..]);
            let mut user_data = load(dir.path(), key);
            for operation in operations.into_iter().chain([Operation::SaveAndLoad]) {
                match operation {
                    Operation::Learn(words, context) => {
                        user_data.record_entries_with_context(&words, &LeftContext::new(&context));
                    }
                    Operation::LearnPhrase(words) => user_data.record_phrase(&words),
                    Operation::Forget(word) => {
                        user_data.forget(&word);
                        prop_assert!(!user_data.forget(&word), "忘れた語が残っている: {:?}", word);
                    }
                    Operation::ForgetPhrase(words) => {
                        user_data.forget_phrase(&words);
                    }
                    Operation::AddWord(yomi, surface) => {
                        user_data.add_word(&yomi, &surface);
                    }
                    Operation::RemoveWord(yomi, surface) => {
                        user_data.remove_word(&yomi, &surface);
                    }
                    Operation::SaveAndLoad => {
                        let expected = contents(&user_data, encrypted);
                        user_data.write_user_files().unwrap();
                        prop_assert_eq!(&contents(&user_data, encrypted), &expected);
                        // 暗号化しないときは、予測に使う語句を保存しない
                        user_data = load(dir.path(), key);
                        prop_assert_eq!(&contents(&user_data, encrypted), &expected);
                    }
                }
            }
        }
    }
}
