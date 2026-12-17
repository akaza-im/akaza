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
| [0002](0002-keep-bincode-1-for-user-data.md) | ユーザーデータのシリアライズに bincode 1.x を使い続ける | Accepted |
| [0003](0003-defer-serde-yaml-migration.md) | serde_yaml の移行を見送る | Accepted |
