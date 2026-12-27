//! Linux 版の学習データの読み書きと、暗号鍵の管理。
//!
//! 鍵は、設定 `encryption_key_storage` に従って、鍵ファイルか Secret Service
//! (GNOME Keyring / KWallet) に置く。設計の経緯は `docs/adr/0019-store-key-in-secret-service.md`。

mod key;
mod secret_service;
mod store;

pub use key::find_key;
pub use store::UserDataStore;
