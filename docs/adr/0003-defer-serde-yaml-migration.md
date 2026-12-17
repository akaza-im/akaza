# 0003. serde_yaml の移行を見送る

- Status: Accepted
- Date: 2026-12-17
- Related: #583

## Context

設定ファイル（`~/.config/akaza/config.yml`）と辞書キャッシュのキー生成に serde_yaml 0.9 を使っている。serde_yaml は作者により deprecated になっている（バージョンが `0.9.34+deprecated`）。

一方で、RustSec の advisory は出ておらず、cargo-deny でも警告されていない。後継候補はいくつかあるが、どれが定着するかはまだ見えていない。なお serde_yml は unsound として RUSTSEC-2025-0068 が出ているので候補から外れる。

## Decision

今回の依存オーバーホールでは serde_yaml を据え置く。

## Alternatives

- **serde_yaml_ng / serde_norway などのフォークに移行**: API はほぼ互換で移行自体は小さい。ただしフォークの継続性を見極めてからにしたい
- **設定ファイルを TOML に変える**: ユーザーの既存設定の移行が必要になるため、今回は対象外

## Consequences

- 当面は動作に影響なし
- serde_yaml に advisory が出た、または後継フォークの評価が固まった時点で移行する。そのときは新しい ADR を書き、これを Superseded にする
- 辞書キャッシュは YAML 文字列の一致で有効性を判定しているので（`libakaza/src/dict/loader.rs`）、移行先の出力がわずかに違うと初回起動時にキャッシュが作り直される。実害はないが、移行時に把握しておくこと
