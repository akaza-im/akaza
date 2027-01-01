# 内部構造

このセクションでは、Akaza の内部構造と設計に関する技術文書を掲載しています。

## 目次

- [データフロー](data-flow.md) — 言語モデル構築と辞書生成の流れ
- [変換エンジンの仕組み](conversion-engine.md) — セグメンテーションからリランキングまでの変換パイプライン
- [数字の入力と変換の方針](numeric-input.md) — 数字、記号、助数詞の扱いの方針と、残っている問題
- [コーパス学習](learn-corpus.md) — 教師コーパスによる言語モデルの補正
- [評価方法](evaluation.md) — 変換精度の評価コーパスと指標
- [文節伸縮の仕様](clause-extension-behavior.md) — Shift+矢印キーによる文節の伸縮操作
- [モデルファイルのメタデータ](model-metadata.md) — モデルに埋め込むバージョン情報
- [ユーザーデータ](user-data.md) — ユーザー固有のデータ管理
- [ユーザーデータの保護](data-protection.md) — 学習データの暗号化

設計判断の経緯は、リポジトリの [ADR](https://github.com/akaza-im/akaza/tree/main/docs/adr) に記録しています。

## 設計メモ・レポート

開発過程で作成された設計メモや評価レポートは[設計メモ・レポート](notes/)にまとめています。
