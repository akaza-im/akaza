use std::process::Command;

use anyhow::{Context, Result, ensure};
use gtk4::gio::prelude::*;
use gtk4::gio::{BusType, Cancellable, DBusCallFlags, bus_get_sync};
use log::info;

const FCITX5_TIMEOUT_MSEC: i32 = 10_000;

/// 設定を使っているインプットメソッドフレームワーク
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framework {
    IBus,
    Fcitx5,
}

impl Framework {
    /// コマンドライン引数から決める。fcitx5 のメニューは `--fcitx5` を付けて起動する。
    pub fn from_args(mut args: impl Iterator<Item = String>) -> Self {
        if args.any(|it| it == "--fcitx5") {
            Self::Fcitx5
        } else {
            Self::IBus
        }
    }

    /// 保存した設定を読み直させる
    pub fn reload(self) -> Result<()> {
        match self {
            // エンジンに読み直す機能はないので、起動し直す
            Self::IBus => {
                let output = Command::new("ibus")
                    .arg("restart")
                    .output()
                    .context("Failed to execute `ibus restart`")?;
                let stderr = String::from_utf8_lossy(&output.stderr);
                ensure!(output.status.success(), "ibus restart failed: {stderr}");
            }
            Self::Fcitx5 => {
                bus_get_sync(BusType::Session, Cancellable::NONE)?.call_sync(
                    Some("org.fcitx.Fcitx5"),
                    "/controller",
                    "org.fcitx.Fcitx.Controller1",
                    "ReloadAddonConfig",
                    Some(&("akaza",).to_variant()),
                    None,
                    DBusCallFlags::NO_AUTO_START,
                    FCITX5_TIMEOUT_MSEC,
                    Cancellable::NONE,
                )?;
            }
        }
        info!("Reloaded the config: {self:?}");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_from_args() {
        let from = |args: &[&str]| Framework::from_args(args.iter().map(|it| it.to_string()));
        assert_eq!(from(&["akaza-conf"]), Framework::IBus);
        assert_eq!(from(&["akaza-conf", "--fcitx5"]), Framework::Fcitx5);
    }
}
