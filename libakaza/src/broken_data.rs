//! 壊れたデータを読ませて、落ちたり止まらなくなったりしないことを確かめる。
//!
//! ディスクの障害や途中で切れたダウンロードで、モデルや辞書の中身が壊れることがある。IME が落ちると
//! 文字を入力できなくなるので、読み込みがエラーになるか、変換の結果が変わるだけで済むようにしておく。
//!
//! 単体テストと `fuzz/` から使う。各関数は、渡されたバイト列を読み込み、読み込めたら一通り使う。結果の正しさは確かめない。

use encoding_rs::{EUC_JP, UTF_8};

use crate::dict::candidates::CandidatesBuilder;
use crate::dict::lexicon::{Lexicon, build as build_lexicon};
use crate::dict::skk::read::parse_skkdict;
use crate::graph::word_node::BOS_TOKEN_KEY;
use crate::kana_kanji::base::KanaKanjiDict;
use crate::kana_trie::base::KanaTrie;
use crate::lm::char_ngram::arpa::Arpa;
use crate::lm::char_ngram::table::{CharNgram, Options, build};
use crate::lm::model_metadata::ModelMetadata;
use crate::lm::ngram_table::{NgramTable, NgramTableBuilder};
use crate::lm::on_memory::on_memory_system_unigram_lm::OnMemorySystemUnigramLM;
use crate::lm::system_unigram_lm::MarisaSystemUnigramLMBuilder;
use crate::user_side_data::v2_codec::{decode_dict, decode_stats, encode_dict, encode_stats};

/// 確かめる対象 1 つ
pub struct Target {
    pub name: &'static str,
    pub check: fn(&[u8]),
    /// 壊す前の、正しいデータの例
    pub samples: fn() -> Vec<Vec<u8>>,
}

pub const TARGETS: [Target; 6] = [
    Target {
        name: "ngram_table",
        check: ngram_table,
        samples: ngram_table_samples,
    },
    Target {
        name: "char_ngram",
        check: char_ngram,
        samples: char_ngram_samples,
    },
    Target {
        name: "arpa",
        check: arpa,
        samples: || vec![ARPA.as_bytes().to_vec()],
    },
    Target {
        name: "skk_dict",
        check: skk_dict,
        samples: skk_dict_samples,
    },
    Target {
        name: "lexicon",
        check: lexicon,
        samples: lexicon_samples,
    },
    Target {
        name: "user_data",
        check: user_data,
        samples: user_data_samples,
    },
];

/// `name` の対象に `data` を読ませる
pub fn check(name: &str, data: &[u8]) {
    let target = TARGETS.iter().find(|it| it.name == name).unwrap();
    (target.check)(data);
}

/// bigram / skip-bigram のモデル
fn ngram_table(data: &[u8]) {
    let Ok(table) = NgramTable::from_bytes(data.to_vec()) else {
        return;
    };
    table.metadata();
    table.min_cost();
    for word_id1 in [-1, 0, 3, 20, 299, 300, 0xff_ffff, i32::MAX] {
        for word_id2 in (-1..32).chain([299, 300, 0xff_ffff, i32::MAX]) {
            table.get(word_id1, word_id2);
        }
    }
    table.iter().take(1000).for_each(drop);
}

/// 文字 n-gram の表
fn char_ngram(data: &[u8]) {
    let Ok(table) = CharNgram::open(data) else {
        return;
    };
    table.counts();
    for text in ["あいうえおかきくけこ", "ここあ漢字いいう", "あああああああ"]
    {
        let mut state = table.begin();
        for c in text.chars() {
            table.step(&mut state, table.char_id(c));
            table.end(&state);
        }
    }
}

/// 文字 n-gram の表の元になる ARPA 形式のテキスト
fn arpa(data: &[u8]) {
    let Ok(arpa) = Arpa::read(data) else {
        return;
    };
    let options = Options {
        prob_bits: 8,
        backoff_bits: 8,
    };
    if let Ok(table) = build(&arpa, &options) {
        char_ngram(&table);
    }
}

/// SKK 辞書
fn skk_dict(data: &[u8]) {
    for encoding in [EUC_JP, UTF_8] {
        let _ = parse_skkdict(&encoding.decode(data).0);
    }
}

/// 辞書キャッシュ
fn lexicon(data: &[u8]) {
    let Ok(lexicon) = Lexicon::from_bytes(data.to_vec()) else {
        return;
    };
    let lm = OnMemorySystemUnigramLM::new(Default::default(), 1, 1);
    for yomi in ["たこ", "かい", "かいそう", "よみ1", "よみ7です", "", "1"] {
        lexicon.get(yomi);
        lexicon.get_scored(yomi, &lm);
        lexicon.common_prefix_search(yomi);
        for surface in ["蛸", "タコ", "回", "表記7", yomi] {
            lexicon.find_score(yomi, surface, &lm);
        }
    }
    for word in [BOS_TOKEN_KEY, "<NUM>回/<NUM>かい", "<NUM>", "「"] {
        lexicon.find_common_word(word);
    }
}

/// 学習データ (復号したもの)
fn user_data(data: &[u8]) {
    let _ = decode_stats(data);
    let _ = decode_dict(data);
}

fn ngram_table_samples() -> Vec<Vec<u8>> {
    let mut builder = NgramTableBuilder::default();
    for (word_id1, len) in [(0, 1), (3, 70), (20, 30)] {
        for i in 0..len {
            builder.add(word_id1, (i * 7 + word_id1) % 300, i as f32 / 10.0);
        }
    }
    vec![builder.build(12.5, &ModelMetadata::default()).unwrap()]
}

/// 欠けのある 3-gram
const ARPA: &str = "\\data\\
ngram 1=6
ngram 2=6
ngram 3=4

\\1-grams:
-1\t<unk>\t0
-99\t<s>\t-0.5
-1.5\t</s>\t0
-0.5\tあ\t-0.25
-1\tい\t-0.5
-2\tう\t-0.25

\\2-grams:
-0.5\t<s> あ\t-0.25
-0.25\tあ い\t0
-1\tあ う\t-0.5
-0.75\tい い\t-0.25
-0.5\tい う\t0
-1\tう </s>\t0

\\3-grams:
-0.5\t<s> あ い
-0.25\tあ い い
-0.75\tい い う
-0.25\tあ う </s>

\\end\\
";

fn char_ngram_samples() -> Vec<Vec<u8>> {
    let options = Options {
        prob_bits: 3,
        backoff_bits: 2,
    };
    vec![build(&Arpa::read(ARPA.as_bytes()).unwrap(), &options).unwrap()]
}

fn skk_dict_samples() -> Vec<Vec<u8>> {
    let text = ";; okuri-ari entries.\n\
        おおk /大/多;注釈/\n\
        いu /言/\n\
        ;; okuri-nasi entries.\n\
        こうえん /公園;park/講演/\n\
        かな /仮名\n";
    vec![text.as_bytes().to_vec(), EUC_JP.encode(text).0.into_owned()]
}

fn lexicon_samples() -> Vec<Vec<u8>> {
    let many: Vec<_> = (0..40)
        .map(|i| (format!("よみ{i}"), format!("表記{}", i % 9)))
        .collect();
    let mut builder = CandidatesBuilder::default();
    builder.add("たこ", ["凧", "蛸", "タコ", "たこ"].into_iter());
    builder.add("かい", ["貝", "回"].into_iter());
    for (yomi, surface) in &many {
        builder.add(yomi, [surface.as_str()].into_iter());
    }
    let open_lm = || {
        let mut lm = MarisaSystemUnigramLMBuilder::default();
        lm.add("蛸/たこ", 1.5);
        lm.add("<NUM>回/<NUM>かい", 3.25);
        lm.add(BOS_TOKEN_KEY, 1.0);
        lm.set_total_words(10).set_unique_words(10);
        lm.build()
    };
    vec![build_lexicon(&builder.build(), open_lm, "key").unwrap()]
}

fn user_data_samples() -> Vec<Vec<u8>> {
    let words = ["私/わたし", "は/は"].map(str::to_string);
    vec![
        encode_stats(&words.clone().map(|word| (word, 3))),
        encode_dict(&[("あかざ".to_string(), words.to_vec())]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 正しいデータの 1 バイトを書き換えたものと、途中で切ったものを、すべて読ませる
    fn check_broken(name: &str) {
        let target = TARGETS.iter().find(|it| it.name == name).unwrap();
        for good in (target.samples)() {
            (target.check)(&good);
            for i in 0..good.len() {
                (target.check)(&good[..i]);
                let mut bytes = good.clone();
                for mask in [0x01, 0x80, 0xff] {
                    bytes[i] = good[i] ^ mask;
                    (target.check)(&bytes);
                }
                // 書き込みの途中で電源が切れると、途中から先が 0 になることがある
                bytes[i..].fill(0);
                (target.check)(&bytes);
            }
        }
    }

    #[test]
    fn broken_ngram_table() {
        check_broken("ngram_table");
    }

    #[test]
    fn broken_char_ngram() {
        check_broken("char_ngram");
    }

    #[test]
    fn broken_arpa() {
        check_broken("arpa");
    }

    #[test]
    fn broken_skk_dict() {
        check_broken("skk_dict");
    }

    #[test]
    fn broken_lexicon() {
        check_broken("lexicon");
    }

    #[test]
    fn broken_user_data() {
        check_broken("user_data");
    }
}
