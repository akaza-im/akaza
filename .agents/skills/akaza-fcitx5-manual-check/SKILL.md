---
name: akaza-fcitx5-manual-check
description: Akaza の PR やローカルビルドを実機の fcitx5 で試す。キー入力、候補の表示、確定操作、学習や GNOME Keyring への鍵移行を普段のデスクトップ設定と分けて確認するときに使う。
---

# fcitx5 の実機確認

試すコミットと入力メソッドを確認する。fcitx5 を使っている環境では、専用の D-Bus と GTK 入力欄を起動する [ランチャー](../../../fcitx5-akaza/tests/manual.py) を使う。元の作業ツリーに変更がある場合は、PR を別の作業ディレクトリに取得する。

## 試験用ビルドを用意する

PR の CI に対象コミットの `.deb` 成果物があれば、同じビルドの `fcitx5-akaza`、`akaza-common`、`akaza-default-model` を `dpkg-deb -x` で同じ場所に展開し、中の `usr` をプレフィックスにする。パッケージをシステムへインストールする必要はない。

成果物がなければ、対象コミットのチェックアウトでアドオンをビルドする。ビルド依存は [fcitx5-akaza の動作確認手順](../../../fcitx5-akaza/TESTING.md) を参照する。モデルと共通リソースは、プレフィックスの `share/akaza` やシステムのデータディレクトリから読み込む。利用できるモデルがなければ、既存のモデル成果物を試験用プレフィックスに展開する。

```bash
cmake -S fcitx5-akaza -B target/fcitx5-manual \
  -DCMAKE_INSTALL_PREFIX="$PWD/target/fcitx5-manual-prefix"
cmake --build target/fcitx5-manual
cmake --install target/fcitx5-manual
```

## 入力と学習を確認する

Ubuntu / Debian ではランチャーに `python3-gi`、`gir1.2-gtk-3.0`、`fcitx5-frontend-gtk3` と `dbus-run-session` が必要。リポジトリのルートで実行する。

```bash
/usr/bin/python3 fcitx5-akaza/tests/manual.py \
  target/fcitx5-manual-prefix target/fcitx5-manual-state
```

- `--config PATH` は指定した設定を試験用の `config/akaza/config.yml` にコピーする。省略すると前回の設定を使う。設定やビルドの比較で学習の影響を避けるには、別の状態ディレクトリを使う。
- GTK 入力欄で、入力したキー、全体候補、Space 後の表示、確定文字列を確認する。ユーザーが操作する場合は、試してほしいキー列と、どの時点の表示を見るかを伝える。
- 学習の再起動テストでは同じ状態ディレクトリを使う。確定後は保存を待ってウィンドウを閉じる。ファイルの確認を頼まれたら、状態ディレクトリの `data/akaza` と端末に表示されたログを調べる。鍵や学習した文字列をログへ出さない。
- GNOME Keyring を試す場合は `gnome-keyring-daemon` を用意し、各回に `--keyring` を付ける。切り戻しを確認する例では、同じ状態ディレクトリで `encryption_key_storage` を `File`、`SecretService`、`File` の順に切り替える。
- 結果を共有するときは、コミット、モデル、設定、再現キー、観測した表示を記録する。D-Bus 経由の打鍵だけを行った場合や Xvfb で確認した場合は、その範囲を明記する。
