# 0003. ユーザーデータのシリアライズを bincode から手書きコーデックに置き換える

- Status: Accepted
- Date: 2026-12-17
- Related: RUSTSEC-2025-0141

## Context

bincode は RUSTSEC-2025-0141（unmaintained、patched なし。1.x / 2.x ともに対象）で開発終了になった。最終版の 3.0.0 は `lib.rs` が `compile_error!` だけの tombstone リリースで、使うことはできない。

libakaza では、暗号化したユーザーデータファイル（マジック `AKZ\x01`）の平文部分を bincode 1.x でシリアライズしている。使っている型は次の 2 つだけ。

- `Vec<(String, u32)>`（unigram / bigram / skip-bigram の学習データ）
- `Vec<(String, Vec<String>)>`（ユーザー辞書）

形式は bincode 1.x の既定設定で、整数はリトルエンディアン固定長、`Vec` と `String` の長さは u64 で前置する。

既存ユーザーのファイルをそのまま読めることが最優先の要件になる。互換性は `test_read_v2_golden_file`（openssl で独立に生成した暗号文）で担保している。

## Decision

bincode 依存を外し、上の 2 つの型について bincode 1.x と同じバイト列を出力・解釈するエンコーダ/デコーダを `libakaza/src/user_side_data/v2_codec.rs` に手書きする（約 100 行、unsafe なし）。

ファイル形式は変えず、マジックも `AKZ\x01` のまま使う。移行処理は要らない。

テストでは bincode 1.3.3 で生成したバイト列を期待値として持ち、エンコード結果の一致とデコードの両方を確認する。壊れた入力（途中で切れている、長さが巨大、UTF-8 として不正）がエラーになることも確認する。デコード時の事前確保は残りバイト数で上限をかけ、壊れたファイルで巨大なメモリ確保をしないようにする。

## Alternatives

2026-12-17 に、各候補で bincode 1.3.3 の出力とのバイト一致と、bincode 1.3.3 で書いたデータの読み込みを実測した（空 / 100 件 / 30 万件のランダムな日本語データ）。

- **bincode 1.3.3 を据え置く**: 動作上の問題はない。ただ unmaintained の依存を、ユーザーデータ形式という長く残る場所で直接使い続けることになる。
- **bincode 2.x（`config::legacy()` + serde）**: バイト一致した。ただし同じ advisory の対象で、移行しても unmaintained のままなので意味がない。
- **wincode 0.6.3**（Anza、bincode 互換をうたう）: バイト一致した。ただし unsafe が多い（src 内に 476 箇所）、独自の trait/derive 体系、MSRV 1.89、0.x で API が動いている。さらに既定設定では事前確保の上限が 4 MiB で、約 13 万件を超えるデータの書き出しが失敗した。使うなら設定でこの上限を外す必要がある。
- **bincode-next 3.2.1**（個人のフォーク）: バイト一致した。ただし unsafe が 277 箇所あり、メンテナ体制も新しいので見送った。
- **postcard / bitcode / rmp-serde**: どれも別形式なので、移行するならマジックを `AKZ\x02` に変える必要がある。その場合も旧形式を読むコードは残るので、依存が増えるだけになる。postcard は空の旧データ（`00` × 8）をエラーなしで空として読めてしまうので、マジックを変えずに切り替えると誤読の危険もある。

## Consequences

- libakaza の直接依存から bincode がなくなる。
- vibrato / rucrf が bincode 2.0.1 に依存しているので、`deny.toml` の RUSTSEC-2025-0141 の ignore は残す（コメントを「vibrato->rucrf 経由のみ」に更新した）。
- ユーザーデータ形式を将来変える場合は、新しいマジック（`AKZ\x02` 等）を割り当て、`AKZ\x01` の読み込みはこのコーデックで残すこと。
