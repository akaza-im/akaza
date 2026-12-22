//! 本物の ibus-daemon 経由で、キー入力から確定文字列までを確かめる E2E テスト
//!
//! 必要なのは `ibus-daemon` と `dbus-daemon` だけで、画面 (X11) は使わない。
//! どちらも専用のものを一時ディレクトリで起動するので、普段使っている IBus や
//! 学習データには触らない。

mod conversion_test;
mod ibus_client;
mod test_harness;
