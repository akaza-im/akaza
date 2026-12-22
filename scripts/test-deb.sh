#!/bin/bash
# .deb を実際に apt でインストールして、使える状態になるかを確かめる。
# システムにインストールするので、使い捨てのコンテナの中で root で実行すること。
#
#   scripts/test-deb.sh DEB_DIR
set -euo pipefail

DEB_DIR=$(realpath "$1")
export DEBIAN_FRONTEND=noninteractive
export LC_ALL=C.UTF-8

apt-get update
apt-get install -y "$DEB_DIR"/*.deb

echo "== 共有ライブラリが揃っているか"
for bin in ibus-akaza akaza-conf akaza-dict akaza-data; do
  if ldd "/usr/bin/$bin" | grep "not found"; then
    echo "ERROR: $bin に必要なライブラリがありません" >&2
    exit 1
  fi
  echo "$bin: OK"
done

echo "== IBus がエンジンを認識しているか"
ibus write-cache --system
ibus read-cache --system | grep "<name>akaza</name>"

echo "== 同梱のモデルと推奨パッケージの SKK 辞書で変換できるか"
test -s /usr/share/skk/SKK-JISYO.L
result=$(akaza-data check --eucjp-dict /usr/share/skk/SKK-JISYO.L "きょうはいいてんきですね")
echo "$result"
[ "$result" = "今日/は/いい/天気/です/ね" ]

echo "== IBus 経由で、キー入力から変換して確定できるか"
if ! dbus-run-session -- python3 "$(dirname "$0")/test-deb-ibus.py"; then
  cat ~/.cache/akaza/logs/ibus-akaza.log >&2 || true
  exit 1
fi

echo "== 削除できるか"
apt-get remove -y ibus-akaza akaza-default-model
test ! -e /usr/share/akaza
test ! -e /usr/share/ibus/component/akaza.xml
echo "OK"
