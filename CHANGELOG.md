# Changelog

## [v2027.102.0](https://github.com/akaza-im/akaza/compare/v2027.101.1...v2027.102.0) - 2027-01-02

### 不具合の修正
- ライブ変換で :eyes: に続けて打つと、絵文字が読みに戻るのを直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/773
- 絵文字の候補で、Tab と Space を押したときに意図しない候補に進まないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/772

## [v2027.101.1](https://github.com/akaza-im/akaza/compare/v2027.101.0...v2027.101.1) - 2027-01-01

### 不具合の修正
- AZIK で「nn」が「ん」にならない不具合を直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/756
- 中身が壊れたモデルを読んでも変換中に落ちないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/757
- 確定していない文字があるうちは、矢印キーや Tab をアプリケーションに渡さない by @tokuhirom in https://github.com/akaza-im/akaza/pull/766
- 変換中の操作で、表示、候補の一覧、確定する文字が食い違うのを直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/760
- BackSpace で、前のかなの一部まで消えるのを直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/761
- 空白や「/」を含む語を、学習データとユーザー辞書に正しく保存する by @tokuhirom in https://github.com/akaza-im/akaza/pull/762
- 辞書キャッシュと unigram モデルの中身が壊れていても落ちないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/759
- learn-corpus の学習中と保存時で同じ total_words / unique_words を使う（#595 の引き継ぎ） by @tokuhirom in https://github.com/akaza-im/akaza/pull/770
- fix: learn-corpus保存時にtotal_words/unique_wordsを再計算する by @kanalia7355 in https://github.com/akaza-im/akaza/pull/595
### ドキュメント・調査記録
- ランダムテストとファジングの結果をレポートにまとめる by @tokuhirom in https://github.com/akaza-im/akaza/pull/765
- 数字の入力の方針に、mac 版の対応を反映する by @tokuhirom in https://github.com/akaza-im/akaza/pull/767
- ランダムテストのレポートに、文字 n-gram の表の遅さを足す by @tokuhirom in https://github.com/akaza-im/akaza/pull/768
### 開発・内部の変更
- 壊れたモデルや辞書を読ませるファジングを足す by @tokuhirom in https://github.com/akaza-im/akaza/pull/758
- ランダムな入力で、どんなときも成り立つ性質を確かめるテストを足す by @tokuhirom in https://github.com/akaza-im/akaza/pull/764
- リリース時に fuzz/Cargo.lock の版もそろえる by @tokuhirom in https://github.com/akaza-im/akaza/pull/769
### 依存関係の更新
- Bump the cargo-minor-patch group with 2 updates by @dependabot[bot] in https://github.com/akaza-im/akaza/pull/771

## [v2027.101.0](https://github.com/akaza-im/akaza/compare/v2026.1231.0...v2027.101.0) - 2027-01-01

### 新機能・改善
- `:eyes` のようなショートコードで絵文字を入力できるようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/670
- 変換した直後の数字を、候補の番号ではなく文字として入力する by @tokuhirom in https://github.com/akaza-im/akaza/pull/717
- 「れいてんご」を「0.5」に変換する by @tokuhirom in https://github.com/akaza-im/akaza/pull/739
- 「３人」「三人」のような、数の表記の選択を覚える by @tokuhirom in https://github.com/akaza-im/akaza/pull/741
### 不具合の修正
- 打った半角の記号を、候補の選び直しで変えないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/701
- ローマ字入力で、数字にはさまれた「-」を長音にしないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/702
- 打った数字が、変換で漢数字や全角に変わらないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/703
- 数字にはさまれた「.」「,」を句読点にしないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/704
- 「10kg」「2x3」の英字が消えないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/709
- 「12/31」の「/」を「・」にしないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/710
- かなで打った数の第 1 候補を半角にする by @tokuhirom in https://github.com/akaza-im/akaza/pull/712
- 数字を確定したあと「3位」が「3イ」にならないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/713
- 「3ぶんの1」が「3文の1」にならないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/714
- 数の学習が、ほかの語や日付の数字に影響しないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/716
- 打ち間違いの補正が、数のあとの助詞を変えないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/715
- 「1は」を確定すると「1位」が「1イ」になるのを直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/735
- 「-3.14」や「(123)」の記号を全角にしない by @tokuhirom in https://github.com/akaza-im/akaza/pull/736
- 数字に付いた単位、マイナス、指数が消えないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/737
- 数字に付いた単位、負号、変数が消えたり変わったりする不具合を直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/753
- 入力途中のテンキーの数字と、「A4サイズ」のような入力を直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/740
- 「x>3」「値段>100」「##」の記号が別の文字や語に変わる不具合を直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/754
- 同じ記号が続く入力で、メモリを使い切って落ちるのを直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/755
### 変換精度
- 数字のあとの「に」などが、別の数や漢字に変わらないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/706
- 「3と」「10以下」が「3都」「10位か」にならないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/711
- 「さんじっぷん」を「30分」に変換できるようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/719
- 「二、三日」「3行」「50%」など、数字の変換の残りを直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/742
- 「3がい」「くじ」「1-」「iPhone15」の変換を直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/743
- 「10つめ→10詰」「3月3か」「3で悪」など、数のあとの言葉を直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/738
### ドキュメント・調査記録
- 数字の入力と変換の方針をまとめる by @tokuhirom in https://github.com/akaza-im/akaza/pull/708
### 開発・内部の変更
- リリース時に Cargo.lock のバージョンもそろえる by @tokuhirom in https://github.com/akaza-im/akaza/pull/700
- リリースの PR が、後からマージされた変更を取り消さないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/707

## [v2026.1231.0](https://github.com/akaza-im/akaza/compare/v2026.1229.0...v2026.1231.0) - 2026-12-31

### 新機能・改善
- 標準のローマ字テーブルで「/」キーを「・」にする by @tokuhirom in https://github.com/akaza-im/akaza/pull/694
### 不具合の修正
- 短い入力で 1 語の候補が選ばれすぎる不具合を直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/686
- 数字のあとの「-」を、打ち間違いの補正で消さないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/696
### 変換精度
- カタカナの技術用語をシステム辞書に追加する by @tokuhirom in https://github.com/akaza-im/akaza/pull/668
- コーパスの集計で語と文を取りこぼさないようにし、作成条件を残す by @tokuhirom in https://github.com/akaza-im/akaza/pull/674
- 分かち書きで選ばれない読みも集計に入るようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/680
- デフォルトモデルの集計を corpus-stats v2026.1231.0 に更新する by @tokuhirom in https://github.com/akaza-im/akaza/pull/687
- 変換の第 1 候補を文字 4-gram で選び直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/689
- 文字 4-gram の表をデフォルトモデルに入れる by @tokuhirom in https://github.com/akaza-im/akaza/pull/690
### 速度・メモリ
- 変換の経路探索で、結果に影響しない計算を省く by @tokuhirom in https://github.com/akaza-im/akaza/pull/693
- 変換のたびに引く unigram を辞書の索引にも入れ、メモリを約 9MB 減らす by @tokuhirom in https://github.com/akaza-im/akaza/pull/695
### ドキュメント・調査記録
- モデルの作り方の点検結果を開発メモに残す by @tokuhirom in https://github.com/akaza-im/akaza/pull/673
- 形態素解析用の辞書を比べた結果を開発メモに残す by @tokuhirom in https://github.com/akaza-im/akaza/pull/681
- 辞書にないカタカナ語の変換の実測を開発メモに残す by @tokuhirom in https://github.com/akaza-im/akaza/pull/669
- should.txt の例文の傾向を調べた記録を追加する by @tokuhirom in https://github.com/akaza-im/akaza/pull/678
- 開発メモに、カタカナ 2 文字の人名がノイズになるかの確認結果を追記 by @tokuhirom in https://github.com/akaza-im/akaza/pull/682
- 候補の選び直しの方針と実験結果を開発メモに追加する by @tokuhirom in https://github.com/akaza-im/akaza/pull/672
- ニューラル変換モデルを自作するときの設計メモを追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/671
- Anthy コーパスを使わずに設定値を決め直した結果を開発メモに残す by @tokuhirom in https://github.com/akaza-im/akaza/pull/679
- 開発メモの人名ノイズの節に、短い入力の改善と悪化を追記 by @tokuhirom in https://github.com/akaza-im/akaza/pull/683
- 文字 n-gram の長さを 4 に決め、作り直した集計での結果を記録する by @tokuhirom in https://github.com/akaza-im/akaza/pull/685
- 文字 4-gram の選び直しを、エンジン修正後のモデルで測り直した結果を載せる by @tokuhirom in https://github.com/akaza-im/akaza/pull/688
- 文字 4-gram の選び直しの採用を開発メモとロードマップに反映する by @tokuhirom in https://github.com/akaza-im/akaza/pull/692
- メモリの用途別の内訳をレポートに書き、unigram の変更に説明を合わせる by @tokuhirom in https://github.com/akaza-im/akaza/pull/697
### 開発・内部の変更
- Anthy コーパスの扱いと評価結果のレビューのルールを AGENTS.md に書く by @tokuhirom in https://github.com/akaza-im/akaza/pull/677
- 文字 n-gram の表を corpus-stats から作り直せるようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/675
- 文字 n-gram の確率を Rust で計算し、KenLM を外す by @tokuhirom in https://github.com/akaza-im/akaza/pull/691
- リリースノートを PR のラベルで分類する by @tokuhirom in https://github.com/akaza-im/akaza/pull/698

## [v2026.1229.0](https://github.com/akaza-im/akaza/compare/v2026.1226.1...v2026.1229.0) - 2026-12-29

- サジェストの候補をクリックで選んだとき、一覧のとおりに確定する by @tokuhirom in https://github.com/akaza-im/akaza/pull/660
- 確定した語句を覚えて、サジェストに続きを出す by @tokuhirom in https://github.com/akaza-im/akaza/pull/661
- 変換の経路探索で、文字列と配列の確保を減らす by @tokuhirom in https://github.com/akaza-im/akaza/pull/665
- 学習データの暗号鍵を GNOME Keyring や KWallet に預けられるようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/663
- WordNode の表層・読み・キーを 1 本の文字列にまとめる by @tokuhirom in https://github.com/akaza-im/akaza/pull/666
- ローマ字の打ち間違いを直して変換する by @tokuhirom in https://github.com/akaza-im/akaza/pull/664
- fcitx5 の実機確認手順をスキル化する by @tokuhirom in https://github.com/akaza-im/akaza/pull/667

## [v2026.1226.1](https://github.com/akaza-im/akaza/compare/v2026.1226.0...v2026.1226.1) - 2026-12-26

- UserData に、単語を登録・削除するメソッドを足す by @tokuhirom in https://github.com/akaza-im/akaza/pull/658

## [v2026.1226.0](https://github.com/akaza-im/akaza/compare/v2026.1225.0...v2026.1226.0) - 2026-12-26

- Bump the github-actions group with 2 updates by @dependabot[bot] in https://github.com/akaza-im/akaza/pull/653
- Bump the cargo-minor-patch group with 5 updates by @dependabot[bot] in https://github.com/akaza-im/akaza/pull/652
- 読み込めなかった学習データを、保存のときに上書きせず残す by @tokuhirom in https://github.com/akaza-im/akaza/pull/655
- 辞書キャッシュの作成を並列化して速くする by @tokuhirom in https://github.com/akaza-im/akaza/pull/656
- 辞書キャッシュの作成で、文字列のコピーとハッシュの計算を減らす by @tokuhirom in https://github.com/akaza-im/akaza/pull/657

## [v2026.1225.0](https://github.com/akaza-im/akaza/compare/v2026.1224.0...v2026.1225.0) - 2026-12-25

- 変換中に Ctrl+Delete で、選んでいる単語の学習内容を忘れる by @tokuhirom in https://github.com/akaza-im/akaza/pull/649
- rsmarisa を 1.0.0 に更新 by @tokuhirom in https://github.com/akaza-im/akaza/pull/651

## [v2026.1224.0](https://github.com/akaza-im/akaza/compare/v2026.1223.0...v2026.1224.0) - 2026-12-24

- 文節を伸縮したとき、候補の一覧も更新する by @tokuhirom in https://github.com/akaza-im/akaza/pull/636
- ロードマップを、macOS 版では akaza-session を使わない決定に合わせる by @tokuhirom in https://github.com/akaza-im/akaza/pull/637
- パスワードや暗証番号の入力欄では、ibus 版で変換しない by @tokuhirom in https://github.com/akaza-im/akaza/pull/643
- ユーザー辞書と ibus-akaza のログを 0600 で作る by @tokuhirom in https://github.com/akaza-im/akaza/pull/646
- 大文字で始めた入力の文節を縮めたら、ひらがなとして変換し直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/639
- 入力を消したあと、消す前の変換結果を Tab で選べないようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/640
- 変換を始めたとき、読みも候補の一覧と一緒に表示する by @tokuhirom in https://github.com/akaza-im/akaza/pull/641
- docs: 将来計画を現状に合わせて書き直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/642
- ビルドで取得するファイルの SHA256 を固定する by @tokuhirom in https://github.com/akaza-im/akaza/pull/644
- SKK 辞書に読みのない行があっても、ほかの行を読み込む by @tokuhirom in https://github.com/akaza-im/akaza/pull/645
- 学習しないよう求められた入力欄では、変換結果を学習しない by @tokuhirom in https://github.com/akaza-im/akaza/pull/647
- docs: 安全な IME を作るための指針を追加する by @tokuhirom in https://github.com/akaza-im/akaza/pull/648

## [v2026.1223.0](https://github.com/akaza-im/akaza/compare/v2026.1222.1...v2026.1223.0) - 2026-12-23

- README を現在の実装に合わせ、「開発途中」の注意書きを外す by @tokuhirom in https://github.com/akaza-im/akaza/pull/620
- SKK-JISYO.user に登録した単語が変換に出ない問題を直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/622
- ひらがなのまま確定したとき、選んでいない候補を学習しない by @tokuhirom in https://github.com/akaza-im/akaza/pull/624
- 直前に確定した語を変換の文脈に使う（既定はオフ） by @tokuhirom in https://github.com/akaza-im/akaza/pull/623
- 入力した「」が『』に変換される問題を直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/627
- 入力状態の管理を IBus に依存しない crate に切り出す by @tokuhirom in https://github.com/akaza-im/akaza/pull/625
- サジェスト中の F7 と、末尾の n の表示を直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/628
- fcitx5 のアドオンを追加する by @tokuhirom in https://github.com/akaza-im/akaza/pull/626
- fcitx5-akaza の .deb を作る by @tokuhirom in https://github.com/akaza-im/akaza/pull/630
- docs: Jasmine との精度差の調査と選び直しの試作の結果を残す by @tokuhirom in https://github.com/akaza-im/akaza/pull/631
- fcitx5 にメニューを付け、.deb を作る by @tokuhirom in https://github.com/akaza-im/akaza/pull/629
- docs: 2-gram の計算式と learn-corpus の補正を見直した結果を残す by @tokuhirom in https://github.com/akaza-im/akaza/pull/632
- feat: 2-gram のコストを条件付き確率にする by @tokuhirom in https://github.com/akaza-im/akaza/pull/633
- 直前に確定した語を既定で変換に使う by @tokuhirom in https://github.com/akaza-im/akaza/pull/634
- fcitx5 版 Akaza の動作確認手順を追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/635

## [v2026.1222.1](https://github.com/akaza-im/akaza/compare/v2026.1222.0...v2026.1222.1) - 2026-12-22

- 更新後に ibus-akaza が起動できなくなる問題を直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/615
- 辞書キャッシュの完成を待たずに IBus へ登録する by @tokuhirom in https://github.com/akaza-im/akaza/pull/616
- ibus 経由の変換を確かめる E2E テストを追加し、CI で動かす by @tokuhirom in https://github.com/akaza-im/akaza/pull/617
- .deb を入れた環境で、ibus 経由の変換まで確かめる by @tokuhirom in https://github.com/akaza-im/akaza/pull/619

## [v2026.1222.0](https://github.com/akaza-im/akaza/compare/v2026.1219.0...v2026.1222.0) - 2026-12-22

- fix: Home/Endキーで確定してからカーソル移動する by @kanalia7355 in https://github.com/akaza-im/akaza/pull/598
- feat: 句読点・記号・空白スタイルを設定できるようにする by @kanalia7355 in https://github.com/akaza-im/akaza/pull/597
- feat: 助数詞テーブルに両・組・粒・株・隻を追加し、局・敗・棟を統合する by @kanalia7355 in https://github.com/akaza-im/akaza/pull/596
- docs: 句読点・記号・空白スタイル設定のADRを追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/601
- perf: モデルと辞書キャッシュを mmap で読み込む by @tokuhirom in https://github.com/akaza-im/akaza/pull/602
- feat: bigram / skip-bigram を行指向の専用形式で格納する by @tokuhirom in https://github.com/akaza-im/akaza/pull/603
- perf: 辞書キャッシュを子プロセスで作る by @tokuhirom in https://github.com/akaza-im/akaza/pull/604
- perf: 辞書の索引に unigram のコストをまとめる by @tokuhirom in https://github.com/akaza-im/akaza/pull/605
- perf: k-best 探索で単語と学習データを番号で引く by @tokuhirom in https://github.com/akaza-im/akaza/pull/606
- perf: n-gram テーブルの詰め方を見直して 2 割小さくする by @tokuhirom in https://github.com/akaza-im/akaza/pull/607
- docs: ドキュメントを現在の実装に合わせる by @tokuhirom in https://github.com/akaza-im/akaza/pull/608
- docs: 将来計画と OSS 日本語 IME の動向調査を追加する by @tokuhirom in https://github.com/akaza-im/akaza/pull/609
- AJIMEE-Bench で変換精度を評価できるようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/611
- .deb を作ってリリースに添付する by @tokuhirom in https://github.com/akaza-im/akaza/pull/614
- SKK 辞書の送りあり項目で読みが重なると候補が欠ける問題を直す by @tokuhirom in https://github.com/akaza-im/akaza/pull/612
- fix: skip-bigram モデルを読めなかった理由をログに出す by @tokuhirom in https://github.com/akaza-im/akaza/pull/610
- make evaluate で SKK-JISYO.L を読むようにする by @tokuhirom in https://github.com/akaza-im/akaza/pull/613

## [v2026.1219.0](https://github.com/akaza-im/akaza/compare/v2026.1218.0...v2026.1219.0) - 2026-12-19

- ci: workflow に最小権限の permissions を明示 by @tokuhirom in https://github.com/akaza-im/akaza/pull/592
- immutable releases 対応: tagpr の release を draft にしてアセット添付後に publish する by @tokuhirom in https://github.com/akaza-im/akaza/pull/594

## [v2026.1217.1](https://github.com/akaza-im/akaza/compare/v2026.1217.0...v2026.1217.1) - 2026-12-17

- perf: k-best の候補ソートを上位 k 件の挿入方式に置き換え by @tokuhirom in https://github.com/akaza-im/akaza/pull/590

## [v2026.1217.0](https://github.com/akaza-im/akaza/compare/v2026.602.0...v2026.1217.0) - 2026-12-17

- fix: 変換ごとに呼ばれる info ログを debug レベルに変更 by @tokuhirom in https://github.com/akaza-im/akaza/pull/563
- cargo-deny の新規 advisory に対応（依存更新） by @tokuhirom in https://github.com/akaza-im/akaza/pull/568
- かな数詞の読みではユーザー学習を <NUM> 汎化しない（せんだい→1000台 対策） by @tokuhirom in https://github.com/akaza-im/akaza/pull/566
- かな数詞の読みで <NUM> 集約スコアにペナルティを加える（せんかい→1000回 対策） by @tokuhirom in https://github.com/akaza-im/akaza/pull/567
- Dependabot で依存更新 PR を作るようにする（Renovate が停止していたため） by @tokuhirom in https://github.com/akaza-im/akaza/pull/570
- Rust 1.100.1 / edition 2024 移行と GitHub Actions・依存の更新 by @tokuhirom in https://github.com/akaza-im/akaza/pull/582
- chore(deps): bump clap-verbosity-flag from 2.2.3 to 3.0.4 by @dependabot[bot] in https://github.com/akaza-im/akaza/pull/581
- GitHub Actions をコミット SHA で固定する（main 向け） by @tokuhirom in https://github.com/akaza-im/akaza/pull/586
- Cargo 依存の major 更新（gtk4, xdg, redb, rand, aes/cbc, cedarwood ほか） by @tokuhirom in https://github.com/akaza-im/akaza/pull/583
- chrono を jiff に置き換え、ADR の運用を始める by @tokuhirom in https://github.com/akaza-im/akaza/pull/584
- rsmarisa を 0.4.3 に更新 by @tokuhirom in https://github.com/akaza-im/akaza/pull/588
- ユーザーデータのシリアライズを bincode から手書きコーデックに置き換える by @tokuhirom in https://github.com/akaza-im/akaza/pull/589
- serde_yaml を serde-saphyr に移行する by @tokuhirom in https://github.com/akaza-im/akaza/pull/587

## [v2026.602.0](https://github.com/akaza-im/akaza/compare/v2026.530.0...v2026.602.0) - 2026-06-02
- エンジン起動時間を 7s → 200ms に短縮 by @tokuhirom in https://github.com/akaza-im/akaza/pull/561

## [v2026.530.0](https://github.com/akaza-im/akaza/compare/v2026.404.0...v2026.530.0) - 2026-05-30
- Bump rand from 0.8.5 to 0.8.6 by @dependabot[bot] in https://github.com/akaza-im/akaza/pull/556
- 変換の速度/品質トレードオフを config から調整可能にする by @tokuhirom in https://github.com/akaza-im/akaza/pull/558
- 長文変換を高速化: skip-bigram コスト計算のボトルネック解消 by @tokuhirom in https://github.com/akaza-im/akaza/pull/560

## [v2026.404.0](https://github.com/akaza-im/akaza/compare/v2026.325.0...v2026.404.0) - 2026-04-04
- 「とこう」の変換候補に「解こう」を追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/552
- かな数詞パーサーから「く」(9)と「し」(4)の読みを削除 by @tokuhirom in https://github.com/akaza-im/akaza/pull/554

## [v2026.322.0](https://github.com/akaza-im/akaza/compare/v2026.313.0...v2026.322.0) - 2026-03-22
- romkan: "she"/"sshe" ローマ字マッピングを追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/547

## [v2026.318.0](https://github.com/akaza-im/akaza/compare/v2026.313.0...v2026.318.0) - 2026-03-18
- romkan: "she"/"sshe" ローマ字マッピングを追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/547

## [v2026.313.0](https://github.com/akaza-im/akaza/compare/v2026.312.0...v2026.313.0) - 2026-03-13
- ユーザー辞書の自動学習データ分離: 課題整理と実装方針 by @tokuhirom in https://github.com/akaza-im/akaza/pull/544
- romkan/keymap の設定ファイルを YAML から JSON に移行 by @tokuhirom in https://github.com/akaza-im/akaza/pull/543
- compound_dict の自動学習データを SKK-JISYO.user から分離 by @tokuhirom in https://github.com/akaza-im/akaza/pull/546

## [v2026.312.0](https://github.com/akaza-im/akaza/compare/v2026.310.2...v2026.312.0) - 2026-03-12
- Add la, li, lu, le, lo, ltsu, ltu, lya, lyu, lyo, lwa by @mattn in https://github.com/akaza-im/akaza/pull/540
- romkan/keymap YAML に name/description を追加 by @mattn in https://github.com/akaza-im/akaza/pull/542

## [v2026.310.2](https://github.com/akaza-im/akaza/compare/v2026.310.1...v2026.310.2) - 2026-03-10
- 半角カタカナを変換候補に追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/538

## [v2026.310.1](https://github.com/akaza-im/akaza/compare/v2026.310.0...v2026.310.1) - 2026-03-10
- feat: libakaza の Windows 対応 by @mattn in https://github.com/akaza-im/akaza/pull/535
- Windows 対応のフォローアップ修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/537

## [v2026.310.0](https://github.com/akaza-im/akaza/compare/v2026.303.0...v2026.310.0) - 2026-03-10
- README: 言語リソースへの謝辞を追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/531
- ユーザー統計データの AES256 CBC 暗号化を実装 by @tokuhirom in https://github.com/akaza-im/akaza/pull/534

## [v2026.303.0](https://github.com/akaza-im/akaza/compare/v2026.228.0...v2026.303.0) - 2026-03-03
- 「各項目」「各プロジェクト」の辞書複合語登録 by @tokuhirom in https://github.com/akaza-im/akaza/pull/527
- LatticeGraph に unknown_bigram_cost フィールドを追加 + 辞書複合語登録 by @tokuhirom in https://github.com/akaza-im/akaza/pull/529
- ユーザー bigram 学習に BOS/EOS を追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/530

## [v2026.227.0](https://github.com/akaza-im/akaza/compare/v2026.225.2...v2026.227.0) - 2026-02-27
- 「うつりこんでる」の分節崩壊を修正し、tokenize-line.sh を改善 by @tokuhirom in https://github.com/akaza-im/akaza/pull/521
- 辞書に「開ける/ひらける」「サイドバー」を追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/523
- 1語候補の未知bigramペナルティ緩和をリランキングに追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/524
- 「かいてない」→「買いてない」の誤変換を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/525

## [v2026.225.2](https://github.com/akaza-im/akaza/compare/v2026.225.1...v2026.225.2) - 2026-02-25
- perf: rsmarisa Agent を再利用して trie 検索のアロケーションを削減 by @tokuhirom in https://github.com/akaza-im/akaza/pull/518
- perf: bigram/skip-bigram の key/value 分離で lookup 高速化 by @tokuhirom in https://github.com/akaza-im/akaza/pull/520

## [v2026.225.1](https://github.com/akaza-im/akaza/compare/v2026.225.0...v2026.225.1) - 2026-02-25
- corpus-stats: Fix normalization examples in README by @omasanori in https://github.com/akaza-im/akaza/pull/515
- refactor: must.txt のエントリを should.txt に移動 by @tokuhirom in https://github.com/akaza-im/akaza/pull/517
- 辞書: 「誤検知」を追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/514

## [v2026.225.0](https://github.com/akaza-im/akaza/compare/v2026.224.0...v2026.225.0) - 2026-02-25
- fix: 空コーパスで evaluate が panic する問題を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/504
- fix: 「ろぐ」→「ログ」の変換を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/506
- fix: FFI コールバックの null ポインタチェックを追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/507
- fix: f32 ソートの NaN panic 防止と config.h 自動生成 by @tokuhirom in https://github.com/akaza-im/akaza/pull/509
- fix: 「すき」→「数寄」のBOS bigram過剰学習を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/508
- fix: tokenize の並列処理でエラー集約し即 panic を防止 by @tokuhirom in https://github.com/akaza-im/akaza/pull/510
- perf: learn-corpus の高速化 — 収束済みの文をスキップ by @tokuhirom in https://github.com/akaza-im/akaza/pull/511
- perf: HashMap を FxHashMap (rustc-hash) に統一 by @tokuhirom in https://github.com/akaza-im/akaza/pull/512
- Sudachi 辞書からカタカナ普通名詞を取り込み by @tokuhirom in https://github.com/akaza-im/akaza/pull/513

## [v2026.224.0](https://github.com/akaza-im/akaza/compare/v2026.220.3...v2026.224.0) - 2026-02-24
- fix: 「したい」→「肢体」の誤変換を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/499
- ci: apt パッケージキャッシュで CI を高速化 by @tokuhirom in https://github.com/akaza-im/akaza/pull/501
- fix: 「さい」→「賽」の誤変換を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/502

## [v2026.220.3](https://github.com/akaza-im/akaza/compare/v2026.220.2...v2026.220.3) - 2026-02-20
- 「他責」を辞書・コーパスに追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/494
- 「あらいだそう」→「洗い出そう」の変換を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/496
- feat: Sudachi 辞書から固有名詞を SKK-JISYO.akaza に統合 by @tokuhirom in https://github.com/akaza-im/akaza/pull/497
- fix: 辞書エントリのクリーンアップフィルタを追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/498

## [v2026.220.2](https://github.com/akaza-im/akaza/compare/v2026.220.1...v2026.220.2) - 2026-02-20
- Add pub lookup methods to unigram and bigram LM by @tokuhirom in https://github.com/akaza-im/akaza/pull/492

## [v2026.220.1](https://github.com/akaza-im/akaza/compare/v2026.220.0...v2026.220.1) - 2026-02-20
- feat: tagpr リリース時に Cargo.toml のバージョンを自動更新 by @tokuhirom in https://github.com/akaza-im/akaza/pull/489

## [v2026.220.0](https://github.com/akaza-im/akaza/compare/v2026.218.1...v2026.220.0) - 2026-02-20
- feat: モデルファイルにバージョン情報を埋め込む by @tokuhirom in https://github.com/akaza-im/akaza/pull/487

## [v2026.218.1](https://github.com/akaza-im/akaza/compare/v2026.218.0...v2026.218.1) - 2026-02-18
- fix: install-model のダウンロード元をモノレポに修正しタグを固定 by @tokuhirom in https://github.com/akaza-im/akaza/pull/481
- fix: 助数詞単漢字の LM スコアフォールバックを追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/483
- feat: 「誤情報」の辞書登録 + チューニング知見・check使い方追記 + vibrato辞書ターゲット追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/484
- feat: 「誤情報」の辞書登録・コーパス追加 + vibrato辞書ターゲット追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/485
- fix: 「誤情報」コーパスを複合語登録に修正（ご→誤 退行修正） by @tokuhirom in https://github.com/akaza-im/akaza/pull/486

## [v2026.218.0](https://github.com/akaza-im/akaza/compare/v0.5.0...v2026.218.0) - 2026-02-18
- docs: 評価方法のドキュメントを追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/454
- fix: convert メソッドでリランキングが適用されない問題を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/455
- feat: 数字+接尾辞の複合トークン正規化改善 by @tokuhirom in https://github.com/akaza-im/akaza/pull/457
- refactor: KANSUJI 動的マーカーを廃止し静的候補生成に統一 by @tokuhirom in https://github.com/akaza-im/akaza/pull/458
- akaza-default-model と akaza-corpus-stats をモノレポに統合 by @tokuhirom in https://github.com/akaza-im/akaza/pull/459
- fix: UniDic CSJ ダウンロードを GitHub Release ミラーに変更 by @tokuhirom in https://github.com/akaza-im/akaza/pull/460
- docs: README 重複整理（リポジトリ統合後） by @tokuhirom in https://github.com/akaza-im/akaza/pull/461
- docs: corpus-stats/docs/ を docs/ に移動 by @tokuhirom in https://github.com/akaza-im/akaza/pull/462
- docs: default-model/docs/ を docs/ に移動 by @tokuhirom in https://github.com/akaza-im/akaza/pull/463
- docs: UniDic カタカナ語抽出の説明を data-flow.md に追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/464
- 実装完了: 数値+助数詞変換を再設計して動的候補生成を拡張 by @tokuhirom in https://github.com/akaza-im/akaza/pull/465
- 百の位の促音便形をかな数詞パーサに追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/467
- fix: corpus-stats release 先を akaza-im/akaza-corpus-stats に修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/468
- chore: corpus-stats v2026.0216.0 に更新 + 評価履歴の参照先を追記 by @tokuhirom in https://github.com/akaza-im/akaza/pull/469
- feat: evaluate 結果のファイル保存改善（ブランチ名・corpus-stats バージョン追加） by @tokuhirom in https://github.com/akaza-im/akaza/pull/470
- docs: corpus-stats v2026.0216.0 比較レポート by @tokuhirom in https://github.com/akaza-im/akaza/pull/471
- BAD 傾向分析スクリプトと分析レポートの追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/472
- fix: 小文字かな始まりの不正辞書エントリの混入を防止 by @tokuhirom in https://github.com/akaza-im/akaza/pull/473
- docs: 四字熟語ソース調査結果をBAD傾向分析レポートに追記 by @tokuhirom in https://github.com/akaza-im/akaza/pull/474
- fix: 数値複合語の LM スコア選択でリテラルと正規化版の良い方を採用 by @tokuhirom in https://github.com/akaza-im/akaza/pull/475
- chore: tagpr を CalVer モードに変更 by @tokuhirom in https://github.com/akaza-im/akaza/pull/477
- fix: 「失敗しないように」が「失敗し内容に」になる分節崩壊を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/476
- chore: tagpr を v1.17.0 に更新 by @tokuhirom in https://github.com/akaza-im/akaza/pull/479

## [v0.5.0](https://github.com/akaza-im/akaza/compare/v0.4.0...v0.5.0) - 2026-02-12
- docs: k-best リランキング機構の設計方針 by @tokuhirom in https://github.com/akaza-im/akaza/pull/430
- feat: k-best リランキング機構を実装 by @tokuhirom in https://github.com/akaza-im/akaza/pull/432
- fix: evaluate/check でリランキングが反映されるように修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/433
- docs: リランキング評価レポートを追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/434
- feat: length-weight のデフォルト値を 2.0 に設定 by @tokuhirom in https://github.com/akaza-im/akaza/pull/435
- feat: skip-bigram リランキングの実装 by @tokuhirom in https://github.com/akaza-im/akaza/pull/436
- feat: skip-bigram を Viterbi DP に統合し変換精度を向上 by @tokuhirom in https://github.com/akaza-im/akaza/pull/437
- feat: learn-corpus で skip-bigram の学習に対応 by @tokuhirom in https://github.com/akaza-im/akaza/pull/439
- feat: lefthook による pre-commit フック設定を追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/438
- fix: check/evaluate の skip-bigram-weight デフォルトを 0.2 に修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/440
- feat: ユーザー適応学習に skip-bigram を追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/441
- perf: with_capacity 追加とバッファ再利用でメモリアロケーション削減 by @tokuhirom in https://github.com/akaza-im/akaza/pull/442
- perf: libakaza の HashMap/HashSet を FxHashMap/FxHashSet に置き換え by @tokuhirom in https://github.com/akaza-im/akaza/pull/443

## [v0.4.0](https://github.com/akaza-im/akaza/compare/v0.3.0...v0.4.0) - 2026-02-11
- feat: 数字トークンの <NUM> 正規化による LM スコア集約 by @tokuhirom in https://github.com/akaza-im/akaza/pull/426
- fix: 裸の数字トークンを <NUM> 正規化から除外 by @tokuhirom in https://github.com/akaza-im/akaza/pull/428
- docs: 数字トークンの <NUM> 正規化について README に追記 by @tokuhirom in https://github.com/akaza-im/akaza/pull/429

## [v0.3.0](https://github.com/akaza-im/akaza/compare/v0.2.4...v0.3.0) - 2026-02-10
- akaza-data check コマンドを改善 by @tokuhirom in https://github.com/akaza-im/akaza/pull/380
- update deps by @tokuhirom in https://github.com/akaza-im/akaza/pull/383
- wordcnt-unigram: homograph_hack / score_hack を除去 by @tokuhirom in https://github.com/akaza-im/akaza/pull/385
- get_edge_cost のパフォーマンス改善 by @tokuhirom in https://github.com/akaza-im/akaza/pull/388
- add tokenize-line subcommand by @tokuhirom in https://github.com/akaza-im/akaza/pull/390
- use rsmarisa-0.3.0 for performance by @tokuhirom in https://github.com/akaza-im/akaza/pull/389
- learn-corpus コマンドのコーパスファイル説明を README に追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/391
- evaluate: [BAD] ログ行に入力の読みを追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/392
- tokenize-line: stdin からの複数行入力に対応 by @tokuhirom in https://github.com/akaza-im/akaza/pull/393
- evaluate: [BAD] ログを2行形式に簡潔化 by @tokuhirom in https://github.com/akaza-im/akaza/pull/394
- check: stdin からの複数行入力に対応 by @tokuhirom in https://github.com/akaza-im/akaza/pull/395
- README: かな漢字変換の仕組み・現状の制約・改善案を追記 by @tokuhirom in https://github.com/akaza-im/akaza/pull/396
- segmenter: unwrap() を除去し空文字列でのクラッシュを防止 by @tokuhirom in https://github.com/akaza-im/akaza/pull/397
- akaza-data tokenize のメモリアロケーション最適化 by @tokuhirom in https://github.com/akaza-im/akaza/pull/400
- k-best ビタビを導入し Tab キーで分節パターンを切り替え可能に by @tokuhirom in https://github.com/akaza-im/akaza/pull/398
- check: --k-best オプションで分節パターンを確認可能に by @tokuhirom in https://github.com/akaza-im/akaza/pull/401
- k-best 分節パターンとサジェスト機能の導入 by @tokuhirom in https://github.com/akaza-im/akaza/pull/403
- suggest 設定フラグを削除し、サジェストを常時有効化 by @tokuhirom in https://github.com/akaza-im/akaza/pull/404
- rsmarisa を 0.4.0 に更新 by @tokuhirom in https://github.com/akaza-im/akaza/pull/405
- README: 数字の動的変換の仕組みを追記 by @tokuhirom in https://github.com/akaza-im/akaza/pull/406
- BOS/EOS bigram を導入し、文頭・文末の文脈情報を活用 by @tokuhirom in https://github.com/akaza-im/akaza/pull/407
- akaza-data tokenize のメモリ確保を削減し高速化 by @tokuhirom in https://github.com/akaza-im/akaza/pull/408
- wfreq のメモリ確保を削減し高速化 by @tokuhirom in https://github.com/akaza-im/akaza/pull/410
- wordcnt-bigram の count_bigram を Vec 排除・1パス化で高速化 by @tokuhirom in https://github.com/akaza-im/akaza/pull/411
- wfreq/wordcnt-bigram の HashMap を FxHashMap に切り替え by @tokuhirom in https://github.com/akaza-im/akaza/pull/412
- evaluate: k-best スコアリングで BAD の重大度を分類 by @tokuhirom in https://github.com/akaza-im/akaza/pull/409
- 変換パイプラインのアロケーション削減 by @tokuhirom in https://github.com/akaza-im/akaza/pull/413
- 変換パイプラインの自明なアロケーション削減 by @tokuhirom in https://github.com/akaza-im/akaza/pull/414
- evaluate: 全角数字を半角に正規化してから変換する by @tokuhirom in https://github.com/akaza-im/akaza/pull/415
- evaluate: std::thread::scope でコーパス評価を並列化 by @tokuhirom in https://github.com/akaza-im/akaza/pull/416
- wfreq: fold+reduce で逐次マージし OOM を防止 by @tokuhirom in https://github.com/akaza-im/akaza/pull/417
- wfreq: redb でオンディスク集計し OOM を防止 by @tokuhirom in https://github.com/akaza-im/akaza/pull/418
- wfreq: バッチ commit でトランザクションオーバーヘッドを削減 by @tokuhirom in https://github.com/akaza-im/akaza/pull/419
- wfreq: 制御文字を含むワードのスキップ + parse_wfreq 堅牢化 by @tokuhirom in https://github.com/akaza-im/akaza/pull/420
- wordcnt-bigram: redb でオンディスク集計し OOM を防止 by @tokuhirom in https://github.com/akaza-im/akaza/pull/421
- vocab: wfreq パース時の unwrap panic を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/422
- vocab: 日本語文字を含まない surface をフィルタ by @tokuhirom in https://github.com/akaza-im/akaza/pull/423
- k-best コスト表示バグ修正: 累積コストの二重カウントを解消 by @tokuhirom in https://github.com/akaza-im/akaza/pull/424
- feat: コーパスソースの重み付け対応 (path:weight 形式) by @tokuhirom in https://github.com/akaza-im/akaza/pull/425

## [v0.2.3](https://github.com/akaza-im/akaza/compare/v0.2.2...v0.2.3) - 2026-02-05
- Guard crash risks and stabilize cache tests by @tokuhirom in https://github.com/akaza-im/akaza/pull/361
- AGENTS.md に cargo fmt 実行の注意を追記 by @tokuhirom in https://github.com/akaza-im/akaza/pull/362
- akaza-dict の引数不足クラッシュを回避 by @tokuhirom in https://github.com/akaza-im/akaza/pull/364
- make install で akaza-conf/akaza-dict もインストール by @tokuhirom in https://github.com/akaza-im/akaza/pull/365
- 設定保存時にconfigディレクトリを作成 by @tokuhirom in https://github.com/akaza-im/akaza/pull/366
- cargo-deny-action をCIで利用 by @tokuhirom in https://github.com/akaza-im/akaza/pull/367
- akaza-conf のOK後にウィンドウを閉じる by @tokuhirom in https://github.com/akaza-im/akaza/pull/368
- Shift+矢印で文節フォーカスを維持 by @tokuhirom in https://github.com/akaza-im/akaza/pull/369
- 入力モードメニューのチェック状態を同期 by @tokuhirom in https://github.com/akaza-im/akaza/pull/371
- README に ibus restart の記載を追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/370
- Clippy 警告の解消 by @tokuhirom in https://github.com/akaza-im/akaza/pull/373
- デバッグ用スクリプト名を整理 by @tokuhirom in https://github.com/akaza-im/akaza/pull/375
- ユーザー辞書メニューの初期表示と作成 by @tokuhirom in https://github.com/akaza-im/akaza/pull/372
- 設定メニューが動作しない問題を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/376
- preedit テキストが黒背景に黒文字で見えない問題を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/377
- Bump time from 0.3.46 to 0.3.47 by @dependabot[bot] in https://github.com/akaza-im/akaza/pull/378

## [v0.2.2](https://github.com/akaza-im/akaza/compare/v0.2.1...v0.2.2) - 2026-02-03
- Migrate from marisa-sys to rsmarisa by @tokuhirom in https://github.com/akaza-im/akaza/pull/343
- Remove marisa-sys directory by @tokuhirom in https://github.com/akaza-im/akaza/pull/345
- Add comprehensive test coverage for conversion engine by @tokuhirom in https://github.com/akaza-im/akaza/pull/346
- Add CLAUDE.md with development guidelines by @tokuhirom in https://github.com/akaza-im/akaza/pull/347
- Fix crash risk with invalid keyval in ibus-akaza by @tokuhirom in https://github.com/akaza-im/akaza/pull/349
- Fix crash risk in extend_clause with empty yomi by @tokuhirom in https://github.com/akaza-im/akaza/pull/348
- Fix panic in build_string with out-of-bounds node_selected by @tokuhirom in https://github.com/akaza-im/akaza/pull/350
- CLAUDE.md の更新: PR 言語ポリシーとテストガイドラインの追加 by @tokuhirom in https://github.com/akaza-im/akaza/pull/352
- Phase 1: Convert ibus-akaza to lib+bin structure for testing by @tokuhirom in https://github.com/akaza-im/akaza/pull/356
- make install-model ターゲットを追加し、make install に統合 by @tokuhirom in https://github.com/akaza-im/akaza/pull/357
- gnome-terminal で日本語入力時にクラッシュする問題を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/358
- Fix crash risks in graph_resolver with proper error handling by @tokuhirom in https://github.com/akaza-im/akaza/pull/351
- プリエディット属性の範囲指定ミスによる gnome-terminal クラッシュを修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/360
- ibus-akaza の unwrap/panic を穏当なエラーハンドリングに置換 by @tokuhirom in https://github.com/akaza-im/akaza/pull/359

## [v0.2.1](https://github.com/akaza-im/akaza/compare/v0.2.0...v0.2.1) - 2026-01-27
- fix off by one for lookup table selection. by @tokuhirom in https://github.com/akaza-im/akaza/pull/257
- Refactor _update_lookup_table by @tokuhirom in https://github.com/akaza-im/akaza/pull/261
- ライブコンバージョンのルックアップテーブル処理を変更 Close #259 by @tokuhirom in https://github.com/akaza-im/akaza/pull/262
- kk /株式会社/ のようなアルファベットのみのものを辞書から読まないように by @tokuhirom in https://github.com/akaza-im/akaza/pull/264
- 数字を分節として取り出すようにする Close #263 by @tokuhirom in https://github.com/akaza-im/akaza/pull/265
- Optmize cargo deny by @tokuhirom in https://github.com/akaza-im/akaza/pull/266
- 漢数字入力機能 Close #67 by @tokuhirom in https://github.com/akaza-im/akaza/pull/267
- Refactor ibus by @tokuhirom in https://github.com/akaza-im/akaza/pull/269
- Use "default" layout. Close #244 by @tokuhirom in https://github.com/akaza-im/akaza/pull/270
- Ibus refactor2 by @tokuhirom in https://github.com/akaza-im/akaza/pull/272
- SKK-JISYO.L をデフォルトで読み込むようにする Close #258 by @tokuhirom in https://github.com/akaza-im/akaza/pull/273
- ibus-akaza をリファクタリングしたことによりエンバグした部分を修正 by @tokuhirom in https://github.com/akaza-im/akaza/pull/274
- [非互換] コストの計算を利用時にするように変更。 by @tokuhirom in https://github.com/akaza-im/akaza/pull/275
- 平仮名を優先する。 #252 by @tokuhirom in https://github.com/akaza-im/akaza/pull/276
- add TUT romkan map #239 by @tokuhirom in https://github.com/akaza-im/akaza/pull/277
- ライブコンバージョンモードでも、lookup table by @tokuhirom in https://github.com/akaza-im/akaza/pull/278
- refactor keymap by @tokuhirom in https://github.com/akaza-im/akaza/pull/279
- add kana-preferred mode for akaza-data tokenizer. by @tokuhirom in https://github.com/akaza-im/akaza/pull/280
- make a directory before install files by @tkng in https://github.com/akaza-im/akaza/pull/283
- refactor akaza-conf by @tokuhirom in https://github.com/akaza-im/akaza/pull/284
- User dict by @tokuhirom in https://github.com/akaza-im/akaza/pull/286
- change keyboard layout to "default" by @tkng in https://github.com/akaza-im/akaza/pull/287
- Revert "平仮名を優先する。 #252" by @tokuhirom in https://github.com/akaza-im/akaza/pull/290
- add executable bit for ibus-akaza installation by @tokuhirom in https://github.com/akaza-im/akaza/pull/292
- fix the current directory retrieving feature by @tokuhirom in https://github.com/akaza-im/akaza/pull/295
- Fix rustfmt formatting issues by @tokuhirom in https://github.com/akaza-im/akaza/pull/301
- Separate lint and test jobs in CI workflow by @tokuhirom in https://github.com/akaza-im/akaza/pull/304
- Pin Rust version to 1.67.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/306
- Fix clippy warnings for Rust 1.67.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/307
- Upgrade Rust to 1.68.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/309
- Upgrade Rust to 1.69.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/310
- Upgrade Rust to 1.70.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/311
- Upgrade Rust to 1.71.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/312
- Upgrade Rust to 1.72.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/313
- Upgrade Rust to 1.73.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/314
- Upgrade Rust from 1.73.0 to 1.74.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/315
- Upgrade Rust from 1.74.0 to 1.75.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/316
- Upgrade Rust from 1.75.0 to 1.77.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/317
- Add cargo-deny job to CI by @tokuhirom in https://github.com/akaza-im/akaza/pull/318
- Bump rustix from 0.36.9 to 0.36.16 by @dependabot[bot] in https://github.com/akaza-im/akaza/pull/296
- Bump unsafe-libyaml from 0.2.7 to 0.2.10 by @dependabot[bot] in https://github.com/akaza-im/akaza/pull/297
- Upgrade Rust from 1.77.0 to 1.81.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/320
- Upgrade Rust from 1.81.0 to 1.88.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/321
- Fix cargo-deny by installing manually by @tokuhirom in https://github.com/akaza-im/akaza/pull/319
- Upgrade Rust from 1.88.0 to 1.92.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/322
- Update dependencies to latest compatible versions by @tokuhirom in https://github.com/akaza-im/akaza/pull/300
- Fix cargo-deny: Add Apache-2.0 WITH LLVM-exception to allowed licenses by @tokuhirom in https://github.com/akaza-im/akaza/pull/323
- Add Renovate configuration by @tokuhirom in https://github.com/akaza-im/akaza/pull/325
- Add Unicode-3.0 to allowed licenses by @tokuhirom in https://github.com/akaza-im/akaza/pull/324
- Update kelp from 0.4.0 to 0.6.0 to remove atty dependency by @tokuhirom in https://github.com/akaza-im/akaza/pull/327
- Update vibrato from 0.3.3 to 0.4.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/328
- Add workspace resolver = "2" setting by @tokuhirom in https://github.com/akaza-im/akaza/pull/298
- Update vibrato from 0.4.0 to 0.5.0 by @tokuhirom in https://github.com/akaza-im/akaza/pull/329
- Update vibrato to 0.5.2 by @tokuhirom in https://github.com/akaza-im/akaza/pull/330
- Remove unnecessary extern crate declarations by @tokuhirom in https://github.com/akaza-im/akaza/pull/299
- Update GTK4 dependencies to 0.6.6 by @tokuhirom in https://github.com/akaza-im/akaza/pull/331
- Update GTK4 dependencies to 0.7.3 by @tokuhirom in https://github.com/akaza-im/akaza/pull/332
- Update GTK4 dependencies to 0.8.2 by @tokuhirom in https://github.com/akaza-im/akaza/pull/333
- Update GTK4 dependencies to 0.9.7 by @tokuhirom in https://github.com/akaza-im/akaza/pull/334
- Update GTK4 dependencies from 0.9.7 to 0.10.3 by @tokuhirom in https://github.com/akaza-im/akaza/pull/335
- Update dependencies to latest versions by @tokuhirom in https://github.com/akaza-im/akaza/pull/336
- Add tagpr and update README by @tokuhirom in https://github.com/akaza-im/akaza/pull/337
- Update README with comprehensive improvements by @tokuhirom in https://github.com/akaza-im/akaza/pull/338
- Fix tagpr workflow to use GitHub App token by @tokuhirom in https://github.com/akaza-im/akaza/pull/339
- Update renovate.json by @tokuhirom in https://github.com/akaza-im/akaza/pull/340
- Make Renovate more aggressive with frequent updates by @tokuhirom in https://github.com/akaza-im/akaza/pull/341

## [v0.1.7](https://github.com/akaza-im/akaza/compare/v0.1.6...v0.1.7) - 2026-01-27
- Update GTK4 dependencies from 0.5.5 to 0.10.3
- Update common dependencies to latest versions
- Fix env_logger 0.11 API compatibility
