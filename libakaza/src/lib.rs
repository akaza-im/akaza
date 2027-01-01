#![allow(dead_code)]

mod atomic_file;
#[cfg(any(test, fuzzing))]
pub mod broken_data;
pub mod config;
pub mod corpus;
pub mod cost;
pub mod dict;
pub mod emoji;
pub mod engine;
pub mod extend_clause;
pub mod graph;
pub mod kana_kanji;
pub mod kana_trie;
pub mod kansuji;
mod katakana;
pub mod keymap;
pub mod left_context;
pub mod lm;
pub mod numeric_counter;
pub(crate) mod resource;
pub mod romkan;
pub mod search_result;
pub mod typo;
pub mod user_side_data;
pub(crate) mod xdg_dirs;
