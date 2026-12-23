//! fcitx5 の C++ アドオン (`addon/`) から呼ばれる C API。
//!
//! 宣言は `addon/akaza.h` にある。どの関数も fcitx5 のメインスレッドから呼ぶこと。
//! 設計の経緯は `docs/adr/0014-fcitx5-addon.md`。

mod ffi;
mod host;
mod logger;
mod user_data_saver;
