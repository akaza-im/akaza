# fcitx5-akaza

fcitx5 で akaza を使うためのアドオン。入力・変換・候補選択・確定・学習と、メニューが動く。.deb でのインストール方法は[リポジトリの README](../README.md#install-方法) を参照。

設定ファイル、辞書、モデル、学習データは ibus-akaza と同じものを使う。**ibus-akaza と同時には使わないこと。** 学習データは全体を書き出すので、後から保存した方で上書きされる。

## ソースからのビルドとインストール

fcitx5 5.0.11 以降が必要。

```bash
sudo apt install fcitx5 libfcitx5core-dev extra-cmake-modules cmake g++
cmake -S fcitx5-akaza -B target/fcitx5 -DCMAKE_INSTALL_PREFIX=/usr
cmake --build target/fcitx5
sudo cmake --install target/fcitx5
```

ローマ字表・キーマップ・モデルは含まれない。ibus-akaza をインストールしていなければ、リポジトリの直下で `sudo make install-resources install-model` を実行する。

fcitx5 を起動し直し（`fcitx5 -rd`）、fcitx5-configtool で「Akaza」を追加する。メニューには次の項目がある。「ユーザー辞書」と「Akaza の設定」は `akaza-dict` と `akaza-conf` を起動するので、`make` でビルドしてインストールしておく。

- **入力モード**: 切り替えると、入力中の内容は確定する
- **ユーザー辞書**: 編集した内容は、fcitx5 を起動し直すと反映される
- **Akaza の設定**: 「OK」を押すとすぐに反映される

うまく動かないときは、`fcitx5 -r` を端末で実行すると `[akaza]` で始まるログが見られる。

## テスト

デスクトップ環境のセットアップ、手動テストの確認項目、トラブルシューティングは [動作確認手順](TESTING.md) を参照。

本物の fcitx5 を専用の D-Bus で起動するので、普段使っている fcitx5 には影響しない。

```bash
sudo apt install python3-dbus python3-gi
cmake -S fcitx5-akaza -B target/fcitx5-test -DCARGO_PROFILE=dev -DCMAKE_INSTALL_PREFIX=$PWD/target/fcitx5-prefix
cmake --build target/fcitx5-test && cmake --install target/fcitx5-test
FCITX5_AKAZA_PREFIX=$PWD/target/fcitx5-prefix cargo test -p fcitx5-akaza --test e2e -- --ignored
```

## 構成

- `addon/`: C++ のアドオン。fcitx5 からの呼び出しを C API に渡し、結果を表示する
- `src/`: C API と、変換エンジンの読み込み。入力の処理は [`akaza-session`](../akaza-session) が行う
- `src/bin/fcitx5-akaza-build-cache.rs`: アドオンが起動する、辞書キャッシュを作るコマンド

設計の経緯は [ADR 0014](../docs/adr/0014-fcitx5-addon.md)、パッケージの分け方は [ADR 0015](../docs/adr/0015-split-common-deb.md) を参照。
