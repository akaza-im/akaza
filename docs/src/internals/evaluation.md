# 評価方法

このページでは、Akaza のかな漢字変換精度の評価方法を説明する。

## 評価コーパス

評価には [anthy-unicode](https://github.com/fujiwarat/anthy-unicode) プロジェクトに含まれるコーパスを利用している。このコーパスは public domain で公開されており、[calctrans ディレクトリ](https://github.com/fujiwarat/anthy-unicode/tree/main/calctrans)から取得できる。

anthy-unicode プロジェクトおよびコーパスの作成者に感謝する。このコーパスのおかげで、Akaza の変換精度を定量的に評価し、改善の効果を客観的に測定できている。

### コーパスのフォーマット

各行は `|` で文節を区切った読みと正解表記のペアで構成される:

```
|読み1|読み2|...|読みN| |正解1|正解2|...|正解N|
```

例:

```
|uim-fepの|あたらしい|ばーじょん| |uim-fepの|新しい|バージョン|
```

`#` で始まる行はコメント、空行は無視される。

### 使用するファイル

| ファイル | 行数（データ行） | 内容 |
|---|---|---|
| `corpus.0.txt` | 0 | デバッグ用（データなし） |
| `corpus.1.txt` | 1,743 | 一般的な変換テスト |
| `corpus.2.txt` | 23 | 追加テスト |
| `corpus.3.txt` | 9,252 | 大規模テスト |
| `corpus.4.txt` | 10 | 誤変換の例示（**評価には使用しない**） |
| `corpus.5.txt` | 47 | 追加テスト |

`corpus.4.txt` は `~` や `!` で誤変換パターンを記録したファイルであり、正解データではないため評価から除外している。

評価に使用するのは `corpus.0, 1, 2, 3, 5` の 5 ファイルで、合計約 **11,065 件**のテストケースとなる。

## 評価指標

### 参考文献

評価方法は以下の論文に記載の手法を採用している:

> 日本語かな漢字変換における識別モデルの適用とその考察
> [ANLP 2011 C4-6](https://www.anlp.jp/proceedings/annual_meeting/2011/pdf_dir/C4-6.pdf)

### 指標の定義

| 指標 | 説明 |
|---|---|
| **Good** | Top-1（最上位候補）がコーパスの正解と完全一致した件数 |
| **Top-k** | Top-1 では不正解だが、上位 k 個の候補のいずれかに正解が含まれる件数 |
| **Bad** | 上位 k 個のどの候補にも正解が含まれない件数 |
| **再現率** | LCS（最長共通部分列）ベースの文字レベル再現率 |

### 再現率の計算

再現率は、変換結果とコーパスの正解の間の**最長共通部分列（LCS）**を用いて計算する:

```
再現率 = 100 × Σ LCS(正解, 変換結果) / Σ |変換結果|
```

- `LCS(正解, 変換結果)`: 正解文字列と変換結果の最長共通部分列の文字数
- `|変換結果|`: 変換結果の文字数
- 全テストケースについて分子・分母をそれぞれ合計してから割合を求める

完全一致であれば再現率 100% となる。部分的な一致（例: 一部の文節だけ正解）も定量的に評価できる点が利点である。

### 前処理

評価時に以下の前処理を行う:

- **文節区切りの除去**: `|` を除去して平文に変換
- **全角数字の正規化**: `０`〜`９` を半角 `0`〜`9` に変換

## 評価の実行

`akaza-data evaluate` コマンドで評価を実行する。[`default-model/`](https://github.com/akaza-im/akaza/tree/main/default-model) ディレクトリで以下のように使用する:

```bash
akaza-data evaluate \
  --corpus anthy-corpus/corpus.0.txt \
  --corpus anthy-corpus/corpus.1.txt \
  --corpus anthy-corpus/corpus.2.txt \
  --corpus anthy-corpus/corpus.3.txt \
  --corpus anthy-corpus/corpus.5.txt \
  --eucjp-dict work/skk/SKK-JISYO.L \
  --utf8-dict data/SKK-JISYO.akaza \
  --model-dir data/ -vv
```

`make -C default-model evaluate` を使うと、SKK-JISYO.L のダウンロードから結果の保存までをまとめて行う。

評価はマルチスレッドで並列実行される。

### リランキング重みの評価

リランキング重みを変更して評価する場合は、`--bigram-weight`、`--unknown-bigram-weight`、`--length-weight`、`--skip-bigram-weight` オプションを指定する:

```bash
akaza-data evaluate \
  --corpus ... \
  --length-weight 2.5 \
  ...
```

## AJIMEE-Bench による評価

[AJIMEE-Bench](https://github.com/azooKey/AJIMEE-Bench) は、日本語 Wikipedia の文章から作られた 200 問のかな漢字変換ベンチマークである。他の IME も値を公開しているので、akaza の位置を知るのに使える。200 問のうち 100 問には左文脈が付いている。

```bash
make -C default-model evaluate-ajimee
```

ビルド済みのモデルを測るときは、コマンドを直接呼ぶ。`evaluation_items.json` は AJIMEE-Bench の `JWTD_v2/v1/` にある。

```bash
akaza-data evaluate-ajimee \
  --vibrato-dict /path/to/ipadic-mecab-2_7_0/system.dic \
  --eucjp-dict /path/to/SKK-JISYO.L \
  --model-dir /usr/share/akaza/model/default \
  /path/to/evaluation_items.json
```

### 問題データの扱い

AJIMEE-Bench のコードと問題データは、ライセンスの都合で akaza のリポジトリに入れない（問題データは CC BY-SA 3.0）。`make` は実行時に `default-model/work/` へダウンロードする。このディレクトリは git の管理外である。評価の出力にも問題文が含まれるので、コミットしない。

### 指標

全体、左文脈のない問題、左文脈のある問題の 3 つに分けて出す。

| 指標 | 説明 |
|---|---|
| **Acc@1** | 第 1 候補が、許容される正解のどれかと完全に一致した割合 |
| **CER** | 編集距離の合計を、正解の文字数の合計で割ったもの。正解が複数ある問題では、最も近いものと比べる |
| **CER（問題ごとの平均）** | 問題ごとに CER を求めて平均したもの。AJIMEE-Bench の `utils.py` にある `calculate_MinCER` の平均にあたる |
| **k パスの上限** | k-best の上位 k 個（既定は 10）のどれかが正解になる割合。パスを並べ替えるだけで届く上限 |
| **組み合わせの上限** | k-best の各パスで、文節ごとの候補（既定は上位 10 件）を選び直せば正解になる割合 |

正解しなかった問題は、`[IN-PATHS]`（k-best のパスにある）、`[IN-COMBINATIONS]`（候補を選び直せば作れる）、`[BAD]`（どちらにもない）に分けて表示する。

### 注意点

- 読みはカタカナで与えられるので、ひらがなに直して渡す
- 全角と半角の違いも誤りとして数える
- 左文脈は、`--vibrato-dict` の辞書で学習コーパスと同じように単語に分け、末尾の 2 語までを渡す。省略すると左文脈を使わない
- 左文脈は「確定した語」ではなく文章を途中で切ったものなので、単語の途中で切れている問題もある。実際に続けて打つときの効果とは一致しない
- 指定した辞書が見つからないときは、エラーで止まる

## 実装

- `akaza-data/src/subcmd/evaluate.rs`
- `akaza-data/src/subcmd/evaluate_ajimee.rs`
