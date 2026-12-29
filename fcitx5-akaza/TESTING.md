# fcitx5-akaza の動作確認

Ubuntu / Debian のデスクトップ環境で、fcitx5 版 Akaza の入力・変換・設定の動作を確認する手順。コマンドはリポジトリのルートで実行する。

PR のビルドを専用の GTK 入力欄で試す手順は [akaza-fcitx5-manual-check](../.agents/skills/akaza-fcitx5-manual-check/SKILL.md) を参照する。

## 1. 依存パッケージのインストール

fcitx5 5.0.11 以降と Rust の開発環境が必要。

```bash
sudo apt update
sudo apt install fcitx5 fcitx5-config-qt im-config \
  fcitx5-frontend-gtk3 fcitx5-frontend-gtk4 fcitx5-frontend-qt5 \
  libfcitx5core-dev fcitx5-modules-dev extra-cmake-modules cmake g++ \
  pkg-config make curl skkdic
fcitx5 --version
```

Ubuntu / Debian の GTK・Qt 用モジュールの名前は `fcitx5-frontend-*`。
利用可能なパッケージとバージョンは以下で確認できる。

```bash
apt-cache search '^fcitx5-frontend-'
apt-cache policy fcitx5 libfcitx5core-dev
```

## 2. ビルドとインストール

```bash
cmake -S fcitx5-akaza -B target/fcitx5 -DCMAKE_INSTALL_PREFIX=/usr
cmake --build target/fcitx5
sudo cmake --install target/fcitx5
```

ibus-akaza をインストール済みなら、ローマ字表・キーマップ・モデル・設定をそのまま利用できる。
初めて Akaza を使う環境には以下でデータをインストールする。

```bash
sudo make install-resources install-model
```

設定・ユーザー辞書の GUI も確認する場合、既存の `akaza-conf` と `akaza-dict` がなければインストールする。

```bash
sudo apt install libgtk-4-dev
cargo build --release -p akaza-conf -p akaza-dict
sudo install -m 0755 target/release/akaza-conf target/release/akaza-dict /usr/bin/
```

## 3. fcitx5 への切り替え

**IBus 版と fcitx5 版を同時に使わないこと。** 学習データを共有しており、後から保存した内容で上書きされる。

現在の入力メソッド設定を `im-config -m` で確認する。IBus から切り替える場合は以下を実行し、ログアウトしてから再ログインする。

```bash
im-config -n fcitx5
```

GNOME では、トップバーに fcitx5 のアイコンとメニューを表示するため、AppIndicator 拡張も入れておくとよい。GNOME Shell は標準ではトレイアイコンを表示しないので、この拡張がないと、入力モードの切り替えや「Akaza の設定」をメニューから開けない。インストール後はログアウトして再ログインし、アイコンが出なければ「拡張機能」アプリで有効になっているか確認する。

```bash
sudo apt install gnome-shell-extension-appindicator
```

KDE Plasma の Wayland セッションでは、システム設定の「仮想キーボード」で Fcitx 5 を選ぶ。デスクトップ環境ごとの違いは [Setup Fcitx 5](https://www.fcitx-im.org/wiki/Setup_Fcitx_5) と [Using Fcitx 5 on Wayland](https://www.fcitx-im.org/wiki/Using_Fcitx_5_on_Wayland) を参照。

```bash
fcitx5 -rd
fcitx5-configtool
```

入力メソッド一覧で Akaza を検索して追加する。表示されない場合は現在の言語のみ表示する設定を解除する。テキストエディタを開き、通常は Ctrl+Space で切り替え、Akaza を選ぶ。`fcitx5-remote -n` で現在の入力メソッドを確認できる。

## 4. 手動テスト

標準ローマ字表・キーマップを使い、ライブ変換を無効にしてひらがなモードで始める。学習によって候補の順位は異なる。

| 確認項目 | 操作・期待する結果 |
| --- | --- |
| ローマ字入力 | `nihongo` と入力し、にほんごが未確定文字列になる |
| 漢字変換・確定 | Space を押して日本語を選び、Enter で確定する |
| 候補選択 | Space、上下キー、数字キー、マウスで候補を選べる |
| 取り消し | 変換中に Esc で読みへ戻り、もう一度 Esc で入力を取り消せる |
| 編集 | BackSpace で文字を削除できる |
| 文節操作 | `kyouhaiitenki` を変換し、左右キーで文節を移動、Shift+左右で文節境界を変更できる |
| 分節候補 | Tab で別の分節を選べる |
| 入力モード | メニューでひらがな・カタカナ・英数を切り替え、未確定文字があれば確定される |
| フォーカス | 別の入力欄へ移動し、入力・候補表示が正常に動く |
| 設定 | メニューから「Akaza の設定」を開き、句読点などを変更して OK を押すと反映される |
| ユーザー辞書 | 設定画面でユーザー辞書を追加し、メニューから辞書を開いて単語を登録する。fcitx5 を再起動すると候補に出る |
| 学習 | 同音異義語の別候補を確定し、次回の変換と fcitx5 再起動後の候補を確認する |

ユーザー辞書・学習のテストでは普段の辞書や設定に変更が入るため、必要に応じて別のユーザーアカウントで試す。
GTK、Qt、ブラウザー、Electron アプリケーションで入力欄の未確定文字、候補ウィンドウの位置、確定結果を確認する。Wayland と X11 の両方を利用する場合はそれぞれで試す。

## 5. E2E テスト

専用の D-Bus と一時ディレクトリを使用する。普段の入力メソッドを切り替える必要はない。

```bash
sudo apt install python3-dbus python3-gi
cmake -S fcitx5-akaza -B target/fcitx5-test \
  -DCARGO_PROFILE=dev -DCMAKE_INSTALL_PREFIX="$PWD/target/fcitx5-prefix"
cmake --build target/fcitx5-test
cmake --install target/fcitx5-test
FCITX5_AKAZA_PREFIX="$PWD/target/fcitx5-prefix" PYTHON=/usr/bin/python3 \
  cargo test -p fcitx5-akaza --test e2e -- --ignored
```

## 6. 問題の調査

```bash
fcitx5-diagnose
fcitx5 -r
```

後者を実行した端末に `[akaza]` で始まるログが出る。別のアプリケーションで問題を再現し、ログを確認する。終了後は `fcitx5 -rd` で起動し直す。

問題を報告する場合は、OS、デスクトップ環境、`echo "$XDG_SESSION_TYPE"`、fcitx5 のバージョン、Akaza のコミット、対象アプリケーション、入力したキーと期待結果・実際の結果を記録する。

## 7. IBus に戻す

もともと IBus を使用していた場合は以下を実行し、ログアウト・再ログインする。

```bash
fcitx5-remote -e
im-config -n ibus
```

KDE Plasma の仮想キーボード設定を変更していた場合も元に戻す。
