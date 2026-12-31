# 0026. 標準のローマ字テーブルで「/」キーを「・」にする

- Status: Accepted
- Date: 2026-12-31
- Related: [0004](0004-configurable-input-styles.md), [mac-akaza#162](https://github.com/akaza-im/mac-akaza/pull/162)

## Context

標準のローマ字テーブル (`romkan/default.json`) には「/」の割り当てがなく、半角の「/」がそのまま入る。「・」を入力するには `z/` と打つか、`symbol_style` を変える必要がある。Mozc は既定で「/」キーを「・」にする。

0004 では、`symbol_style` を省略したときの動作を変えないことにしていた。

## Decision

`romkan/default.json` で「/」を「・」に割り当てる。`symbol_style` の既定は `TableDefault` のまま変えない。

テンキーの「/」は、これまでどおりアプリケーションに渡し、半角の「/」を入力する。

## Alternatives

- `symbol_style` の既定を `Japanese` にする方法もある。しかし、設定画面で保存した設定ファイルには `TableDefault` が書かれているので、すでに使っている人には効かない。また、「/」の割り当てがない AZIK などのテーブルの動作も変わる。

## Consequences

- 標準のテーブルを使い、`symbol_style` が `TableDefault` の人は、「/」キーの結果が変わる。0004 の「設定を省略すると従来の入力動作が維持される」は、「/」には当てはまらなくなる。
- `12/31` と打つと `12・31` になる。半角の「/」は、F10 で変換するか、テンキーか英数モードで入力する。いつも「/」にするには、設定画面で記号を `「」/` か `[]/` にする。
- かな入力、TUT-code、AZIK、ATOK のテーブルの動作は変わらない。`default` を継承して「/」を割り当てていない自作のテーブルでは、「・」になる。
