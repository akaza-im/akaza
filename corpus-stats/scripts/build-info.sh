#!/bin/bash
# 集計データをどの条件で作ったかを KEY=value の形で標準出力に書く。
# Usage: scripts/build-info.sh KEY=value ...
set -euo pipefail
cd "$(dirname "$0")/.."

# コミットしていない変更があるときは末尾に -dirty が付く
echo "AKAZA_COMMIT=$(git describe --always --abbrev=40 --exclude='*' --dirty)"
echo "AOZORA_COMMIT=$(git -C aozorabunko_text rev-parse HEAD)"
printf '%s\n' "$@"
