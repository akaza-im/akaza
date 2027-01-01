# Akaza (ibus-akaza)

Yet another kana-kanji-converter on IBus, written in Rust.

統計的かな漢字変換による、Linux (IBus) 向けの日本語 IME です。
変換エンジンから設定ツールまで Rust で書いています。

Ubuntu 22.04 以降には .deb を配布しています。インストール方法は [Install 方法](#install-方法) を参照してください。
変更点は[リリースノート](https://github.com/akaza-im/akaza/releases)、今後の予定は[将来計画](https://akaza-im.github.io/akaza/roadmap.html)にまとめています。

[![CI](https://github.com/akaza-im/akaza/actions/workflows/ci-simple.yml/badge.svg)](https://github.com/akaza-im/akaza/actions/workflows/ci-simple.yml)

## 関連プロジェクト

* [mac-akaza](https://github.com/akaza-im/mac-akaza) - macOS 版
* [akaza-ime](https://github.com/akaza-im/akaza-ime) - Windows 版
* [jawiki-kana-kanji-dict](https://github.com/tokuhirom/jawiki-kana-kanji-dict) - Wikipedia ベース SKK 辞書

## モチベーション

いじりやすくて **ある程度** UI が使いやすいかな漢字変換があったら面白い、と思って作り始めました。
「いじりやすくて」というのはつまり、Hack-able であるという意味です。

モデルデータを自分で生成できて、特定の企業に依存しない、自由なかな漢字変換エンジンを目指しています。

## 特徴

* **Rust で実装**: UI/Logic をすべて Rust で書いてあるので、拡張が容易です
* **統計的かな漢字変換**: 単語 bigram と skip-bigram（1 語飛ばし）の言語モデルを採用
    * 言語モデルの生成元は日本語 Wikipedia、青空文庫、CC-100 Japanese です
    * 形態素解析器 [Vibrato](https://github.com/daac-tools/vibrato) で分析した結果をもとに構築
    * 利用者の環境で 1 から言語モデルを再生成することが可能です
* **学習機能**: ユーザー環境で、利用者の変換結果を学習します。学習データは手元に暗号化して保存します。アプリケーションが「学習しないで」と伝えてきた入力欄では学習しません
* **サジェストとライブ変換**: 入力中に変換候補を表示します。設定すると、前に確定した語句の続きも出せます。変換結果をそのまま入力欄に出すライブ変換も選べます
* **GUI 設定ツール**: GTK4 ベースの設定ツールを提供
    * `akaza-conf`: ローマ字テーブル、句読点や記号の種類、ライブ変換、辞書などの設定
    * `akaza-dict`: ユーザー辞書の編集
* **SKK 辞書対応**: SKK 形式の辞書ファイルを複数読み込み可能

## かな漢字変換の仕組み

Akaza は **単語 bigram モデルに基づく統計的かな漢字変換** を行っています。
変換は大きく 3 つのフェーズで構成されます。より詳しい説明は[変換エンジンの仕組み](docs/src/internals/conversion-engine.md)にあります。

### 1. セグメンテーション（単語分割）

入力されたかな文字列を、辞書に登録されている単語の読みに基づいて分割候補を列挙します。

- システム辞書の索引（読みは **MARISA Trie** に格納）と、ユーザーが確定した読みを持つ **Cedarwood Trie** で共通接頭辞検索を行い、可能な単語境界をすべて列挙します
- 到達できる位置を順にたどり、`{終了位置 → [読み候補]}` のマップを生成します。位置は UTF-8 のバイト数で数えます
- 数字、未知文字（辞書に存在しない文字）の自動認識も行います

**例**: `"わたしのなまえ"` → `{6: ["わた"], 9: ["わたし", "し"], 12: ["の"], ...}`

### 2. ラティス（単語グラフ）構築

セグメンテーション結果をもとに、各位置での変換候補を含むラティスグラフを構築します。

- 各読みに対して、システム辞書とユーザーの学習データから漢字候補を検索します
- 辞書にない場合も変換できるように、ひらがな・カタカナ・半角カタカナの候補を自動生成します
- 数字には、全角数字や漢数字の候補も追加します
- 各ノードは `(表層形, 読み, 単語ID, ユニグラムコスト)` を保持します

**例**: 位置 0〜9 のノード:
```
[BOS] → [私/わたし, わたし/わたし, ワタシ/わたし, ...] → ... → [EOS]
```

### 3. ビタビアルゴリズムによる最適経路探索

ラティスグラフ上で **ビタビアルゴリズム**（動的計画法）を用いて、最もコストの低い変換候補列を求めます。

**コストの構成要素**:

| コスト | 説明 | 算出方法 |
|--------|------|----------|
| **ユニグラムコスト** | 単語の出現しやすさ | `-log10(P(word))` （加法スムージング適用） |
| **バイグラムコスト** | 単語間の遷移しやすさ | `-log10(P(word_n \| word_{n-1}))` |

- **前向きパス**: BOS（文頭）から EOS（文末）に向かって、各ノードの累積最小コストと最良の前ノードを記録します
- **後ろ向きパス**: EOS から BOS へ最良前ノードをたどり、最適な変換結果を取得します
- 1 語飛ばした単語の組み合わせのコスト（skip-bigram）も加算します
- ユーザーの学習データがある場合、システムモデルより優先して参照されます
- 上位の経路を複数求め、トークン数なども加味して並べ替えます（[リランキング](docs/src/internals/conversion-engine.md#5-リランキング)）

### 4. 数字と日付の変換

無限にある数値を辞書に登録することはできないため、数字は規則で変換します。

1. **Segmenter**: 数字列を検出し、1 トークンとして切り出します。`100えん` のように後ろにかなが続くときは、つなげた読みも候補にします。`ななかい` のような、かなで書いた数と助数詞も検出します
2. **GraphBuilder**: 半角数字・全角数字・漢数字の候補をラティスに追加します。助数詞が続くときは `100円`、`１００円`、`百円` のように、それぞれと組み合わせます

漢数字への変換例:

| 入力 | 漢数字変換 |
|------|-----------|
| `0` | `零` |
| `10` | `十` |
| `365` | `三百六十五` |
| `10000` | `一万` |

日付と時刻は、SKK 辞書の候補に次のマーカーを書いておくと、表示するときに現在の値へ置き換わります。標準の辞書には登録していないので、使う場合は自分の辞書に `きょう /(*(*(TODAY-SLASH/` のように追加してください。

| マーカー | 表示例 |
|------|-----------|
| `(*(*(TODAY-HYPHEN` | `2026-12-23` |
| `(*(*(TODAY-SLASH` | `2026/12/23` |
| `(*(*(TODAY-KANJI` | `2026年12月23日` |
| `(*(*(NOW-KANJI` | `09時05分` |

### 辞書とモデルの構成

```
  入力（かな）
      │
      ▼
  ラティス構築 ◀── システム辞書の索引（SKK-JISYO.akaza と、設定した SKK 辞書）
      │        ◀── ユーザーの学習データ（複合語）
      ▼
  ビタビ探索   ◀── unigram.model / bigram.model / skip_bigram.model
      │        ◀── ユーザーの学習データ（unigram / bigram / skip-bigram）
      ▼
  リランキング
      │
      ▼
  候補の選び直し ◀── char_ngram.model / corpus_pairs.model
      │          ◀── ユーザーの学習データ（bigram）
      ▼
  変換結果
```

**システム辞書** (`SKK-JISYO.akaza`): コーパスの語彙や UniDic、SudachiDict などから作った、読み→漢字の対応表。SKK 辞書形式のテキストです。起動時に、設定した SKK 辞書や unigram のコストとまとめた索引を作り、`~/.cache/akaza/` にキャッシュします（[ADR 0007](docs/adr/0007-merge-dictionary-and-unigram.md)）。SKK-JISYO.L に含まれない語彙を補完する役割で、SKK-JISYO.L などと併用することを想定しています。

**言語モデル**:
- `unigram.model`: 各単語の出現コスト。MARISA Trie に `(単語ID 24bit, スコア f32)` を格納。
- `bigram.model`: 単語間の遷移コスト。前の単語ごとに後続の単語 ID とスコア (8bit) をまとめた専用形式で格納（[ADR 0005](docs/adr/0005-row-oriented-ngram-table.md)、[ADR 0008](docs/adr/0008-compact-ngram-blocks.md)）。スコアは `-log10(確率)` で表現。
- `skip_bigram.model`: 1 語飛ばした単語ペアのコスト。形式は `bigram.model` と同じ。
- `char_ngram.model`: 文字 4-gram の確率。変換の第 1 候補を選び直すのに使う（[ADR 0024](docs/adr/0024-rescore-with-char-ngram.md)）。
- `corpus_pairs.model`: 学習コーパスにある単語の並びの一覧。例文で直した変換が、選び直しで戻らないようにする。
- 学習コーパスは日本語 Wikipedia・青空文庫・CC-100 Japanese を [Vibrato](https://github.com/daac-tools/vibrato) で形態素解析して構築。
- 加法スムージング（α=0.00001）でゼロ頻度問題に対応。

**ユーザー学習データ** (`~/.local/share/akaza/`):
- `unigram.v2.bin` / `bigram.v2.bin` / `skip_bigram.v2.bin`: ユーザーが確定した変換結果の頻度統計
- `compound_dict.v2.bin`: 自動で学習した複合語
- `phrase_history.v2.bin`: 確定した語句。[続きの予測](#確定した語句の続きを予測する)をオンにしたときだけ作る

どれも暗号化したバイナリ形式です（[ユーザーデータの保護](docs/src/internals/data-protection.md)）。変換を確定すると更新され、次の変換からシステムモデルより優先されます。
間違えて学習した単語は[1 語ずつ忘れさせる](#学習した単語を忘れさせる)ことができます。
自分で単語を登録する方法は[ユーザー辞書](#ユーザー辞書)を参照してください。

### モデル構築パイプライン

デフォルトモデルは [`default-model/`](default-model/) ディレクトリで構築されます。日本語 Wikipedia・青空文庫・CC-100 をトークン化して n-gram 統計を生成し（[`corpus-stats/`](corpus-stats/)）、手作業コーパスで補正してモデルとシステム辞書を出力します。

詳細なパイプラインは [default-model/README.md](default-model/README.md#how-it-works) を参照してください。

### 数字トークンの `<NUM>` 正規化

言語モデルの構築時およびランタイムの LM lookup 時に、数字+接尾辞のトークン（例: `1匹`, `2019年`）を `<NUM>` に正規化してカウントを集約し、数字+助数詞パターン全般の変換精度を向上させています。

正規化ルールの詳細は [corpus-stats/README.md](corpus-stats/README.md#数字トークンの-num-正規化) を参照してください。

### チューニングポイント

誤変換の原因に応じて、適切な調整方法があります。

- **`default-model/training-corpus/*.txt`**（bigram スコア調整）: 同音異義語の文脈判別、分節解析の補強、誤候補の抑制。コーパスに書かれた単語はシステム辞書にも自動登録されます。
- **`corpus-stats/mecab-user-dict.csv`**（Vibrato トークン化の修正）: Vibrato が未知語として扱う単語や分割を誤る複合語を登録。訓練時のトークン化に影響し、IME の分節解析には間接的に影響します。
- **`default-model/dict/SKK-JISYO.akaza`**（システム辞書の補完）: SKK-JISYO.L に含まれない新語・固有名詞・専門用語を追加。

詳細な調整ガイドは [default-model/README.md](default-model/README.md#調整方法) を参照してください。

### 現状の制約

#### bigram モデルの原理的な限界

隣接する単語の bigram だけでは、**直前の 1 単語しか文脈として参照できません**。Akaza は後述の skip-bigram で 2 単語前まで見ていますが、それより離れた文脈は使えません。

**bigram で対応できる例**:
- 「板が**厚い**」vs「お湯が**熱い**」 — 直前の名詞で同音異義語を区別可能

**隣接 bigram だけでは対応が困難な例**:
- 「夏は**暑い**」vs「この板は**厚い**」 — 直前の助詞「は」が同じため区別不能（skip-bigram で補います）
- 文末の意志形「だらだら**しよう**」→「使用」に誤変換 — 直前の語がさまざまで bigram では汎用的に抑制困難
- 「猫を**飼う**」→「買う」に誤変換 — 直前の助詞「を」が同じため区別不能（skip-bigram を加えた今も誤変換します）

#### BOS/EOS bigram

BOS（文頭）と EOS（文末）に `word_id` を付与し、bigram モデルに含めています。これにより、文頭に来やすい単語（「私は」「今日は」など）や文末に来やすい単語の情報が変換精度の向上に活用されます。古いモデルファイル（BOS/EOS エントリなし）では従来通りデフォルトコストにフォールバックします。

#### Skip-bigram（1語飛ばし bigram）

隣接 bigram に加えて、1語飛ばした単語ペア (w_{i-2}, w_i) の共起頻度を Viterbi DP に統合しています。これにより、「夏は**暑い**」と「板は**厚い**」のように助詞を挟んだ共起関係を捉え、bigram だけでは判別できない同音異義語の解消を補助します。

#### k-best の実装

ビタビアルゴリズムを拡張した k-best Viterbi を実装しています。各ノードに対して上位 k 個の `(cost, prev_node, prev_rank)` エントリを保持し、EOS から逆方向にたどることで**分節の区切り方が異なるパス**を k 本列挙します。Tab キーでパスを切り替え可能です。

#### 学習データの制約

誰でもモデルを作り直せるように、学習データは公開されているコーパス（Wikipedia、青空文庫、CC-100 Japanese）に限定しています。大規模な商用かな漢字変換エンジンと比べるとデータ量に限りがあり、口語表現やビジネス表現のカバーが薄いという弱点があります。

### 今後の改善案

次のような改善を検討しています。優先順位や進め方は[将来計画](https://akaza-im.github.io/akaza/roadmap.html)にまとめています。

- **入力体験の改善**: 辞書にある単語でも候補に出さないようにすることや、Mozc 形式のユーザー辞書の取り込みなど
- **文節区切りの改善**: 正しい複合語が分割されてしまうケースを減らす
- **学習コーパスの拡充**: LLM による日本語文の生成も活用し、口語表現やビジネス表現など、Wikipedia に出にくい表現を補う

## 用語集（Glossary）

| 用語 | 説明 |
|------|------|
| **PreComposition** | 未入力状態。preedit が空で、IME がキー入力を待っている状態 |
| **Composition** | preedit にローマ字/ひらがなが入力されているが、まだ変換（Space）を押していない状態。サジェストの候補ポップアップが表示されることがある |
| **Conversion** | Space を押して変換候補が確定候補として表示されている状態。文節の選択や候補の切り替えが可能。変換した直後に数字を打つと、確定して数字を入力する。もう一度 Space や矢印キーを押したあとは、数字が候補の番号になる |
| **preedit** | 入力中の未確定文字列。アプリケーションのカーソル位置にインラインで表示される |
| **lookup table** | 変換候補のポップアップウィンドウ。IBus が提供する候補一覧 UI |
| **clause（文節）** | 変換結果を構成する単位。例: 「今日は/いい/天気です」の各区切り |
| **k-best** | ビタビアルゴリズムで上位 k 個の分節パターンを列挙する手法。Tab キーで切り替え可能 |
| **サジェスト** | Composition 中にひらがな2文字以上入力された時点で、変換候補をポップアップ表示する機能。ライブ変換が無効のときに働く。preedit はひらがなのまま |
| **ライブ変換** | Composition 中にリアルタイムで変換結果を preedit に反映する機能。サジェストとは異なり preedit 自体が漢字に変わる |
| **auxiliary text** | lookup table と併せて表示される補助テキスト。選択中の文節の読みなどを表示 |
| **commit（確定）** | 変換結果をアプリケーションに送信し、入力を完了すること |

## Dependencies

### Runtime dependencies

* IBus 1.5+ または fcitx5 5.0.11+
* GTK 4 (設定ツール用)
* SKK-JISYO.L (推奨。Ubuntu/Debian では `skkdic` パッケージ)

### Build time dependencies

* Rust（バージョンは [rust-toolchain.toml](rust-toolchain.toml) で指定。rustup が自動で用意します）
* C コンパイラ (gcc または clang)
* make
* curl (モデルのダウンロード用)
* pkg-config
* libibus-1.0-dev
* libdbus-1-dev
* libgtk-4-dev

## Install 方法

### .deb でインストールする（Ubuntu / Pop!_OS など）

amd64 の Ubuntu 22.04 以降と、それをベースにしたディストリビューション向けです。

1. [最新のリリース](https://github.com/akaza-im/akaza/releases/latest)から、次の 3 つをダウンロードします。
    * `ibus-akaza_<バージョン>_amd64.deb`（IBus 用の本体）。fcitx5 で使う場合は、代わりに `fcitx5-akaza_<バージョン>_amd64.deb`
    * `akaza-common_<バージョン>_amd64.deb`（設定ツールとローマ字表など）
    * `akaza-default-model_<バージョン>_all.deb`（言語モデル）
2. ダウンロードしたディレクトリで、3 つを一緒にインストールします。依存パッケージと SKK 辞書も入ります。

    ```bash
    # IBus の場合
    sudo apt install ./ibus-akaza_*_amd64.deb ./akaza-common_*_amd64.deb ./akaza-default-model_*_all.deb
    # fcitx5 の場合
    sudo apt install ./fcitx5-akaza_*_amd64.deb ./akaza-common_*_amd64.deb ./akaza-default-model_*_all.deb
    ```

3. IBus の場合は、IBus を再起動して有効にします。

    ```bash
    ibus restart
    ibus engine akaza
    ```

    fcitx5 の場合は、fcitx5 を起動し直し（`fcitx5 -rd`）、fcitx5-configtool で「Akaza」を追加します。IBus 版と fcitx5 版は、学習データが上書きされるので同時に使わないでください。

更新するときも同じ手順です。古いバージョンの .deb が同じディレクトリに残っていると両方が対象になるので、先に消してください。
削除するときは `sudo apt remove ibus-akaza akaza-common akaza-default-model` を実行します（fcitx5 の場合は `ibus-akaza` を `fcitx5-akaza` に読み替えてください）。

### ソースからインストールする

#### 1. ビルド依存関係のインストール

Ubuntu/Debian の場合:

```bash
sudo apt-get update
sudo apt-get install build-essential curl git ibus libibus-1.0-dev libdbus-1-dev libgtk-4-dev pkg-config skkdic
```

#### 2. Rust のインストール

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

ビルドに使うバージョンは、最初のビルドのときに自動でインストールされます。

#### 3. ibus-akaza のビルドとインストール

```bash
git clone https://github.com/akaza-im/akaza.git
cd akaza
make
sudo make install
```

`make install` により、ビルド済みの言語モデルのダウンロードとインストールも自動で行われます。

#### 4. IBus の再起動と有効化

```bash
ibus restart
ibus engine akaza
```

※ 再ログインは不要です。必要な場合は `ibus restart` で再起動できます。

または、IBus の設定画面から Akaza を追加してください。

## 設定方法

### GUI 設定ツール（推奨）

インストール後、以下のコマンドで GUI 設定ツールを起動できます：

```bash
akaza-conf
```

IBus のメニューの「設定」からも起動できます。
ローマ字テーブル（標準、ATOK、AZIK、かな入力、TUT-code）、句読点・記号・空白の種類、ライブ変換、キーマップ、言語モデルの選択と、SKK 辞書の追加ができます。

標準のローマ字テーブルでは、「/」キーで「・」が入ります。「/」を入力したいときは、「基本設定」の「記号」で `「」/` か `[]/` を選んでください。「12/31」のように数字にはさまれた「/」は、設定によらず半角のまま入ります。

ローマ字入力の「-」キーは長音の「ー」になりますが、「03-1234」のように数字にはさまれたとき、「1-」のように数字で終わる入力のすぐあとに打ったとき、「-5」のように入力の先頭で数字が続くときは、「-」のまま入ります。「3.14」や「2,798」のように数字にはさまれた「.」と「,」も、句読点にせず半角のまま入ります。

#### ユーザー辞書

1. `akaza-conf` の「辞書」タブにある「ユーザー辞書の追加」で、名前を付けて辞書を作り、「OK」で保存します
2. IBus のメニューの「ユーザー辞書」から作った辞書を選ぶと、`akaza-dict` が開き、単語を編集できます
3. 「保存」を押したあと、`ibus restart` を実行すると変換に反映されます

辞書は `~/.local/share/akaza/userdict/` に SKK 形式で保存されます。`akaza-dict <辞書のパス>` で直接開くこともできます。

### ローマ字の打ち間違いを直す

打ち間違いを 1 か所直した読みで変換します。直すのは次の 2 つの場合です。

- `arigtaou`（ありgたおう）のように、かなにならない文字が途中に残ったとき。直した変換結果がサジェストの先頭に出て、<kbd>Space</kbd> を押すとその読みで変換します
- `onegiashimasu`（おねぎあします）のように、すべてかなになっても、変換結果が文として不自然なとき。直した変換結果がサジェストの先頭に出ます

補正候補には、入力した読みと補正後の読みを表示します。入力どおりの変換候補も一覧に残ります。直してほしくないときは、変換したあとに <kbd>BackSpace</kbd> を押すと、打ったとおりの入力に戻ります。もう一度 <kbd>Space</kbd> を押すと、直さずに変換します。そのまま確定すると学習し、次からは同じ入力を直しにくくなります。

ライブ変換、かな入力、TUT-code では働きません。

使わないようにするには、[設定ファイル](#ローマ字の打ち間違いの補正)でオフにします。

### 絵文字を入力する

`:` を押すと絵文字の一覧が出ます。続けて英語のキーワードを打つと絞り込めます。

- `:eyes` のようにショートコードを最後まで打つと、👀 がサジェストの先頭に出ます。<kbd>Space</kbd> で変換し、<kbd>Enter</kbd> で確定します
- 途中まで打ったときは、<kbd>Tab</kbd> か <kbd>↓</kbd> で選びます。`:tears` のように、名前の途中にある単語でも探せます
- `:eyes:` と閉じると、その場で 👀 になります
- `ryoukai:eyes` のように、確定していない読みに続けて打つこともできます

ショートコードは GitHub と同じものです。何も選ばずに <kbd>Enter</kbd> を押せば、これまでどおり「：」などを入力できます。

AZIK とかな入力では、`:` のキーにかなが割り当てられているので使えません。

### 確定した語句の続きを予測する

この機能は既定でオフです。使うには、[設定ファイル](#確定した語句の予測)でオンにします。

オンにすると、変換して確定した語句が、次から読みの途中でサジェストに出ます。たとえば「お世話になっております」を確定しておくと、「おせ」まで打ったところで候補に出るので、<kbd>Tab</kbd> で選んで <kbd>Enter</kbd> で確定できます。

- 予測を選んだあと、そのまま続きを打つこともできます。<kbd>BackSpace</kbd> を押すと、打った読みに戻ります
- 出したくない予測は、選んで <kbd>Ctrl</kbd>+<kbd>Delete</kbd> を押すと消えます
- 英数字を含む語句と、ひらがなのまま確定した語句は覚えません
- 前に確定した文が候補に出るので、画面を共有するときは注意してください。アプリケーションが「学習しないで」と伝えてきた入力欄では、覚えず、予測も出しません
- ライブ変換を使っているときは、予測は出ません

### 学習した単語を忘れさせる

間違えて確定した単語が先に出るようになったときは、Space で変換し、その単語を選んで <kbd>Ctrl</kbd>+<kbd>Delete</kbd> を押します。その単語について学習した内容が消え、学習する前の順位に戻ります。

- 消えるのは、単語の回数、その単語を含む前後のつながりと予測、自動で学習した複合語です。同じ読みのほかの単語は変わりません
- 辞書にある単語は、候補には残ります
- 取り消しはできません。もう一度確定すると、1 回目から学習し直します

### 手動設定（上級者向け）

設定ファイルは `~/.config/akaza/config.yml` に保存されます。

#### 直前に確定した語の利用

直前に確定した語を、次の変換で候補を選ぶのに使います。使わないようにするには、`config.yml` に次の行を書き、`ibus restart`（fcitx5 では `fcitx5 -rd`）を実行します。

```yaml
use_left_context: false
```

#### ローマ字の打ち間違いの補正

打ち間違いを直さないようにするには、`config.yml` に次の行を書き、`ibus restart`（fcitx5 では `fcitx5 -rd`）を実行します。

```yaml
correct_typos: false
```

#### 確定した語句の予測

確定した語句を覚えて、サジェストに続きを出します。既定はオフで、オフの間は語句を覚えません。使うには、`config.yml` に次の行を書き、`ibus restart`（fcitx5 では `fcitx5 -rd`）を実行します。

```yaml
use_prediction: true
```

オフに戻しても、それまでに覚えた語句は `~/.local/share/akaza/phrase_history.v2.bin` に残ります。消すときは、設定をオフに戻して再起動したあと、このファイルを削除してください。

#### 学習データの暗号鍵の置き場所

学習データは暗号化して保存しますが、既定では、鍵も同じフォルダのファイル (`encryption.key`) に置きます。鍵を GNOME Keyring や KWallet に預けると、フォルダだけがバックアップなどから漏れても、中身を読めなくなります。預けるには、`config.yml` に次の行を書き、`ibus restart`（fcitx5 では `fcitx5 -rd`）を実行します。

```yaml
encryption_key_storage: SecretService
```

今の学習データは、自動で新しい鍵に移ります。元の `encryption.key` は、その次に起動したときに消えます。

- キーリングがロックされている間は、変換はできますが、学習は止まり、前に学習した内容も使いません。自動ログインや指紋でログインしたときは、ほかのアプリケーションなどでキーリングを開くまでこの状態が続きます
- キーリングのパスワードを空にしていると、鍵は平文のファイルに残ります
- キーリングを作り直すと、それまでの学習データは読めなくなります
- 学習が始まらないときの理由は、IBus では `~/.cache/akaza/logs/ibus-akaza.log` に、fcitx5 ではそのログに出ます

元に戻すには、`File` と書いて再起動します。GNOME Keyring で動作を確かめています。KWallet での保存と読み込みは、まだ確かめていません。

#### Keymap の設定

`config.yml` の `keymap` には、JSON ファイルのパスを書きます。省略したときは、`default.json` を以下の順番で探します。

1. `~/.local/share/akaza/keymap/default.json`
2. `/usr/local/share/akaza/keymap/default.json`
3. `/usr/share/akaza/keymap/default.json`

このパスは、[XDG ユーザーディレクトリ](https://wiki.archlinux.jp/index.php/XDG_%E3%83%A6%E3%83%BC%E3%82%B6%E3%83%BC%E3%83%87%E3%82%A3%E3%83%AC%E3%82%AF%E3%83%88%E3%83%AA)
の仕様に基づいています。
`akaza-conf` の選択肢にも、これらのディレクトリにあるファイルが並びます。
Akaza は Keymap を `XDG_DATA_HOME` と `XDG_DATA_DIRS` から探します。
`XDG_DATA_HOME` は設定していなければ `~/.local/share/` です。`XDG_DATA_DIRS` は設定していなければ `/usr/local/share/:/usr/share/` です。

#### RomKan の設定

ローマ字かなマップも同様です。`romkan` にパスを書き、省略したときは `default.json` を以下の順番で探します。

1. `~/.local/share/akaza/romkan/default.json`
2. `/usr/local/share/akaza/romkan/default.json`
3. `/usr/share/akaza/romkan/default.json`

設定変更は `akaza-conf` の GUI で行うことを推奨します。

#### Model の設定

Model は複数のファイルからなります：

- `unigram.model`
- `bigram.model`
- `skip_bigram.model`（なくても動作します）
- `char_ngram.model`（なくても動作します）
- `corpus_pairs.model`（なくても動作します）
- `SKK-JISYO.akaza`

`engine.model` に、これらを置いたディレクトリのパスを書きます。省略したときは `~/.local/share/akaza/model/default/` を探し、なければ keymap, romkan と同様に `XDG_DATA_DIRS` から探します。

## FAQ

### 最近の言葉が変換できません/固有名詞が変換できません

流行り言葉が入力できない場合、[jawiki-kana-kanji-dict](https://github.com/tokuhirom/jawiki-kana-kanji-dict) の利用を検討してください。
Wikipedia から自動的に抽出されたデータを元に SKK 辞書を作成しています。
GitHub Actions で自動的に実行されているため、常に新鮮です。

一方で、自動抽出しているために変なワードも入っています。変なワードが登録されていることに気づいたら、github issues で報告してください。

### 人名が入力できません

必要な SKK 辞書を読み込んでください。

**GUI での設定（推奨）**:
1. `akaza-conf` を起動
2. 「辞書」タブの「システム辞書の追加」で SKK 辞書ファイルを追加

**手動での設定**:
`~/.config/akaza/config.yml` の `engine` の `dicts` に辞書を追加してください。`encoding` は `EucJp` か `Utf8` です。

```yaml
engine:
  dicts:
    - path: /usr/share/skk/SKK-JISYO.L
      encoding: EucJp
      dict_type: SKK
      usage: Normal
    - path: /path/to/SKK-JISYO.jinmei
      encoding: EucJp
      dict_type: SKK
      usage: Normal
```


利用可能な SKK 辞書: https://skk-dev.github.io/dict/

## プロジェクト構成

このリポジトリは以下のクレートで構成されています：

| クレート | 説明 |
|----------|------|
| **ibus-akaza** | IBus エンジン本体 |
| **fcitx5-akaza** | fcitx5 のアドオン（[開発中](fcitx5-akaza/README.md)） |
| **akaza-session** | キー入力から表示内容と確定文字列を決める、入力状態の管理（IBus や fcitx5 に依存しない） |
| **akaza-user-data** | Linux 版の学習データの保存と、暗号鍵の管理（鍵ファイル / Secret Service） |
| **libakaza** | かな漢字変換エンジンのコアロジック |
| **akaza-conf** | GUI 設定ツール (GTK4) |
| **akaza-dict** | GUI 辞書編集ツール (GTK4) |
| **akaza-data** | 開発者向けツール（変換テスト、言語モデル生成、精度評価など） |
| **ibus-sys** | IBus の Rust バインディング |

言語モデルに関するファイルは次のディレクトリにあります：

| ディレクトリ | 説明 |
|----------|------|
| [**default-model**](default-model/) | デフォルト言語モデルとシステム辞書の生成 |
| [**corpus-stats**](corpus-stats/) | コーパスからの n-gram 統計の生成 |

### akaza-data の使い方

`akaza-data` は開発者向けのツールで、CLI からかな漢字変換のテストや言語モデルの生成ができます。

```bash
# かな漢字変換を実行
akaza-data check きょうはいいてんきですね
# => 今日/は/いい/天気/です/ね

# JSON 形式で複数候補を表示
akaza-data check --format json --candidates 3 きょうはいいてんきですね

# ユーザー学習データを使用
akaza-data check --user-data きょうはいいてんきですね

# 変換精度を評価
akaza-data evaluate --corpus corpus.txt --model-dir /path/to/model
```

詳細は `akaza-data --help` または [akaza-data/README.md](akaza-data/README.md) を参照してください。

## 開発

### 開発用ビルド・実行（推奨）

開発中は `dev-install` プロファイル（`opt-level=2`, `codegen-units=16`, `lto=false`）を使うことで、release ビルドより大幅に高速にビルドできます。

```bash
# 初回のみ: debug 用 xml をインストール（ibus が target/ のバイナリを直接起動する）
sudo make dev-setup

# 以降の開発サイクル: ビルド + ibus restart のみ（install 不要）
make dev-run
```

`dev-setup` を実行すると、IBus の component xml がビルドディレクトリのバイナリを指すようになるため、`sudo make install` でバイナリをコピーする必要がなくなります。

> **注意**: `sudo make install` を実行すると `target/` 内のファイルが root 所有になり、以降のビルドで権限エラーが発生します。ビルドとインストールは必ず分けて実行してください:
> ```bash
> make            # ユーザー権限でビルド
> sudo make install  # root 権限でインストール（ビルドは走らない）
> ```

### ビルド

```bash
# すべてのクレートをビルド
cargo build --workspace

# リリースビルド
cargo build --workspace --release

# 開発用ビルド（高速）
make dev

# テスト実行
cargo test --workspace
```

### コードフォーマット

```bash
cargo fmt --all
```

### Lint

```bash
cargo clippy -- -D warnings
```

## ライセンス

MIT License

## THANKS TO

* [ibus-uniemoji](https://github.com/salty-horse/ibus-uniemoji) を参考に初期の実装を行いました
* [日本語入力を支える技術](https://gihyo.jp/book/2012/978-4-7741-4993-6) を読み込んで実装しました。この本がなかったら実装しようと思わなかったと思います

### 言語リソース・ツール

デフォルト言語モデルの構築にあたり、以下の言語リソースを利用しています。各プロジェクトの開発者・提供者の皆様に感謝いたします。

* **[日本語 Wikipedia](https://ja.wikipedia.org/)** — コーパス統計データの主要な元データとして利用しています（CC BY-SA 4.0、Wikimedia Foundation および各執筆者）
* **[青空文庫](https://www.aozora.gr.jp/)** — コーパス統計データの元データとして利用しています（著作権消滅作品）
* **[CC-100 Japanese](https://data.statmt.org/cc-100/)** — コーパス統計データの補助データとして利用しています（Common Crawl 由来、Conneau et al., ACL 2020）
* **[Vibrato](https://github.com/daac-tools/vibrato)** — 形態素解析器として使用しています（Apache-2.0）
* **[IPADIC (MeCab)](https://taku910.github.io/mecab/)** — Vibrato の辞書としてモデルビルド時に使用しています（NAIST/ICOT BSD-style ライセンス、奈良先端科学技術大学院大学）
* **[UniDic CSJ](https://clrd.ninjal.ac.jp/unidic/)** — システム辞書の読み情報の補完に使用しています（BSD-3-Clause / GPL / LGPL、UniDic Consortium）
* **[SudachiDict](https://github.com/WorksApplications/SudachiDict)** — システム辞書の固有名詞データの補完に使用しています（Apache-2.0、WAQ LLC）
* **[SKK-JISYO.L](https://skk-dev.github.io/dict/)** — かな漢字変換の主辞書として利用しています。同梱はしておらず、ユーザーが別途インストールします（GPL-2.0）
* **[anthy-unicode](https://github.com/fujiwarat/anthy-unicode)** — 変換精度の評価コーパスとして利用しています（Public Domain）
