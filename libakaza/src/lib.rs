#![allow(dead_code)]

pub mod config;
pub mod consonant;
pub mod corpus;
pub mod cost;
pub mod dict;
pub mod engine;
pub mod extend_clause;
pub mod graph;
pub mod kana_kanji;
pub mod kana_trie;
pub mod kansuji;
pub mod keymap;
pub mod lm;
pub mod numeric_counter;
pub(crate) mod resource;
pub mod romkan;
pub mod search_result;
mod trie_cache;
pub mod user_side_data;
pub(crate) mod xdg_dirs;
