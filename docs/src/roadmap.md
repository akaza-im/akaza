# 将来計画

akaza をより良い IME にするために、次に何をするかをまとめる。
2026 年 12 月時点の案であり、決定事項ではない。設計を決めたときは [ADR](https://github.com/akaza-im/akaza/tree/main/docs/adr) に残す。

他の IME の動きは [OSS 日本語 IME の動向調査 (2026-12)](internals/notes/oss-ime-trends-2026-12.md) にまとめた。

## 目指す姿

akaza の出発点は「いじりやすく、特定の企業に依存せず、誰でもモデルを作り直せる」ことである。計画でもこれを守る。

- 変換は手元で完結し、入力した内容を外に送らない
- 標準のモデルは、公開されたデータと手順から誰でも作り直せる
- GPU のない普通の PC で、待たずに使える

## 現在地

v2026.1219.0 を公開ベンチマークで測った。akaza 以外の列は [Jasmine のモデルカード](https://huggingface.co/pakutoma/jasmine-conversion)の値。

| 指標 | akaza | Mozc + 拡張辞書 | zenz-v3.2-small | Jasmine 1 GB |
|---|---|---|---|---|
| AJIMEE-Bench Acc@1 | 51.5% | 55.0% | 85.0% | 84.5% |
| AJIMEE-Bench CER | 5.9% | 5.0% | 1.8% | 1.6% |
| Anthy corpus.1 Acc@1 | 63.7% | 63.7% | 69.7% | 70.4% |
| Anthy corpus.1 CER | 5.6% | 5.7% | 4.5% | 4.4% |

**統計方式の Mozc とほぼ並んでいるが、新しい方式には差を付けられている。**

次に、正解がどこで失われているかを調べた。

| 正解が含まれる割合 | AJIMEE-Bench | Anthy corpus.1 |
|---|---|---|
| 第 1 候補 | 51.5% | 63.7% |
| k-best の 10 パスのどれか | 56.0% | 67.9% |
| 10 パスの各文節の候補（上位 10 件）の組み合わせ | 90.0% | 95.2% |

ここから 2 つのことが言える。

- **正解の材料はほとんど揃っている。** 足りないのは辞書よりも、候補を選ぶ力である。
- **今の k-best を並べ替えるだけでは伸びない。** k-best は文節の区切り方の違いを列挙するもので、上限が 56% にとどまる。k を 30 に増やしても 58.0% だった。文節ごとの候補まで含めて選び直す必要がある。

<details>
<summary>計測条件</summary>

- 配布モデル v2026.1219.0 と SKK-JISYO.L を使用。学習データなし、リランキングの重みは既定値
- `akaza-data check -k 10 -n 10 -f json` の出力を集計
- AJIMEE-Bench は 200 問。入力をひらがなに直して渡し、全角と半角は区別した。100 問に付いている左文脈は、渡す手段がないので使っていない
- Anthy corpus.1 は 1,743 問。`akaza-data evaluate` と同じく全角数字を半角に揃えた
- CER は全問の編集距離の合計を、正解の文字数の合計で割ったもの
- 他の IME の値とは、辞書や左文脈の有無などの条件が完全には揃っていない

</details>

## 優先順位

| 順 | 取り組み | ねらい | 規模 |
|---|---|---|---|
| 1 | [ベンチマークの整備](#1-ベンチマークの整備) | 以降の改善を正しく測る | 小 |
| 2 | [前の文脈を変換に使う](#2-前の文脈を変換に使う) | 続けて打つときの同音異義語を減らす | 小〜中 |
| 3 | [文節の候補まで含めた選び直し](#3-文節の候補まで含めた選び直し) | 変換精度を大きく上げる | 大 |
| 4 | [入力状態の管理を共通にする](#4-入力状態の管理を共通にする) | Linux 版と Windows 版に同じ機能を届ける。fcitx5 の土台 | 中〜大 |
| 5 | [fcitx5 対応](#5-fcitx5-対応) | Linux の利用者を広げる | 中 |
| 6 | [入力体験の改善](#6-入力体験の改善) | 毎日の手間を減らす | 項目ごとに小〜中 |

1 と 2 は小さく、すぐに始められる。3 が精度の本命である。4 は 3 と並行して進められる。

### 1. ベンチマークの整備

関連: [#600](https://github.com/akaza-im/akaza/issues/600)

- `akaza-data` で AJIMEE-Bench を評価できるようにする。Acc@1、CER、上の表の「組み合わせの上限」を出す
- 左文脈のある問題とない問題を分けて集計する
- 1 打鍵ごとの変換時間の中央値と 95 パーセンタイルを、精度と並べて出す
- 評価用のデータを学習に使わない。`training-corpus` は Anthy コーパスの誤変換を見ながら育ててきたので、Anthy の再現率は実力より高めに出ている可能性がある。調整に使っていないデータでも確かめる

### 2. 前の文脈を変換に使う

**対応済み（既定でオン）。** 設計は [ADR 0012](https://github.com/akaza-im/akaza/blob/main/docs/adr/0012-use-previous-commit-as-context.md)、既定をオンにした理由は [ADR 0017](https://github.com/akaza-im/akaza/blob/main/docs/adr/0017-enable-left-context-by-default.md) にある。

以前の変換 API は読みだけを受け取り、毎回文頭 (BOS) から始まるものとして計算していた。文の途中で確定すると、その前の言葉は使われなかった。

- 変換 API に左文脈を渡し、BOS の代わりに直前の単語から bigram と skip-bigram を計算する
- 左文脈には、IME が覚えておいた直前の確定内容を使う。IBus の surrounding text は使わない ([#254](https://github.com/akaza-im/akaza/issues/254))

### 3. 文節の候補まで含めた選び直し

今の[リランキング](internals/notes/reranking.md)は、5 個の重みを手で決めて k-best パスを並べ替えている。これを、ラティスの候補を文頭から順に選び直し、重みをデータから学習する方式に広げる。

2026-12 に試作した結果は[Jasmine との精度差の調査と選び直しの試作](internals/notes/jasmine-gap-2026-12.md)にある。

**進め方**

1. 今あるコスト（unigram、bigram、skip-bigram、トークン数）だけを特徴量にして、ビームサーチと学習の仕組みを作る
2. 文字 n-gram、単語 trigram、前の文脈との関連度を特徴量に加え、効いたものだけを残す
3. 精度、変換時間、モデルの大きさを比べて採否を決め、ADR に残す

**まず決定木で試す。** Jasmine の結果から、ニューラルを使わなくても大きく伸びる見込みがある。CPU で速く、公開データから作り直しやすいので、akaza の方針に合う。

**過去の失敗を繰り返さない。** [構造化パーセプトロン](internals/notes/structured-perceptron-evaluation.md)では、少量の手作業コーパスで単語ごとの重みを学習し、過学習で悪化した。今回は少数の一般的な特徴量に絞り、コーパスから作った数万文以上で学習する。

**主な課題**

- **読みの正しさ**: 学習データには正しい読みが要る。Vibrato の読みは文脈を無視することがあるので、そのまま正解にはできない
- **モデルの大きさ**: Jasmine の統計は最小でも約 1 GB ある。akaza の bigram / skip-bigram は約 100 MB で、どこまで増やしてよいかを決める必要がある
- **コーパス**: 今の統計は Wikipedia、青空文庫、CC-100 から作っている。FineWeb-2 などを加えると口語に強くなる可能性があるが、GitHub Actions で処理できる量には限りがある

#### ニューラルモデルの扱い

決定木で足りなかった場合の次の手とする。導入するとしても、**任意で追加する機能**にし、なくても今の変換が使えるようにする。

- zenz の重みは CC BY-SA 4.0 で、同梱するなら配布条件の確認が要る
- 他者の重みを標準にすると、「誰でもモデルを作り直せる」という特徴が薄れる
- Setsuna IME のように、約 15 MB で CPU だけでも速いモデルがあるので、大きさと速さは以前ほどの壁ではない

### 4. 入力状態の管理を共通にする

関連: [#353](https://github.com/akaza-im/akaza/issues/353)、[#354](https://github.com/akaza-im/akaza/issues/354)

「入力中」「変換中」といった状態の管理を、今は Linux 版 (`ibus-akaza`)、[macOS 版](https://github.com/akaza-im/mac-akaza)、[Windows 版](https://github.com/akaza-im/akaza-ime)がそれぞれ実装している。機能を足すたびに 3 回作ることになり、動きも揃わない。

- キー入力を受け取り、表示内容と確定文字列を返す部分は、OS に依存しない crate `akaza-session` に切り出した（[ADR 0013](https://github.com/akaza-im/akaza/blob/main/docs/adr/0013-extract-session-crate.md)）。`ibus-akaza` はこの上で動いている
- Windows 版は、動きを確認しながら移す
- macOS 版は移さず、Swift の実装を続ける。IME が落ちるとログアウトするまで復帰できないため、IME のプロセスに Rust を入れない（[mac-akaza の ADR 0001](https://github.com/akaza-im/mac-akaza/blob/main/docs/adr/0001-do-not-use-akaza-session.md)）

Karukan は同じ構成で、共通の crate に fcitx5 用と macOS 用のフロントエンドをつないでいる。

### 5. fcitx5 対応

関連: [#170](https://github.com/akaza-im/akaza/issues/170)、[#226](https://github.com/akaza-im/akaza/issues/226)

4 で切り出した crate に C API を付け、薄い C++ のアドオンから呼ぶ（[ADR 0014](https://github.com/akaza-im/akaza/blob/main/docs/adr/0014-fcitx5-addon.md)）。IBus 版は、GNOME の標準なので続ける。

入力・変換・確定とメニューは `fcitx5-akaza` で動いていて、.deb もある。

パッケージ ([#291](https://github.com/akaza-im/akaza/issues/291)) も合わせて用意すると、試してもらいやすくなる。

### 6. 入力体験の改善

互いに独立しているので、手の空いたときに進められる。上から順に勧める。

| 項目 | 内容 | 関連 |
|---|---|---|
| パスワード欄などでの配慮 | 入力欄の種類を IBus から受け取り、秘密の入力欄では学習とサジェストを止める | |
| 単語の抑制 | 出したくない候補を利用者が選んで消せる。学習の取り消しもできるようにする | [#123](https://github.com/akaza-im/akaza/issues/123) |
| ユーザー辞書の取り込み | Mozc / Google 日本語入力の形式を読めるようにし、乗り換えやすくする | |
| 予測変換 | 今のサジェストは、打った読み全体の変換候補を出す。学習した語句の続きも出せるようにする | [#175](https://github.com/akaza-im/akaza/issues/175) |
| 英単語の混在 | 日本語入力のまま、英単語・URL・コマンドを打てるようにする | [#194](https://github.com/akaza-im/akaza/issues/194) |
| 再変換 | 確定した文字を選んで変換し直せるようにする | |
| 自信のない箇所の表示 | ライブ変換で、候補の差が小さい文節をかなのまま残すか、印を付ける | |

## 当面やらないこと

- **クラウド変換**（[#118](https://github.com/akaza-im/akaza/issues/118) の Google CGI API を含む）: 入力した内容を外に送ることになる
- **音声入力、LLM による文章の書き換え**: 変換エンジンとは別の道具で実現でき、少人数で保守するには大きすぎる
- **trigram を今の Viterbi に組み込むこと**: モデルが大きくなり、探索も遅くなる。必要なら 3 の特徴量として使う
- **ニューラルモデルの標準搭載**: 3 の結果を見てから判断する

## 既存の文書にある案の扱い

| 案 | 書かれている場所 | 扱い |
|---|---|---|
| trigram 以上の n-gram | [README](https://github.com/akaza-im/akaza#今後の改善案)、[リランキング](internals/notes/reranking.md) | 3 の特徴量として試す |
| ニューラル言語モデル | README | 3 の次の手 |
| skip-gram 埋め込み | リランキング | 3 の特徴量の候補 |
| 重みの自動調整、ルールによる減点 | リランキング、[評価レポート](internals/notes/reranking-evaluation-report.md) | 3 に含める |
| 構造化パーセプトロンの改良 | [評価レポート](internals/notes/structured-perceptron-evaluation.md) | 3 に置き換える |
| 文節区切りの改善 | README | 3 で改善するかを見て、残りは辞書とコーパスで直す |
| 予測変換 | README | 6 に含める |
| LLM による学習コーパスの拡充 | README | 続ける。3 の学習データにも使えるかを確かめる |
| 暗号化の鍵を macOS の Keychain に置く | [ユーザーデータの保護](internals/data-protection.md) | macOS 版の課題として残す |
| 助数詞の拡充 | [数値+助数詞変換の再設計](internals/notes/numeric-counter-redesign.md)、[#466](https://github.com/akaza-im/akaza/issues/466) | 続ける |

## 最初の一歩

1. AJIMEE-Bench の評価を `akaza-data` に入れる
2. 直前に確定した内容を左文脈として渡す試作をし、左文脈のある 100 問で効果を測る
3. 今あるコストだけを使って、ラティスの選び直しを試作する。Acc@1 が 51.5% からどこまで伸びるかで、その先に進むかを決める
