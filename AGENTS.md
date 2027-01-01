# Claude Code Development Guidelines

このファイルには、Claude Code を使用してこのプロジェクトを開発する際のガイドラインを記載します。

**注意**: `CLAUDE.md` は `AGENTS.md` への symlink です。実体は `AGENTS.md` にあるので、編集時は `AGENTS.md` を変更してください。

## コミット前のチェックリスト

### 必須: コードフォーマット

**コミット前に必ず `cargo fmt` を実行してください。**

```bash
cargo fmt
```

これにより、Rust コードが統一されたスタイルでフォーマットされます。
PR 作成前にも必ず実行してください。

### 推奨: テスト実行

変更後にテストを実行して、既存機能が壊れていないことを確認してください。

#### Docker環境でのテスト（推奨）

ibus-akazaのテストはX11とIBusが必要なため、Docker環境での実行を推奨します：

```bash
# Dockerイメージのビルド（初回のみ）
make docker-test-build

# すべてのテストを実行
make docker-test

# Unit testsのみ
make docker-test-unit

# Integration testsのみ
make docker-test-integration

# E2E testsのみ（ibus-daemon 経由の変換）
make docker-test-e2e

# デバッグ用シェル
make docker-test-shell
```

Docker環境はGitHub Actions CIと同じ構成を使用しているため、ローカルでの動作がCIでも同じように動作します。

詳細は `ibus-akaza/DOCKER_TESTING.md` を参照してください。

#### 直接実行（libakaza等、X11不要なパッケージ）

```bash
# 全体のテスト
cargo test

# 特定のパッケージのみ
cargo test --package libakaza
cargo test --package akaza-data

# ibus-akazaのunit testsのみ（X11不要）
cargo test --lib --package ibus-akaza
```

### 推奨: Clippy チェック

コードの品質を確認するため、clippy を実行してください。

```bash
cargo clippy --all-targets --all-features
```

## コミットメッセージ

- 日本語または英語で記述
- 変更内容を簡潔に説明
- 複数の変更がある場合は箇条書きで記載
- Co-Authored-By を含める（自動化されている場合）

## ブランチ戦略

- `main`: 安定版ブランチ
- 機能追加やバグ修正は feature ブランチから PR を作成
- ブランチ名は内容が分かるように命名（例: `add-core-tests`, `fix-rsmarisa-migration`）

## PR 作成時

- **タイトルと本文は日本語で記述する**
- タイトルは変更内容を明確に
- **本文は日本語で記述すること** （このプロジェクトの方針）
- 本文には以下を含める：
  - Summary: 変更の概要
  - 変更内容の詳細
  - テスト結果（Docker環境での実行結果を含む）
  - 関連する Issue があれば記載（例: `Related: #354`）
- コメントも日本語で記述する

### PR のラベル

リリースノートは、PR のラベルで分類される（`.github/release.yml`）。PR を作ったら、次のどれか 1 つを必ず付けること。ラベルがない PR は「その他」に載る。

| ラベル | 付ける PR |
|---|---|
| `enhancement` | 使う人から見て、できることが増える・使い勝手が変わる |
| `bug` | 不具合を直す |
| `accuracy` | 変換結果をよくする（モデル、辞書、学習コーパス、スコアリング） |
| `performance` | 速度やメモリ使用量を改善する |
| `documentation` | ドキュメント、調査や実験の記録だけを変える |
| `internal` | 使う人には影響しない（CI、テスト、リファクタリング、開発用ツール、開発のルール） |
| `dependencies` | 依存関係を更新する（Dependabot の PR には自動で付く） |

迷ったら、使う人にとって一番大きい変化で選ぶ。複数付けた場合は、`.github/release.yml` で先に書いてある分類に載る。

外部の人はラベルを付けられないので、外部の人の PR にはマージする人が付ける。

## 開発フロー

1. main ブランチから最新版を取得: `git checkout main && git pull`
2. 新しいブランチを作成: `git checkout -b feature-name`
3. 変更を実装
4. **`cargo fmt` を実行** ← 重要！
5. テストを実行: `cargo test`
6. 変更をコミット: `git add -A && git commit -m "..."`
7. プッシュ: `git push -u origin feature-name`
8. PR を作成し、ラベルを付ける: `gh pr create --label <ラベル> ...`

## プロジェクト固有の注意事項

### テストについて

- libakaza の変更時は必ずテストを追加または更新
- 新機能には対応するテストを追加
- エッジケースのテストも考慮
- **テストが書きにくい箇所を見つけた場合**：
  - リファクタリングの機会として Issue に登録
  - テスタビリティ向上のための設計改善を検討
  - 依存関係が多すぎる、モックが困難などの問題を記録

#### テストのレイヤー

1. **Unit Tests**: 個別の関数やモジュールのテスト
   - FFIをモック化
   - 高速（<1秒）
   - `cargo test --lib` で実行

2. **Integration Tests**: モジュール間の連携テスト
   - `akaza-session` で、キー入力から表示内容と確定文字列までを IBus なしで検証
   - 中速（~10秒）
   - `cargo test --test integration` で実行

3. **E2E Tests**: 実際のIBusを使用したテスト
   - 本物の ibus-daemon を経由し、キー入力から確定文字列までを検証
   - `ibus-daemon` と `dbus-daemon` が必要（X11 は不要）。専用のものを一時ディレクトリで起動するので、普段使っている IBus には影響しない
   - 高速（数秒）。CI でも毎回実行される
   - `cargo test -p ibus-akaza --test e2e -- --ignored` で実行
   - fcitx5 のアドオンは本物の fcitx5 で検証する。手順は `fcitx5-akaza/README.md` を参照

4. **変換結果のテスト**: 実際のモデルと辞書を使い、打つキーから変換結果までを検証
   - issue やレビューで指摘された例を `akaza-session/tests/data/conversion.tsv` に並べてある。指摘された誤変換を直したら、ここに例を足す
   - モデルと SKK-JISYO.L が要るので、`make -C default-model evaluate` のあとに動かす。CI では model.yml が、作ったモデルで実行する
   - `cargo test --release -p akaza-session --test conversion -- --ignored` で実行

5. **ランダムな入力のテスト**: どんな入力でも成り立つはずの性質を、proptest で検証
   - 名前が `random_` で始まるテスト。キー操作、ローマ字からかなへの変換、学習データと辞書の保存にある
   - `cargo test` でも動く。たくさん試すときは `PROPTEST_CASES=40000 cargo test --release -p akaza-session --test integration random_` のように回数を増やす
   - 失敗すると、短く縮めた入力が表示される。原因を直したら、その入力をふつうのテストとして足す
   - 設計は `docs/adr/0032-proptest.md` を参照

#### テストが書きにくいコードについて

テストが書きにくいコードを発見した場合:

1. Issue を作成して記録
2. 以下の情報を含める:
   - なぜテストが書きにくいか
   - どのような依存関係があるか
   - リファクタリングの提案（あれば）
3. ラベル `testability` を付ける

これにより、将来的なリファクタリングの参考になります。

例: Issue #353 - CurrentState のテスト容易性改善

### 依存関係の更新

- Dependabot（`.github/dependabot.yml`）が毎週土曜に依存関係の更新 PR を作成する（minor/patch はグループ化）
- 重要な更新は手動で確認

### ドキュメント

- README.md は最新の状態に保つ
- コード内のコメントは日本語で記述可能
- 複雑なロジックには説明コメントを追加

### 設計判断の記録（ADR）

設計上の判断は `docs/adr/` に ADR (Architecture Decision Record) として残すこと。書き方とテンプレートは `docs/adr/README.md` と `docs/adr/template.md` を参照。

ADR を書くべきもの:
- 依存クレートの採用・置き換え・据え置き（例: chrono → jiff）
- ユーザーデータや設定ファイル、モデルのフォーマットに関わる判断
- 複数の選択肢を比較して選んだアーキテクチャ上の判断
- cargo-deny の advisory を ignore する判断（deny.toml のコメントからも ADR を参照する）

運用ルール:
- ファイル名は `NNNN-短い説明.md`（連番 4 桁）。追加したら `docs/adr/README.md` の一覧も更新する
- Accepted になった ADR は書き換えない。方針を変えるときは新しい ADR を書き、古い方の Status を `Superseded by NNNN` にする
- 判断を伴う PR では、同じ PR に ADR を含める
- 作業前に関連する ADR がないか `docs/adr/` を確認し、過去の判断と矛盾する変更をする場合は理由を新しい ADR に書く

---

## default-model/ — デフォルト言語モデル生成

`default-model/` ディレクトリは、Akaza のデフォルト言語モデルとシステム辞書を生成する。corpus-stats の統計データをダウンロードし、コーパス補正を適用してモデルを訓練し、marisa-trie 形式のモデルを生成する。

### ビルド

```bash
# akaza-data をローカルビルド (default-model/Makefile が自動的に ../target/release を PATH に追加)
cargo build --release -p akaza-data

# モデルビルド (初回は corpus-stats tarball をダウンロード)
make -C default-model

# 評価
make -C default-model evaluate

# AJIMEE-Bench で評価 (問題データは実行時に work/ へダウンロードする)
make -C default-model evaluate-ajimee

# ルートからの convenience target
make model
make evaluate
make evaluate-ajimee
```

### パイプライン

1. **corpus-stats ダウンロード** — akaza-corpus-stats GitHub Release → `default-model/work/`
2. **モデル訓練** — `learn-corpus` でコーパス補正適用 → `default-model/data/unigram.model`, `default-model/data/bigram.model`
3. **システム辞書構築** — vocab + corpus + UniDic → `default-model/data/SKK-JISYO.akaza`
4. **評価** — anthy-corpus テストセットで評価 (corpus.4.txt は除外)

### AJIMEE-Bench の扱い

AJIMEE-Bench のコード・問題データ・問題文を含む出力は、ライセンスの都合でリポジトリに入れないこと。テストやドキュメントにも問題文を引用しない。詳細は `docs/src/internals/evaluation.md` を参照。

### 評価スコア履歴

`default-model/README.md` の「評価スコア履歴」セクションに、`make evaluate` による再現率の推移が記録されている。モデル変更時はここを参照して退行がないか確認すること。

### 評価結果のレビュー

変換精度の評価結果は、報告したり判断に使ったりする前に、自然言語処理（NLP）の専門家を自認するエージェントにレビューさせること。レビューは、評価をしたエージェントとは別のエージェントが行う。

### 変換テスト（akaza-data check）

`akaza-data check` で CLI からかな漢字変換の動作を確認できる。

```bash
# 基本的な変換テスト
cargo run --release -p akaza-data -- check "ごじょうほう"
# => ご/情報

# 各文節の候補を表示（-n で候補数指定）
cargo run --release -p akaza-data -- check -n 3 "ごじょうほう"

# JSON 形式で候補とコストを表示（分節・候補の詳細確認に便利）
cargo run --release -p akaza-data -- check -n 3 -f json "ごじょうほう"

# k-best: 上位 k 個の分節パターンをスコア付きで表示
cargo run --release -p akaza-data -- check -k 3 "ごじょうほう"
```

### データフォーマット

#### default-model/training-corpus/*.txt (学習コーパス)

`漢字/よみ` のスペース区切り。`;; ` で始まる行はコメント。

```
僕/ぼく の/の 主観/しゅかん では/では そう/そう です/です
```

Three tiers with different training epoch counts:
- **must.txt** — Must convert correctly (10,000 epochs). Shipping quality gate.
- **should.txt** — Should convert correctly (100 epochs). Send PRs here.
- **may.txt** — Nice to have (10 epochs).

Words in corpus files are automatically registered in the system dictionary. Delta parameter (2000) controls corpus influence strength.

**重要**: コーパスの単語境界は vibrato (ipadic) のトークナイズ結果に合わせること。ただし読みは vibrato の出力を鵜呑みにせず、文脈に合った正しい読みを書くこと。vibrato は「行って」を「おこなって」、「日本」を「にっぽん」と読むなど、文脈を無視した読みを返すことがある。`default-model/scripts/tokenize-line.sh` で単語境界を確認し、読みは自分で正しく付ける。vibrato の辞書は `default-model/work/vibrato/ipadic-mecab-2_7_0/system.dic` にある（`make -C default-model` 実行後に生成される）。

**重要**: bigram モデルは BOS（文頭）・EOS（文末）をトークンとして使用するため、コーパスには原則として完全な文を追加すること。

```bash
# 単一文の確認
./default-model/scripts/tokenize-line.sh "買い物に行ってくる"
# => 買い物/かいもの に/に 行って/おこなって くる/くる
# ※ 単語境界(4トークン)は正しいが、読み「おこなって」は誤り
# ※ コーパスでは: 買い物/かいもの に/に 行って/いって くる/くる
```

#### default-model/dict/SKK-JISYO.akaza

SKK dictionary format. For vocabulary not in SKK-JISYO.L.

```
きめつのやいば /鬼滅の刃/
かなにゅうりょく /かな入力/仮名入力/
```

Format: `よみ /候補1/候補2/.../`

#### default-model/anthy-corpus/*.txt (評価用コーパス)

Evaluation data from anthy-unicode. Each line is pipe-delimited reading + expected kanji pair. corpus.4.txt is excluded from evaluation (contains known error cases).

**重要**: Anthy コーパスは評価専用。学習には使わないこと。ここでいう学習には、n-gram の統計や学習コーパスに入れることだけでなく、重み・しきい値・コスト計算の定数などの値を決めることも含む。`corpus.*.txt` のどのファイルでも、その一部だけでも同じ。値の調整には、Anthy 以外のデータ（CC-100 など）を使う。

ただし、評価の結果を見てスコアリングに問題があると判断したときに、`should.txt` に例文を足して調整するのはよい。これは最後の微調整であり、上のルールとは矛盾しない。

**注意**: anthy コーパスの表記基準に合わせる必要はない。表記スタイルの違い（ください/下さい、ない/無い 等）は誤変換ではない。

### Evaluate フィルタリング

`default-model/evaluate-filter/` に評価結果のフィルタリング定義がある:

- **`accept.tsv`** — `入力読み\t許容するakaza出力\tcorpus期待値\t理由` 形式
- **`ignore.txt`** — 評価から除外する入力
- **`scripts/filter-evaluate.py`** — bad.txt をフィルタして Real BAD を算出

accept.tsv に入れてよいもの:
- 漢字↔ひらがな のスタイル差（綺麗/きれい、沢山/たくさん、出来る/できる 等）
- カタカナ↔ひらがな のスタイル差（ダメ/だめ、アホ/あほ 等）
- corpus 側が怪しいケース（再製紙→再生紙 等）

accept.tsv に入れてはいけないもの:
- Wikipedia 由来の珍語が勝っているケース → 修正すべき本当のバグ
- 明らかに日本語として不自然な出力
- **補助動詞のひらがな→漢字変換**: 「やってみる→やって見る」は誤り
- **送り仮名の省略が不自然なケース**

### BAD エントリの分類方法

1. **表記揺れ**（→ accept.tsv）: どちらも日本語として正しいケース
2. **口語分節崩壊**（→ should.txt）: 口語表現が別の漢字列に化ける
3. **bigram 不足**（→ should.txt）: 隣接単語ペアの共起スコア不足
4. **Wikipedia 偏り**（→ should.txt）: 専門用語が日常語のスコアを上回る
5. **熟語不足**（→ should.txt or dict/SKK-JISYO.akaza）
6. **wordplay・意味不明**（→ ignore.txt）
7. **corpus 側の問題**（→ accept.tsv with corpus_wrong）

### コーパス育成の方針

#### should.txt に追加すべきパターン
- **一方向の同音異義語**: 逆方向の誤変換が少ないもの
- **Wikipedia 偏りの矯正**: 日常語が Wikipedia 用語に負けるケース
- **分節崩壊の修正**: 口語表現の正しい分節
- **珍妙変換**: 一般表現が古典漢字に化けるケース

#### may.txt 追加時の危険パターン
- **助詞と同じ読みを持つ漢字**: 煮/に、荷/に 等。大量退行を引き起こす
- **高頻度基本語と同じ読み**: 気/木、見/診 等。数十件単位の退行が発生する
- **退行チェック**: 追加後は必ず evaluate を実行すること

### チューニング知見

- **双方向同音異義語の罠**: `各/書く/核` 等は should.txt での調整が困難。辞書の複合語エントリで対処
- **退行チェックの必須化**: evaluate 後 sort して diff すること
- **珍妙パターン**: Wikipedia 由来の歴史人物名や古典漢字が高スコアになる場合、辞書登録+コーパスで対処
- **vocab 由来の熟字訓・難読語**: corpus-stats の vocab 生成（threshold=16）では、読みの文字数と表層形の文字数の乖離をチェックしていない。そのため Vibrato が出力する熟字訓・難読語がそのまま辞書に入る。以下は読みよりも漢字の方が文字数が多いエントリの例:
  - 2.0x: `ご → 豆汁/豆油`
  - 1.5x: `ぐみ → 胡頽子`、`けら → 啄木鳥`、`しめ → 七五三`、`びん → 保栄茂`、`ふし → 五倍子`、`ぶな → 山毛欅`、`もず → 百舌鳥`
  - 1.06〜1.25x: 中黒（・）を含む企業名・新聞名（ル・マン後、アイ・オー・データ機器 等）
- **BOS bigram の過剰学習に注意**: コーパスエントリが文頭（BOS）から始まると、`BOS→最初の単語` の bigram が epochs × delta 分だけ加算される。should.txt (100 epochs × delta 2000 = 200,000) でも bigram コストが負の値になりうる。これにより、本来低頻度の単語が文頭で最優先候補になるバグが発生する。実例: `肢体/したい 不自由/ふじゆう の/の 方/かた` により `BOS→肢体` のコストが -0.30 まで下がり、「したい」と入力すると常に「肢体」が1位になった。**対策**: 特定の bigram を強化したい場合は、その単語を文頭に置かず、前に別の単語を付けて文中に配置する（例: `重度/じゅうど の/の 肢体/したい ...`）。同じ理由で、EOS bigram（最後の単語→EOS）も文末の単語が過剰に強化されうる
- **check コマンドのモデルパス**: `akaza-data check` はデフォルトでインストール済みモデルを読み込む。ビルドしたモデルで動作確認するには `--model-dir default-model/data` を指定すること
- **変換結果の調査方法**: 変換がおかしい場合の調査手順:
  1. `akaza-data check -n 5 -f json --model-dir default-model/data "よみ"` で候補とコストを確認
  2. `akaza-data check -k 5 --model-dir default-model/data "よみ"` で k-best パスの viterbi/unigram/bigram コスト内訳を確認
  3. `akaza-data dump-unigram-dict default-model/data/unigram.model | grep "問題の単語"` で unigram LM のエントリとコストを確認
  4. `akaza-data dump-bigram-dict default-model/data/unigram.model default-model/data/bigram.model | grep "問題の単語"` で bigram のエントリを確認（特に `__BOS__` や `__EOS__` との組み合わせ）
  5. wfreq の生データは `akaza-corpus-stats/work/vibrato-ipadic.wfreq` で確認可能
- **コスト計算の仕組み**: 最終的な候補コスト = Σ(unigram node cost + bigram edge cost) の累積。unigram コストは `-log₁₀((count + α) / (total + α + unique))` で計算。bigram edge コストは、LM の値（2 語が並ぶ同時確率のコスト）から前後の語の unigram コストを引いたもので、unigram と足すと条件付き確率になる（負にもなる。`docs/adr/0016-conditional-bigram-cost.md` を参照）。bigram edge が LM にない場合は固定の 3.0 が適用される。unigram が LM にない場合は `calc_cost(0, ...)` のフォールバック値（約10〜12）が適用される
- **ひらがな候補のLM参照**: graph_builder で、ひらがな候補が SKK 辞書に登録されている場合は辞書候補パスで処理され LM スコアが参照される。辞書に未登録のひらがな候補はフォールバックパス（`word_id_and_score=None`）で処理され、LM の実際の頻度に関係なく固定の高コストが適用される
- **k-best の k 値の制約**: convert 時の k-best パス数は速度面の制約から k=5 程度が現実的な上限。k を大きくすると候補パターンは増えるが、パフォーマンスが悪化する。辞書複合語の登録だけでは viterbi コストが高く k-best に乗らないケースがあるため、k を増やすのではなく unigram/bigram のスコア調整で対処すること

### デフォルトモデルの Release

アプリの `v*` タグ push 時に GitHub Actions (`.github/workflows/model.yml`) がモデルビルド+評価を実行し、`akaza-default-model.tar.gz` と .deb 4 つ（`ibus-akaza`、`fcitx5-akaza`、`akaza-common`、`akaza-default-model`）を同じ GitHub Release に添付する。

.deb は `debian/` と `scripts/build-deb.sh` で作り、`scripts/test-deb.sh` で Ubuntu のコンテナにインストールし、ibus と fcitx5 それぞれを経由した変換まで確かめる。`/usr` にインストールするファイルを増やしたら、`Makefile` だけでなく `debian/*.install` にも足すこと（`fcitx5-akaza` の分は `fcitx5-akaza/CMakeLists.txt` の install で決まる）。設計は `docs/adr/0009-deb-packages.md` と `docs/adr/0015-split-common-deb.md` を参照。

---

## corpus-stats/ — コーパス統計データ生成

`corpus-stats/` ディレクトリは、Akaza 用の n-gram 統計データを生成するパイプライン。日本語 Wikipedia (CirrusSearch ダンプ)、青空文庫、CC-100 Japanese をトーカナイズし、unigram/bigram の wordcnt trie と語彙ファイルを生成する。

### ビルド

```bash
# git submodule の初期化 (青空文庫テキスト)
git submodule update --init corpus-stats/aozorabunko_text

# akaza-data をローカルビルド
cargo build --release -p akaza-data

# ビルド (jawiki + 青空文庫のみ)
make -C corpus-stats

# CC-100 込みビルド
make -C corpus-stats all-full

# 配布用成果物の生成
make -C corpus-stats dist        # dist/ (jawiki + 青空文庫)
make -C corpus-stats dist-full   # dist-full/ (jawiki + 青空文庫 + CC-100)

# ルートからの convenience target
make corpus-stats
```

### Makefile 変数

- `CIRRUS_DATE`: Wikipedia ダンプの日付 (デフォルト: `20251229`)
- `CC100_LIMIT`: CC-100 の処理文書数上限 (デフォルト: `5000000`、`0` で無制限)
- `TOKENIZER_OPTS`: `akaza-data tokenize` への追加オプション

### パイプライン

```
Wikipedia CirrusSearch (.json.gz)
    → extract-cirrus.py → corpus-stats/work/jawiki/extracted/
    → akaza-data tokenize → corpus-stats/work/jawiki/vibrato-ipadic/

青空文庫 (corpus-stats/aozorabunko_text submodule)
    → akaza-data tokenize → corpus-stats/work/aozora_bunko/vibrato-ipadic/

CC-100 Japanese (ja.txt.xz)
    → extract-cc100.py → corpus-stats/work/cc100/extracted/
    → akaza-data tokenize → corpus-stats/work/cc100/vibrato-ipadic/

統計生成:
    jawiki + aozora       → wfreq → vocab / unigram.trie / bigram.trie → corpus-stats/dist/
    jawiki + aozora + cc100 → *-full → corpus-stats/dist-full/
```

### Key Files

- `corpus-stats/Makefile` — ビルドパイプライン全体の定義
- `corpus-stats/scripts/extract-cirrus.py` — CirrusSearch NDJSON → `<doc>` 形式変換
- `corpus-stats/scripts/extract-cc100.py` — CC-100 → `<doc>` 形式変換 (品質フィルタ付き)
- `corpus-stats/mecab-user-dict.csv` — Vibrato ユーザー辞書
- `corpus-stats/reading-table.tsv` — 複数の読みがある語の読みの割合 (`scripts/make-reading-table.py` で作る)
- `corpus-stats/NOTICE` — 生成データのライセンス情報

### CC-100 フィルタ

`corpus-stats/scripts/extract-cc100.py` は文書単位で以下のフィルタを適用:
1. 最小文書長 (200 文字未満を除外)
2. ひらがな比率 (10% 未満を除外)
3. 行の繰り返し (30% 以上重複行で除外)
4. 制御文字・私用領域の除去

### corpus-stats の Release

CalVer (`YYYY.MMDD.PATCH`)。ローカルビルド + `gh` CLI で `make -C corpus-stats release` を実行。
