# 0002. ユーザーデータのシリアライズに bincode 1.x を使い続ける

- Status: Accepted
- Date: 2026-12-17
- Related: #583、RUSTSEC-2025-0141

## Context

学習データ（unigram / bigram / skip-bigram / ユーザー辞書）は、bincode 1.x でシリアライズしたものを AES-256-CBC で暗号化して保存している（`AKZ\x01` 形式、`libakaza/src/user_side_data/user_stats_utils.rs`）。

bincode には RUSTSEC-2025-0141（unmaintained）が出ている。最新の 3.0.0 は開発終了を示すリリースで、ライブラリとしては使えない。2.x はシリアライズ形式と API が 1.x と異なり、こちらもメンテナンスは終了している。

## Decision

bincode は 1.x に据え置く。deny.toml の `RUSTSEC-2025-0141` の ignore を継続する。

あわせて、暗号化ファイルの互換性を担保するテスト `test_read_v2_golden_file` を追加した。openssl で独立に生成した暗号文を固定値として持ち、依存を更新しても既存ユーザーのファイルを読めることを確認する。

## Alternatives

- **bincode 2.x に移行**: legacy config で 1.x 互換のバイト列を出せるが、2.x もメンテ終了で advisory の状況は変わらない。移行の手間に見合わない
- **別フォーマット（postcard など）に移行**: 既存ユーザーのデータを読むために bincode 1.x の読み込みは結局残す必要があり、v3 形式の導入とマイグレーションが必要になる。advisory は unmaintained で脆弱性ではないため、現時点では見送る

## Consequences

- ユーザーデータの互換性は保たれ、マイグレーション作業は発生しない
- 将来フォーマットを変える場合は、新しいマジック（例: `AKZ\x02`）を導入し、v2 の読み込みを残したうえで書き込みだけを新形式にする。この ADR を Superseded にすること
- vibrato も bincode（1.x と 2.x）に依存しているため、akaza 側だけ外しても ignore は残る
