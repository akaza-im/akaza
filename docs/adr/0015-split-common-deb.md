# 0015. 共通のファイルを akaza-common に分けて fcitx5-akaza の .deb を足す

- Status: Accepted
- Date: 2026-12-23
- Related: #170、[0009](0009-deb-packages.md)、[0014](0014-fcitx5-addon.md)

## Context

fcitx5 のアドオンを .deb でも配りたい。[0009](0009-deb-packages.md) では、設定ツール (akaza-conf)、ユーザー辞書の編集ツール (akaza-dict)、ローマ字表、キーマップを `ibus-akaza` に入れている。どれもアドオンに必要だが、`ibus-akaza` は `ibus` に依存する。

## Decision

- 共通のファイルを `ibus-akaza` から新しいパッケージ `akaza-common` に移す。モデルへの依存と `skkdic` の Recommends も移す。
- `ibus-akaza` と `fcitx5-akaza` は、それぞれ同じ版の `akaza-common` に依存する。両方を入れることもできる。
- `akaza-common` に Breaks / Replaces を付け、`ibus-akaza` だけだった版からファイルを引き継げるようにする。
- [0009](0009-deb-packages.md) のほかの決定 (22.04 で 1 回だけビルドする、公開前にコンテナで確かめるなど) は変えない。

## Alternatives

- **`fcitx5-akaza` を `ibus-akaza` に依存させる**: `ibus-akaza` のファイルを動かさずに済む。ただし、fcitx5 の利用者にも ibus が入り、入力メソッドの選択に影響するおそれがある。
- **共通のファイルを両方のパッケージに入れる**: 同じパスのファイルを持つパッケージは、同時にインストールできない。
- **共通のファイルを `akaza-default-model` に入れる**: パッケージは増えない。ただし、モデルのパッケージはアーキテクチャに依存しない (all) ので、バイナリを入れられない。

## Consequences

- fcitx5 の利用者は、ibus を入れずに akaza を使える。
- IBus 版の利用者も、ダウンロードする .deb が 2 つから 3 つに増える。以前の 2 つだけで更新しようとすると、`akaza-common` がないというエラーになる。apt リポジトリを用意すれば、この手間はなくなる。
