# 設計メモ・レポート

このセクションには、Akaza の開発過程で作成された設計メモや評価レポートを掲載している。
変換エンジンの仕組みについては[変換エンジンの仕組み](../conversion-engine.md)を参照。

## 目次

- [K-Best セグメンテーション](k-best-segmentation.md) — Tab キーによる分節パターン切り替えの設計メモ
- [リランキング](reranking.md) — 特徴量ベースリランキングの設計メモ
- [リランキング評価レポート](reranking-evaluation-report.md) — リランキングパラメータの評価結果
- [数値+助数詞変換の再設計](numeric-counter-redesign.md) — コーパス外の数字パターンにも対応するための設計メモ
- [構造化パーセプトロン](structured-perceptron.md) — 識別学習によるチューニングの検討メモ
- [learn-corpus 改善実験](learn-corpus-improvement.md) — 学習ロジック（加算/減算）の変更実験と評価結果
- [構造化パーセプトロン評価レポート](structured-perceptron-evaluation.md) — スコアベース構造化パーセプトロンの実装と評価結果
- [OSS 日本語 IME の動向調査 (2026-12)](oss-ime-trends-2026-12.md) — 他の OSS IME の変換方式・機能・精度の調査
- [Jasmine との精度差の調査と選び直しの試作 (2026-12)](jasmine-gap-2026-12.md) — 差の原因の切り分けと、word2vec・単語 3-gram・2-gram の計算式などを試した結果
- [候補を文字 n-gram で選び直す: 方針と実験の記録 (2026-12)](reranking-features-2026-12.md) — 単語ではなく文字にした理由と、決めたこと。手がかりごとの精度、速さ、表の大きさの実測
- [辞書キャッシュの作成の高速化 (2026-12)](dict-cache-build-speed-2026-12.md) — プロファイルの結果と、採用した案・効かなかった案の実測
- [ローマ字の打ち間違い補正の実測 (2026-12)](typo-correction-2026-12.md) — 直し方ごとの正解率、誤って直した割合、処理時間。不採用の方法も含む
- [辞書にないカタカナ語の変換の実測 (2026-12)](katakana-words-2026-12.md) — 一発で出ない原因と、自動カタカナ候補などの不採用の案の結果
- [モデルの作り方の点検 (2026-12)](model-pipeline-review-2026-12.md) — コーパスの集計から辞書作りまでの問題点と再現性。直した場合の精度の実測
- [作り直した集計の確認 (2026-12)](corpus-stats-rebuild-2026-12.md) — 作り直した集計で作ったモデルの精度と、短い入力が悪くなった原因
- [Anthy コーパスを使わずに設定値を決め直した結果 (2026-12)](retune-without-anthy-2026-12.md) — コストの重み、直前の語の割合、打ち間違い補正の条件を CC-100 の別の文で測り直し、変えなかった記録
- [should.txt の例文の傾向 (2026-12)](should-corpus-analysis-2026-12.md) — 補正なしで出ない例文の種類と原因。読みが集計にない語の問題を含む
- [形態素解析用の辞書の比較 (2026-12)](tokenizer-dictionary-2026-12.md) — ipadic を UniDic や SudachiDict に替えた場合の、読みと変換の精度の実測
- [ニューラル変換モデルを自作するときの設計 (2026-12)](neural-conversion-design-2026-12.md) — 方式・学習データ・計算量・CPU での速度・組み込み方の比較。学習と試作はしていない
- 前処理
  - [漢方薬の読み問題](preproc/kanpoyaku.md) — kytea の分割誤り対応
  - [MeCab 形態素解析](preproc/mecab.md) — 形態素解析の粒度問題
