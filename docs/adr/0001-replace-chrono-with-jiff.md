# 0001. 日時処理を chrono から jiff に移行する

- Status: Accepted
- Date: 2026-12-17
- Related: #584（依存オーバーホール #582 / #583 の続き）、RUSTSEC-2026-0543

## Context

chrono に RUSTSEC-2026-0543（unmaintained）が出ており、安全なアップグレード先がない。cargo-deny では deny.toml の ignore で回避していた。

akaza での chrono の使い道は少ない。

- libakaza: 動的候補（「きょう」→ `2026-12-17` / `2026年12月17日`、「いま」→ `22時46分`）に使うローカル日時。モデルメタデータのビルド時刻（UTC）
- akaza-data: ダンプファイル名のタイムスタンプ（ローカル時刻）、辞書のビルド時刻（UTC）
- ibus-akaza: ログ行のタイムスタンプ（ローカル時刻）

ibus-akaza は IBus のイベントループと変換処理でマルチスレッドで動くプロセスなので、**マルチスレッド環境でもローカルタイムゾーンを確実に取得できる** ことが要件になる。

## Decision

akaza 自身の日時処理を [jiff](https://crates.io/crates/jiff) 1.x に置き換える。

- ローカル日時: `jiff::ZonedDateTime::now()`（civil な値が欲しいところは `.datetime()`）
- UTC のタイムスタンプ: `jiff::Timestamp::now().strftime(..)`
- フォーマット指定子（`%Y-%m-%d` など）は chrono と互換なので、文字列はそのまま使える

## Alternatives

- **chrono を使い続ける**: 機能上の問題はないが、unmaintained のまま advisory の ignore を抱え続けることになる
- **time crate（0.3）**: Unix では soundness の問題を避けるため、マルチスレッドのプロセスで `OffsetDateTime::now_local()` / `UtcOffset::current_local_offset()` がエラーを返すことがある。IME はまさにこのケースで、「きょう」の変換が UTC 日付になったり失敗したりしうるので不採用
- **std のみ（SystemTime + 自前フォーマット）**: ローカルタイムゾーンの扱いを自前で書くことになり割に合わない

## Consequences

- 良い点: akaza 本体から unmaintained な依存がなくなる。jiff は IANA tzdb をシステムから読み、ない環境では同梱分を使うので、ローカル時刻の扱いが堅い
- 残る課題: chrono は vibrato → rucrf → argmin-observer-slog → slog-term 経由で **間接依存として残る**（akaza-data のみ）。そのため deny.toml の `RUSTSEC-2026-0543` の ignore は外せない。vibrato 側の依存が更新されたら ignore を外すこと
- jiff 1.x では 0.2 系の `Zoned` が `ZonedDateTime` に改名されている。0.2 系のサンプルコードを参考にするときは注意
