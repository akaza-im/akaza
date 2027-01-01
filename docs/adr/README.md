# Architecture Decision Records (ADR)

akaza の設計判断を記録するディレクトリ。「なぜそうしたか」を後から辿れるようにするのが目的。

## 書き方

- ファイル名は `NNNN-短い説明.md`（連番 4 桁、例: `0001-replace-chrono-with-jiff.md`）
- 一度 Accepted になった ADR は書き換えず、方針を変えるときは新しい ADR を書いて古い方の Status を `Superseded by NNNN` にする
- テンプレートは [`template.md`](template.md)

## 一覧

| No. | タイトル | Status |
|---|---|---|
| [0001](0001-replace-chrono-with-jiff.md) | 日時処理を chrono から jiff に移行する | Accepted |
| [0002](0002-replace-serde-yaml-with-serde-saphyr.md) | YAML の読み書きを serde_yaml から serde-saphyr に移行する | Accepted |
| [0003](0003-replace-bincode-with-hand-written-codec.md) | ユーザーデータのシリアライズを bincode から手書きコーデックに置き換える | Accepted |
| [0004](0004-configurable-input-styles.md) | 句読点・記号・空白の入力スタイルを設定する | Accepted |
| [0005](0005-row-oriented-ngram-table.md) | bigram / skip-bigram を行指向の専用形式で格納する | Accepted |
| [0006](0006-build-dict-cache-in-child-process.md) | 辞書キャッシュを子プロセスで作る | Accepted |
| [0007](0007-merge-dictionary-and-unigram.md) | システム辞書の索引に unigram のコストをまとめる | Accepted |
| [0008](0008-compact-ngram-blocks.md) | n-gram テーブルのブロックを Elias-Fano 符号と可変幅のスコアで詰める | Accepted |
| [0009](0009-deb-packages.md) | .deb を本体とモデルの 2 つに分けてリリースに添付する | Accepted |
| [0010](0010-migrate-yaml-paths-in-config.md) | 設定に残った romkan / keymap の `.yml` パスを読み込み時に `.json` へ読み替える | Accepted |
| [0011](0011-register-before-dict-cache.md) | 辞書キャッシュの完成を待たずに IBus へ登録する | Accepted |
| [0012](0012-use-previous-commit-as-context.md) | 直前に確定した語を変換の文脈に使う（既定値は 0017 で変更） | Accepted |
| [0013](0013-extract-session-crate.md) | 入力状態の管理を IBus に依存しない crate に切り出す | Accepted |
| [0014](0014-fcitx5-addon.md) | fcitx5 のアドオンは、fcitx5 のプロセスの中で変換する | Accepted |
| [0015](0015-split-common-deb.md) | 共通のファイルを akaza-common に分けて fcitx5-akaza の .deb を足す | Accepted |
| [0016](0016-conditional-bigram-cost.md) | 2-gram のコストを条件付き確率にする | Accepted |
| [0017](0017-enable-left-context-by-default.md) | 直前に確定した語を既定で変換に使う | Accepted |
| [0018](0018-predict-from-phrase-history.md) | 確定した語句を覚えて、続きを予測する | Accepted |
| [0019](0019-store-key-in-secret-service.md) | Linux 版の暗号鍵を Secret Service (GNOME Keyring / KWallet) に預けられるようにする | Accepted |
| [0020](0020-correct-romaji-typos.md) | 変換結果の確からしさを見て、ローマ字の打ち間違いを直す | Accepted |
| [0021](0021-emoji-shortcodes.md) | `:eyes` のようなショートコードで絵文字を入力する | Accepted |
| [0022](0022-char-ngram-table.md) | 文字 n-gram の表を独自の形式で作る | Accepted |
| [0023](0023-split-readings-in-tokenizer.md) | 分かち書きで、複数の読みを割合に従って振り分ける | Proposed |
| [0024](0024-rescore-with-char-ngram.md) | 変換の第 1 候補を文字 4-gram で選び直す | Accepted |
| [0025](0025-estimate-char-ngram-in-rust.md) | 文字 n-gram の確率を Rust で計算する | Accepted |
| [0026](0026-slash-to-middle-dot.md) | 標準のローマ字テーブルで「/」キーを「・」にする | Accepted |
| [0027](0027-common-words-in-lexicon.md) | 変換のたびに引く unigram を、辞書の索引にも入れる | Accepted |
| [0028](0028-slash-between-digits.md) | 数字にはさまれた「/」を「・」にしない | Accepted |
| [0029](0029-keep-letters-and-minus-with-numbers.md) | 数字に付いた単位、符号、指数を、打ったとおりに読みに入れる | Accepted |
| [0030](0030-learn-number-style.md) | 数の表記 (半角・全角・漢数字) の選択を、ほかの数にも使う | Accepted |
| [0031](0031-minus-after-ga.md) | 助詞の「が」「も」のあとの「-」は、単位が続けば負号にする | Accepted |
| [0032](0032-proptest.md) | ランダムな入力で性質を確かめるテストに proptest を使う | Accepted |
