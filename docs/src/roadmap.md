# 将来計画

akaza をより良い IME にするために、次に何をするかをまとめる。
2026 年 12 月 24 日時点の案であり、決定事項ではない。設計を決めたときは [ADR](https://github.com/akaza-im/akaza/tree/main/docs/adr) に残す。

他の IME の動きは [OSS 日本語 IME の動向調査 (2026-12)](internals/notes/oss-ime-trends-2026-12.md) にまとめた。

## 目指す姿

akaza の出発点は「いじりやすく、特定の企業に依存せず、誰でもモデルを作り直せる」ことである。計画でもこれを守る。

- 変換は手元で完結し、入力した内容を外に送らない
- 標準のモデルは、公開されたデータと手順から誰でも作り直せる
- GPU のない普通の PC で、待たずに使える

## 現在地

v2026.1223.0 を公開ベンチマークで測った。Mozc、zenz、Jasmine の列は [Jasmine のモデルカード](https://huggingface.co/pakutoma/jasmine-conversion)の値。

| 指標 | akaza (v2026.1219.0) | akaza (v2026.1223.0) | Mozc + 拡張辞書 | zenz-v3.2-small | Jasmine 1 GB |
|---|---|---|---|---|---|
| AJIMEE-Bench Acc@1 | 51.5% | **68.5%** | 55.0% | 85.0% | 84.5% |
| AJIMEE-Bench CER | 5.9% | **3.5%** | 5.0% | 1.8% | 1.6% |
| Anthy corpus.1 Acc@1 | 63.7% | **66.4%** | 63.7% | 69.7% | 70.4% |
| Anthy corpus.1 CER | 5.6% | **5.2%** | 5.7% | 4.5% | 4.4% |

統計方式の Mozc を上回ったが、新しい方式とはまだ差がある。伸びの大部分は、かぎ括弧の修正 ([#627](https://github.com/akaza-im/akaza/pull/627)) と、2-gram の計算式の変更 ([ADR 0016](https://github.com/akaza-im/akaza/blob/main/docs/adr/0016-conditional-bigram-cost.md)) による。

正解の材料は、ほとんど候補の中にある。

| 正解が含まれる割合 | AJIMEE-Bench | Anthy corpus.1 |
|---|---|---|
| 第 1 候補 | 68.5% | 66.4% |
| k-best の 10 パスのどれか | 73.0% | 70.3% |
| 10 パスの各文節の候補（上位 10 件）の組み合わせ | 93.0% | 95.8% |

変換時間は、1 文字打つごとに変換し直した場合で、中央値 0.8 ms、95 パーセンタイル 3.3 ms である（クラウドの 4 コアの Linux 環境での値）。

<details>
<summary>計測条件</summary>

- 配布モデルと SKK-JISYO.L を使用。学習データなし、リランキングの重みは既定値
- AJIMEE-Bench は 200 問で、`akaza-data evaluate-ajimee` の値。v2026.1223.0 では、100 問に付いている左文脈も渡した。左文脈を渡さないと 68.0%。v2026.1219.0 には左文脈を渡す手段がなかった
- Anthy corpus.1 は 1,743 問。全角数字を半角に揃えた
- 変換時間は、`akaza-data bench` で corpus.1 の 100 文を変換したもの
- 他の IME の値とは、辞書や左文脈の有無などの条件が完全には揃っていない
- 指標の定義は[評価方法](internals/evaluation.md)を参照

</details>

## 終わったこと

2026 年 12 月 22 日の版で挙げた 6 項目のうち、次の 4 つは大部分が終わった。

| 取り組み | 結果 |
|---|---|
| ベンチマークの整備 | `akaza-data evaluate-ajimee` で AJIMEE-Bench を測れる ([#611](https://github.com/akaza-im/akaza/pull/611))。左文脈のある問題とない問題も分けて集計する |
| 前の文脈を変換に使う | 直前に確定した語を変換に使う。既定でオン ([ADR 0012](https://github.com/akaza-im/akaza/blob/main/docs/adr/0012-use-previous-commit-as-context.md)、[0017](https://github.com/akaza-im/akaza/blob/main/docs/adr/0017-enable-left-context-by-default.md)) |
| 入力状態の管理を共通にする | OS に依存しない crate `akaza-session` に切り出し、IBus 版と fcitx5 版が使っている ([ADR 0013](https://github.com/akaza-im/akaza/blob/main/docs/adr/0013-extract-session-crate.md))。残りは [Windows 版](#2-windows-版を-akaza-session-に移す) |
| fcitx5 対応 | アドオン `fcitx5-akaza` と .deb を配布している ([ADR 0014](https://github.com/akaza-im/akaza/blob/main/docs/adr/0014-fcitx5-addon.md)、[0015](https://github.com/akaza-im/akaza/blob/main/docs/adr/0015-split-common-deb.md))。残りは[実機での確認](#3-fcitx5-版を実機で確かめ入れやすくする) |

macOS 版は `akaza-session` に移さず、Swift の実装を続ける。IME が落ちるとログアウトするまで復帰できないため、IME のプロセスに Rust を入れない（[mac-akaza の ADR 0001](https://github.com/akaza-im/mac-akaza/blob/main/docs/adr/0001-do-not-use-akaza-session.md)）。

## これからやること

| 順 | 取り組み | ねらい | 規模 |
|---|---|---|---|
| 1 | [入力体験の改善](#1-入力体験の改善) | 毎日の手間を減らす | 項目ごとに小〜中 |
| 2 | [Windows 版を akaza-session に移す](#2-windows-版を-akaza-session-に移す) | Linux 版と同じ機能を届ける | 中 |
| 3 | [fcitx5 版を実機で確かめ、入れやすくする](#3-fcitx5-版を実機で確かめ入れやすくする) | Linux の利用者を広げる | 小〜中 |
| 4 | [変換精度をさらに上げる](#4-変換精度をさらに上げる) | 新しい方式との差を縮める | 大 |

1 を本命とする。2 と 3 は 1 と並行して進められる。1 の機能の多くは `akaza-session` に入れるので、2 が済むと Windows 版にも届く。

### 1. 入力体験の改善

互いに独立しているので、手の空いたときに進められる。上から順に勧める。

| 項目 | 今の状態 | やること | 関連 |
|---|---|---|---|
| 単語の抑制 | 間違えて学習した単語は、候補を選んで Ctrl+Delete で忘れさせられる。辞書にある単語は候補に残る | 辞書にある単語も、候補に出さないようにできるようにする。隠した単語を戻す手段も用意する | [#123](https://github.com/akaza-im/akaza/issues/123) |
| ユーザー辞書の取り込み | SKK 形式だけ読める | Mozc / Google 日本語入力の形式を読めるようにし、乗り換えやすくする | |
| 予測変換 | 設定でオンにすると、1 回で確定した語句の続きを、サジェストに出す | 分けて確定した語句もつなげて出せるようにする。macOS 版でも出せるようにする | [#175](https://github.com/akaza-im/akaza/issues/175) |
| 打ち間違いの補正 | かなにならない文字が残るか、変換結果が文として不自然なら、1 か所を直して変換する ([ADR 0020](https://github.com/akaza-im/akaza/blob/main/docs/adr/0020-correct-romaji-typos.md)) | 2 か所以上の打ち間違いや、文字の抜けも直せるようにする。macOS 版でも使えるようにする | |
| 英単語の混在 | 大文字で始まる語と `http://`、`https://` で始まる URL は、変換せずに残る | 小文字で始まる英単語やコマンドも、日本語入力のまま打てるようにする | [#194](https://github.com/akaza-im/akaza/issues/194) |
| 再変換 | 手段がない | 確定した文字を選んで変換し直せるようにする | |
| 自信のない箇所の表示 | ライブ変換は、すべてを漢字にして見せる | 候補の差が小さい文節をかなのまま残すか、印を付ける | |

### 2. Windows 版を akaza-session に移す

[Windows 版](https://github.com/akaza-im/akaza-ime)は、入力状態の管理を自前で実装している。`akaza-session` に置き換えれば、直前の文脈や 1 の改善をそのまま使える。

- 動きを確認しながら移す
- `libakaza` が 2026 年 3 月の版のままなので、先に上げる。2-gram の計算式が変わったので、モデルも同じ版に揃える

### 3. fcitx5 版を実機で確かめ、入れやすくする

関連: [#170](https://github.com/akaza-im/akaza/issues/170)、[#291](https://github.com/akaza-im/akaza/issues/291)

- GNOME、KDE、COSMIC などの Wayland の実機で、[動作確認手順](https://github.com/akaza-im/akaza/blob/main/fcitx5-akaza/TESTING.md)に沿って確かめる。これまでの確認は、自動テストと X11 の仮想画面だけである
- .deb を apt で入れて更新できるようにする
- Arch Linux 向けの PKGBUILD を用意する

IBus 版は、GNOME の標準なので続ける。

### 4. 変換精度をさらに上げる

第 1 候補を文字 4-gram で選び直す仕組みは、変換エンジンに組み込んだ。v2026.1229.0 の次の Release から有効になる ([ADR 0024](https://github.com/akaza-im/akaza/blob/main/docs/adr/0024-rescore-with-char-ngram.md))。同じ実験を繰り返さないよう、始める前に[選び直しの記録](internals/notes/reranking-features-2026-12.md)と、それより前の[試作の記録](internals/notes/jasmine-gap-2026-12.md)を読むこと。

**分かっていること**

- Jasmine との差は、主に統計の種類の多さ（長い並び、離れた語との意味の近さ）から来ている。決定木を使うこと自体は、ほとんど効いていない
- 今あるコストだけで選び直しても、伸びは誤差の範囲だった
- 単語 3-gram での選び直しも、文字 4-gram と同じくらい伸びる (CC-100 の確認用の文で 66.2% → 68.2%、表は 31 MB)。文字 4-gram を上回らず、変換のたびに分かち書きが要るので、文字を選んだ。古い 2-gram の計算式の上では、CC-100 約 9 億語の 2-gram に 3-gram を足しても、差がなかった
- 自作の word2vec は、文字 4-gram に足しても、はっきりした伸びがなかった

**次に試す価値があること**

- **退行の修正**: 新しい計算式で、`should.txt` の正解率が 98.0% から 96.7% に下がった。悪化した 18 件を見直す
- **質の高い word2vec**: 新しい計算式の上で測り直したのは、自作の word2vec だけである。Jasmine の大きな word2vec は、古い計算式の上で AJIMEE-Bench だけが伸びた。文字 4-gram に足した場合は測っていない
- **口語に強いコーパス**: FineWeb-2 などを加える。GitHub Actions で処理できる量には限りがある
- **調整に使っていないデータでの評価**: `training-corpus` は Anthy コーパスの誤変換を見ながら育ててきたので、Anthy の値は実力より高めに出ている可能性がある

#### ニューラルモデルの扱い

導入するとしても、**任意で追加する機能**にし、なくても今の変換が使えるようにする。

- zenz の重みは CC BY-SA 4.0 で、同梱するなら配布条件の確認が要る
- 他者の重みを標準にすると、「誰でもモデルを作り直せる」という特徴が薄れる
- Setsuna IME のように、約 15 MB で CPU だけでも速いモデルがあるので、大きさと速さは以前ほどの壁ではない

## 当面やらないこと

- **クラウド変換**（[#118](https://github.com/akaza-im/akaza/issues/118) の Google CGI API を含む）: 入力した内容を外に送ることになる
- **アプリ側の文章を文脈に使うこと**（surrounding text、[#254](https://github.com/akaza-im/akaza/issues/254)）: IME が覚えている直前の確定内容を使う
- **音声入力、LLM による文章の書き換え**: 変換エンジンとは別の道具で実現でき、少人数で保守するには大きすぎる
- **単語 3-gram の追加**: 選び直しに使えば伸びるが、文字 4-gram を上回らず、変換のたびに分かち書きが要り、表も大きい
- **ニューラルモデルの標準搭載**: 上の「ニューラルモデルの扱い」のとおり

## 既存の文書にある案の扱い

| 案 | 書かれている場所 | 扱い |
|---|---|---|
| ニューラル言語モデル | [README](https://github.com/akaza-im/akaza#今後の改善案) | 4 のとおり、任意の機能としてだけ考える |
| skip-gram 埋め込み | [リランキング](internals/notes/reranking.md) | word2vec として試作し、見送った。文字 4-gram に足しても、はっきりした伸びはなかった |
| 重みの自動調整、ルールによる減点 | リランキング、[評価レポート](internals/notes/reranking-evaluation-report.md) | 今あるコストの重みを学習しても、伸びは誤差の範囲だった |
| 構造化パーセプトロンの改良 | [評価レポート](internals/notes/structured-perceptron-evaluation.md) | 進めない |
| 文節区切りの改善 | README | 辞書とコーパスで直す |
| 予測変換 | README | 1 に含める |
| LLM による学習コーパスの拡充 | README | 続ける |
| 暗号化の鍵を macOS の Keychain に置く | [ユーザーデータの保護](internals/data-protection.md) | macOS 版の課題として残す |
| 助数詞の拡充 | [数値+助数詞変換の再設計](internals/notes/numeric-counter-redesign.md)、[#466](https://github.com/akaza-im/akaza/issues/466) | 続ける |

## 最初の一歩

1. アプリが「学習しないで」と伝えてきた入力欄で、学習を止める
2. 辞書にある単語を候補に出さないようにする操作と、戻す方法を決めて、`akaza-session` に入れる
3. fcitx5 版を、普段使っているデスクトップで確かめる
