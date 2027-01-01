# ファジング

壊れたモデルや辞書を読ませて、落ちたり止まらなくなったりしないことを
[cargo-fuzz](https://rust-fuzz.github.io/book/cargo-fuzz.html) で確かめる。
nightly の Rust と `cargo install cargo-fuzz` が要る。

```bash
# 出発点にする正しいデータを fuzz/corpus/ に書き出す
RUSTFLAGS="--cfg fuzzing" cargo run --manifest-path fuzz/Cargo.toml --bin make_corpus

# 問題が見つかるまで動かす。-max_total_time=秒数 で時間を区切れる
cargo +nightly fuzz run char_ngram -- -timeout=5
```

| 対象 | 読ませるもの |
|---|---|
| `ngram_table` | `bigram.model`、`skip_bigram.model` |
| `char_ngram` | `char_ngram.model` |
| `arpa` | `char_ngram.model` の元になる ARPA 形式のテキスト |
| `skk_dict` | SKK 辞書 (EUC-JP と UTF-8) |
| `lexicon` | 辞書キャッシュ (`lexicon.cache`) |
| `user_data` | 学習データ (復号したあとの中身) |

中身は `libakaza/src/broken_data.rs` にある。対象を増やすときは、そこの `TARGETS` と、ここの
`fuzz_targets/` と `Cargo.toml` に足す。

問題を起こした入力は `fuzz/artifacts/` に残る。`cargo +nightly fuzz run 対象 ファイル` で再現できる。
CI では短い時間しか動かさないので、直すときは普通の単体テストも足すこと。
`broken_data.rs` のテストは、正しいデータを 1 バイトずつ書き換えたものと、途中で切ったものを読ませる。
