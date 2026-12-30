# akaza-corpus-stats

[Akaza](https://github.com/akaza-im/akaza) (Japanese kana-kanji conversion engine) 用の n-gram 統計データを生成するパイプラインです。

日本語 Wikipedia、青空文庫、CC-100 Japanese のテキストをトーカナイズし、unigram/bigram の wordcnt trie と語彙ファイルを生成します。
生成物は [`default-model/`](../default-model/) で `learn-corpus` の入力として使用されます。

## 生成物

| ファイル | 内容 | サイズ目安 |
|---|---|---|
| `dist/stats-vibrato-unigram.wordcnt.trie` | Unigram wordcnt (marisa-trie) | ~28MB |
| `dist/stats-vibrato-bigram.wordcnt.trie` | Bigram wordcnt (marisa-trie) | ~186MB |
| `dist/vibrato-ipadic.vocab` | 語彙リスト (頻度閾値=16) | ~55MB |
| `dist/BUILD_INFO` | 作成条件 | |
| `dist-full/char-ngram.arpa` | 文字 4-gram の確率 (ARPA 形式)。`WITH_CHAR_NGRAM=1` のときだけ | ~210MB |

## ビルド

### 前提

- `akaza-data` (Rust): `cargo install --git https://github.com/akaza-im/akaza.git akaza-data`
- `wget`, `unzip`, `zstd`
- `cmake`, C++ コンパイラ, Boost (文字 n-gram を作るときだけ。KenLM のビルド用。Ubuntu なら `cmake g++ libboost-all-dev zlib1g-dev libbz2-dev liblzma-dev`)
- Python 3 (標準ライブラリのみ使用)
- git submodule の初期化: `git submodule update --init`

### 実行

```bash
make          # フルビルド (初回は Wikipedia ダンプのダウンロードに時間がかかる)
make dist     # dist/ に成果物を出力
```

### 作り直すとき

抽出スクリプトや `akaza-data` を変えても、`work/` にある前回の抽出結果と分かち書きの結果は自動では作り直されません。そのまま `make dist` すると、`BUILD_INFO` には新しいコミットが残るのに、中身は古いままになることがあります。変えたあとは、次の順に消してから作り直してください。

1. 抽出スクリプトを変えた場合は、`work/jawiki/extracted/` と `work/cc100/extracted/` を消す
2. `make clean-tokenized` で、分かち書き以降のファイルを消す

## データソース

### Japanese Wikipedia (CirrusSearch dump)

- URL: `https://dumps.wikimedia.org/other/cirrussearch/`
- 形式: gzip 圧縮 NDJSON (テンプレート展開済みプレーンテキスト)
- `scripts/extract-cirrus.py` でストリーミング展開

### 青空文庫

- git submodule `aozorabunko_text` で取得
- 著作権の消滅した日本語文学作品のテキストアーカイブ

### CC-100 Japanese

- URL: `https://data.statmt.org/cc-100/ja.txt.xz`
- 形式: xz 圧縮プレーンテキスト (1 行 1 文、空行で文書区切り)
- `scripts/extract-cc100.py` で `<doc>` 形式に変換
- `CC100_LIMIT` 変数で処理文書数を制限可能 (デフォルト 0 = 無制限)

## 前処理

`akaza-data tokenize` は、コーパスを読むときに次の処理をします。

- 行を「。」で文に分ける (Wikipedia は 1 記事が 1 行、青空文庫は 1 段落が 1 行なので、分けないと文頭・文末の統計が取れない)
- 日本語を含まない文 (英数字や記号だけの文) を捨てる

`scripts/extract-cc100.py` は NFKC で正規化しますが、「！？（）」などの全角の記号と「…」はそのまま残します。Wikipedia と青空文庫は正規化しないので、半角にすると同じ記号が別の語として数えられるためです。

## 文字 n-gram

変換候補の選び直しに使う文字 4-gram の確率も作れます。変換エンジンはまだ使っていないので、既定では作らず、`dist-full/` にも入れません。入れるときは `make dist-full WITH_CHAR_NGRAM=1` とします (`make release` でも同じ)。経緯と形式は [ADR 0022](../docs/adr/0022-char-ngram-table.md) を参照してください。

```bash
make char-ngram                        # work/char-ngram.arpa を作る
make -C ../default-model char-ngram \
  CHAR_NGRAM_ARPA=../corpus-stats/work/char-ngram.arpa   # 小さい表 (work/char_ngram.model) に詰める
```

1. `akaza-data char-ngram-text` が、CC-100 の抽出結果の先頭 `CHAR_NGRAM_DOCUMENTS` 文書を NFKC で正規化し、1 文字ずつに分ける。評価データ (anthy-corpus、AJIMEE-Bench) と学習コーパス (training-corpus) の文と 12 文字以上重なる行は除く
2. [KenLM](https://github.com/kpu/kenlm) の `lmplz` が数えて確率を計算する。`CHAR_NGRAM_PRUNE` の回数以下の n-gram は捨てる

`lmplz` の処理には、100 万文書ほどのとき 4 コアのマシンで約 10 分、メモリは 4〜7GB ほどかかります。同じ入力からは同じファイルができます (使うメモリの量 `CHAR_NGRAM_MEMORY` は結果に影響しません)。

## 作成条件の記録

`dist/` と `dist-full/` の `BUILD_INFO` に、使った akaza のコミット、Wikipedia のダンプの日付、取得したファイルの SHA256、CC-100 の件数と重みなどを `KEY=value` の形で書き出します。

## 数字トークンの `<NUM>` 正規化

`akaza-data` の unigram/bigram 生成時に、数字プレフィックスを持つトークンを `<NUM>` に正規化してカウントを集約します。

| 正規化前 | 正規化後 |
|---|---|
| `1匹/1ひき`, `2匹/2ひき`, `100匹/100ひき` | `<NUM>匹/<NUM>ひき` |
| `1年/1ねん`, `2019年/2019ねん` | `<NUM>年/<NUM>ねん` |
| `1/1`, `2019/2019` | `1/1`, `2019/2019` (変換なし) |

これにより、コーパス中で低頻度な「2匹」「3匹」等も、「1匹」等と集約された高頻度の LM スコアを共有でき、数字+助数詞パターン全般の変換精度が向上します。

正規化は surface が「ASCII 数字 + 非数字の接尾辞」のトークンにのみ適用されます。裸の数字（`1/1` 等）は正規化しません（全数字カウントが集約されると `<NUM>/<NUM>` のスコアが極端に高くなり、助詞「に」「さん」等が数字に化ける退行を防ぐため）。`第1回` のように非数字で始まるものも対象外です。

## ライセンス

### スクリプト・設定ファイル

このリポジトリ内のスクリプトおよび設定ファイル (`scripts/`, `Makefile`, `mecab-user-dict.csv` 等) は MIT License で提供されます。詳細は [LICENSE](LICENSE) を参照してください。

`reading-table.tsv` は mecab-ipadic から作ったもので、[mecab-ipadic のライセンス](https://github.com/taku910/mecab/blob/master/mecab-ipadic/COPYING)に従います。

### 生成データ

生成される統計データ (wordcnt trie, vocab) は以下のデータソースに由来する派生物です。

- **Japanese Wikipedia**: [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/) (Wikimedia Foundation)
- **青空文庫**: パブリックドメイン (著作権の消滅した作品)
- **CC-100**: 元データは Common Crawl から抽出 ([CC-100 paper](https://aclanthology.org/2020.lrec-1.494/))

Wikipedia 由来のデータを含むため、生成物の再配布には CC BY-SA 4.0 の条件が適用されます。

### 使用する外部ツール・辞書

- **Vibrato** (MeCab 互換トーカナイザー): 辞書データは Apache-2.0 / BSD ライセンス (IPADIC)
- **akaza-data**: MIT License
- **KenLM**: 主に LGPL-2.1 以降。文字 n-gram を数えるときに実行するだけで、成果物には含まれません

## リリース

データ量が大きいため CI ではビルドせず、ローカルでビルドして GitHub Release にアップロードする運用です。

### 更新手順

```bash
# 1. submodule を最新に更新
git submodule update --init

# 2. フルビルド (初回は Wikipedia ダンプのダウンロードに時間がかかる)
make dist

# 3. CalVer タグを自動生成し、GitHub Release を作成
#    gh CLI (https://cli.github.com/) が必要
make release
```

`make release` は以下を自動で行います:
1. `dist/` に成果物を生成 (未ビルドなら自動でビルド)
2. CalVer タグ (`vYYYY.MMDD.PATCH`) を生成・push
3. tarball を作成して GitHub Release にアップロード

同日に複数回実行すると PATCH が自動インクリメントされます (`v2026.0207.0` → `v2026.0207.1` → ...)。
