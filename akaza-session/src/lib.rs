//! キー入力から表示内容と確定文字列を決める、入力状態の管理。
//!
//! IBus などの入力メソッドフレームワークには依存しない。フレームワークごとの処理は
//! [`Frontend`] を実装して受け持つ。設計の経緯は `docs/adr/0013-extract-session-crate.md`。

pub mod candidate_list;
pub mod commands;
pub mod frontend;
pub mod input_mode;
pub mod key;
pub mod keymap;
pub mod session;
mod state;
pub mod user_dict;

pub use candidate_list::CandidateList;
pub use frontend::{Frontend, Preedit};
pub use session::Session;
