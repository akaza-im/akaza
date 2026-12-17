# 0002. YAML の読み書きを serde_yaml から serde-saphyr に移行する

- Status: Accepted
- Date: 2026-12-17
- Related: #587、RUSTSEC-2024-0449（unsafe-libyaml unmaintained）

## Context

serde_yaml は 2024-03 に作者がリポジトリをアーカイブし、最終版は `0.9.34+deprecated`。依存先の unsafe-libyaml（libyaml を c2rust で機械翻訳した unsafe Rust）も同時に未メンテとなり、2026-10 に RUSTSEC-2024-0449（unmaintained）が出た。

akaza での serde_yaml の使い道は次の 3 か所だけで、すべて serde の derive による型付きの読み書き。`Value` / `Mapping` / `singleton_map` などの動的 API は使っていない。

- libakaza `config.rs`: ユーザー設定 `~/.config/akaza/config.yml` の読み込み（`from_reader`）と保存（`to_string`）。設定ファイルが読めないときは空ドキュメント `""` をデシリアライズしてデフォルト値を作る
- libakaza `dict/loader.rs`: `Vec<DictConfig>` を YAML 文字列にして辞書キャッシュに埋め込み、次回起動時に文字列比較でキャッシュの鮮度を判定する
- akaza-conf: 保存する設定のログ出力

そのため移行先には次が求められる。

1. 既存ユーザーの config.yml（akaza-conf が書いたものも手書きのものも）をそのまま読めること
2. 書き出す YAML の見た目が変わらないこと。変わると、ユーザーの設定ファイルの差分が出るうえ、辞書キャッシュのキーが変わって初回起動時にキャッシュの作り直しが走る
3. 空ドキュメントから `#[serde(default)]` でデフォルト値を作れること

## Decision

[serde-saphyr](https://crates.io/crates/serde-saphyr) 3.x に置き換える。API は `from_reader` / `from_str` / `to_string` で、呼び出し側はモジュール名を変えるだけで済む。

調査時点（2026-12-17）の状況:

- 3.1.0（2026-12-13）、MSRV 1.89、`#![forbid(unsafe_code)]`、MIT OR Apache-2.0
- Value ツリーを経由せずに構造体へ直接デシリアライズする設計で、akaza の使い方（型付きのみ）に合う
- akaza の `Config` で試したところ、出力が serde_yaml 0.9 と**バイト単位で一致**した。手書きの config.yml、空ドキュメント、`from_reader` も同じ結果になった。`libakaza/src/config.rs` のテストで、serde_yaml 時代と同じ出力になることを固定している
- エラーメッセージに該当行の抜粋が付くので、設定ファイルの書き間違いが分かりやすくなる

## Alternatives

- **serde_yaml を使い続ける**: 今は動くが、unsafe-libyaml の不具合はもう直らない
- **serde_yaml_ng / serde_norway（フォーク）**: 最終リリースがそれぞれ 2024-05 / 2024-12。どちらも unsafe-libyaml（またはそのフォーク）に依存しているので、問題が解決しない
- **noyalib**: pure Rust で unsafe なし、`Value` も持つ。ただし akaza の `Config` で試すと、f32 を `1.100000023841858` のように書き出す（設定ファイルが読みにくくなり、キャッシュキーも変わる）うえ、`keymap: 010` のような値を String として読めずにエラーになった。`compat-serde-yaml` feature でもこの 2 点は同じだった。0.0.x のまま頻繁にリリースされていて API がまだ安定していない
- **serde_yml**: RUSTSEC-2025-0068（unsound）で deprecated になっており、不採用
- **yaml-rust2 / saphyr**: serde 連携がなく、Config を手で組み立てる必要があり割に合わない

## Consequences

- 良い点: akaza の依存から unsafe-libyaml がなくなり、YAML の読み書きがすべて safe Rust になる。設定ファイルの形式と辞書キャッシュのキーは変わらない
- 注意点: serde-saphyr のメンテナーは 1 人。3.x でパーサーが saphyr-parser から同じ作者の granit-parser に切り替わっている。メジャーアップデートのときは `config.rs` の互換テストが通ることを確認すること
- `Value` DOM を持たないので、将来 YAML を動的に扱う必要が出たら改めて選定する
