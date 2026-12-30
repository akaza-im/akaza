//! 文字 n-gram の言語モデル。
//!
//! 変換候補の選び直しに使うための表を作る。今は表を作って確かめるところまでで、変換エンジンからは使っていない。
//! 形式を選んだ理由は `docs/adr/0022-char-ngram-table.md` を参照。

pub mod arpa;
mod bits;
pub mod corpus_text;
mod quantize;
pub mod table;

use unicode_normalization::UnicodeNormalization;

/// 学習データと採点する文字列に共通の正規化。NFKC にして、空白と制御文字を除く
pub fn normalize(s: &str) -> String {
    s.nfkc()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect()
}
