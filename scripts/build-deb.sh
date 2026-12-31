#!/bin/bash
# .deb (パッケージの一覧は debian/control) を作り、dist/ に置く。
#
#   scripts/build-deb.sh MODEL_DIR [VERSION]
#
# MODEL_DIR はビルド済みのモデルのディレクトリ (make model の後の default-model/data など)。
# VERSION を省略すると ibus-akaza/Cargo.toml の version を使う。
#
# 配布用は、対応する中で一番古い Ubuntu の上でビルドすること。
# 新しい環境でビルドすると、古い glibc の環境に入らない .deb になる。
set -euo pipefail

if [ $# -lt 1 ]; then
  echo "Usage: $0 MODEL_DIR [VERSION]" >&2
  exit 1
fi

AKAZA_MODEL_DIR=$(realpath "$1")
export AKAZA_MODEL_DIR
cd "$(dirname "$0")/.."
VERSION=${2:-$(sed -n 's/^version = "\(.*\)"/\1/p' ibus-akaza/Cargo.toml | head -1)}

for f in unigram.model bigram.model skip_bigram.model char_ngram.model corpus_pairs.model SKK-JISYO.akaza; do
  if [ ! -s "$AKAZA_MODEL_DIR/$f" ]; then
    echo "ERROR: $AKAZA_MODEL_DIR/$f がありません" >&2
    exit 1
  fi
done

# 版は git のタグで管理しているので、changelog はビルドのたびに作る
cat > debian/changelog <<EOF
akaza ($VERSION) unstable; urgency=medium

  * https://github.com/akaza-im/akaza/releases/tag/v$VERSION

 -- Tokuhiro Matsuno <tokuhirom@gmail.com>  $(LC_ALL=C date -R)
EOF

# cargo は apt の外 (rustup) から入れるので、dpkg の依存チェックには含まれない
dpkg-buildpackage -b --no-sign

# dpkg-buildpackage は親ディレクトリに出力する
mkdir -p dist
rm -f dist/*.deb
mv ../{ibus-akaza,fcitx5-akaza,akaza-common}_"$VERSION"_*.deb ../akaza-default-model_"$VERSION"_all.deb dist/
rm -f ../akaza_"$VERSION"_*.buildinfo ../akaza_"$VERSION"_*.changes
ls -l dist
