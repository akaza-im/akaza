# OSS 日本語 IME の動向調査 (2026-12)

[将来計画](../../roadmap.md)を考えるために、2026 年 12 月 22 日時点の OSS の日本語 IME の動きをまとめた。
各プロジェクトの README・リリースノート・開発者の記事をもとにしていて、実際に動かしての比較はしていない。
精度の数字は、断りのないかぎり各プロジェクトの自己申告である。

## まとめ

1. **ニューラル変換が標準装備になりつつある。** 新しい IME の多くが、手元の PC で動く小型モデルを使う。クラウドに送らないことを売りにするものが多い。
2. **ニューラルを使わずに同等の精度を出した例が出た。** Jasmine は統計テーブルと決定木だけで、公開ベンチマークの zenz を上回ったと報告している。
3. **精度の差は「前後の文脈」と「候補の選び方」で付いている。** 辞書の大きさよりも、ラティスから何を選ぶかが焦点になっている。
4. **AJIMEE-Bench が共通のものさしになった。** ただし条件が揃っていないので、数字どうしの比較には注意がいる。
5. **ライブ変換、英単語の混在、予測、打ち間違いの補正**が、新しい IME の機能の中心になっている。
6. **Linux では fcitx5 向けの実装が目立つ。** 新しい IME は fcitx5 だけに対応するか、IBus と両方に対応している。

## プロジェクト別

| プロジェクト | 対応環境 | 変換方式 | 注目点 |
|---|---|---|---|
| [Mozc](https://github.com/google/mozc) | Windows / macOS / Linux / Android | 統計（ラティス） | 12 年ぶりにメジャーバージョンを 3 に上げた |
| [azooKey](https://github.com/azooKey/azooKey-Desktop) | macOS | 辞書 + ニューラル (Zenzai) | プロフィールや文脈で変換を調整。v0.1.5 で高速化 |
| [hazkey](https://github.com/7ka-Hiira/hazkey) | Linux (fcitx5) | azooKey のエンジン | azooKey を Linux で使える |
| [Karukan](https://github.com/togatoga/karukan) | Linux (fcitx5) / macOS | ニューラル (llama.cpp) + 辞書 | Rust 製。入力の状態管理を共通の crate にまとめている |
| [Setsuna IME](https://github.com/esehehelp/setsuna-ime) | Windows / Linux (fcitx5) / Android (開発中) | 非自己回帰ニューラル | Rust 製。約 15 MB のモデルが CPU だけで約 1 ms |
| [Mozkey](https://github.com/koyasi777/mozkey) | Windows / macOS | Mozc + Zenz による補正 | Mozc の結果にいつでも戻せる二層構成 |
| [Mozc Zen](https://github.com/firelzrd/mozc-zen) | Windows / Linux (fcitx5) | Mozc + zenz | 自信のない箇所をかなのまま残すライブ変換 |
| [iroha](https://github.com/TetsuakiBaba/iroha) | macOS / Windows / Linux (IBus, fcitx5) | ニューラル (約 82 MB) | 文節を打ち直すと前後も変換し直す |
| [KuzuKey](https://github.com/1llum1n4t1s/KuzuKey) | Windows | azooKey のエンジンを Rust に移植 | Zenzai は同梱だが既定で無効 |
| [Jasmine](https://huggingface.co/pakutoma/jasmine-conversion) | Android / Windows | 統計 + 決定木 (LightGBM) | ニューラルを使わずに高精度 |

### Mozc

[2025 年 10 月から 2026 年 10 月までの主な変更](https://zenn.dev/komatsuh/articles/komatsuh_mozc_updates_from_2025_10)によると、変換方式を変える動きはなく、辞書の更新、ユーザー辞書の優先順位の調整、数字の後の助数詞の優先、Linux の候補ウィンドウの改善などが中心である。

同じ記事で開発者の小松弘幸氏は、LLM によって IME の自作が手軽になったこと、Mozc には自作 IME の基盤や参考実装としての役割もあることを書いている。実際に、Mozkey、Mozc Zen、JasmineMozc はどれも Mozc の上に作られている。

Mozc は[語彙と変換結果に関する方針](https://github.com/google/mozc/blob/master/VOCABULARY_POLICY.md)を定め、個別の単語や誤変換についての議論を GitHub では受け付けないことにした。少人数で続けるための線引きとして参考になる。

### Zenzai / zenz

azooKey のために作られた、かな漢字変換専用の小型の言語モデル。上の表でも、Mozkey、Mozc Zen、KuzuKey、hazkey が使っている。
公開されている重みのライセンスは [CC BY-SA 4.0](https://huggingface.co/Miwa-Keita/zenz-v3.2-small-gguf)。

### Jasmine

2026 年 12 月 9 日に[公開された](https://zenn.dev/pakutoma/articles/832091bb49b794)。akaza に近い方式で、最も参考になる。

- Mozc のラティスの候補を、文頭から順に LightGBM で並べ替える
- 特徴量は、Mozc のコストに加え、単語・文字・内容語の n-gram と word2vec の類似度
- 統計は [FineWeb-2](https://huggingface.co/datasets/HuggingFaceFW/fineweb-2) の日本語（約 4 億文書）から作成
- 調整用の約 3 万文には、LLM で読みを付けている
- 統計テーブルは 1 GB / 5 GB / 10 GB の 3 種類。1 GB 版でも精度の低下は小さい
- モデルと統計テーブルは Apache-2.0

## 精度の比較

### Jasmine が公開している比較

[モデルカード](https://huggingface.co/pakutoma/jasmine-conversion)から抜粋。Acc@1 は第 1 候補が正解と完全に一致した割合、CER は文字の誤り率。

| モデル | AJIMEE-Bench (200 問) Acc@1 / CER | Anthy corpus.1 (1,745 問) Acc@1 / CER |
|---|---|---|
| Mozc + 拡張辞書 | 55.00% / 4.99% | 63.67% / 5.69% |
| zenz-v3.2-small (70 MB) | 85.00% / 1.77% | 69.74% / 4.52% |
| Jasmine 1 GB | 84.50% / 1.60% | 70.43% / 4.35% |
| Jasmine 5 GB | 88.50% / 1.23% | 71.06% / 4.23% |

akaza を同じデータで測った結果は[将来計画](../../roadmap.md#現在地)に載せた。

### 数字を読むときの注意

- **条件が揃っていない。** 問題数、左文脈を渡すか、全角と半角を区別するかが資料ごとに違う。たとえば Setsuna IME の数字は、AJIMEE を含む 628 件の独自の評価セットで測ったもので、上の表とは比べられない。
- **学習データと重なっている可能性がある。** AJIMEE-Bench は Wikipedia から作られている。Wikipedia で学習したモデルには有利に働きうる。Mozc Zen の README もこの点に触れている。akaza も Wikipedia を使っているので同じである。
- **Anthy コーパスでは差が縮む。** 表記の好み（「頃」と「ごろ」など）で不正解になる問題が多く、完全一致率は上がりにくい。

### N-best の並べ替えだけでは足りない

iroha の [README](https://github.com/TetsuakiBaba/iroha) に参考になる記録がある。AJIMEE-Bench の 200 問で、zenz に直接生成させると 84.5% だったのに対し、ラティスから出した候補を zenz で採点し直すと 66.5% だった。長い文では、10 件の候補に正解が入らないためと説明している。

[Mozc の候補 10 件を zenz で並べ替えた実験](https://zenn.dev/4g/articles/4ac53b947d2fb3)でも、左文脈のない 100 問で 47% から 73% に上がったものの、候補 10 件に正解が入っている割合 (80%) が上限になっている。

## 入力体験

- **ライブ変換の弱点への対処が進んでいる。** Mozkey は変換を遅らせる時間を調整でき、読みをルビで表示する。Mozc Zen は自信のない箇所をかなのまま残す。Setsuna IME は入力途中の末尾の語をかなのまま保つ。
- **迷った箇所を知らせる。** Setsuna IME は、対立候補との差が小さい文節に印を付け、Tab でそこへ飛べる。
- **日本語入力のまま英単語を打てる。** Setsuna IME は英単語・URL・ファイルパスを判別してそのまま残し、Mozkey は英字表記の辞書を持つ。
- **辞書の引っ越しが楽になっている。** Karukan や Setsuna IME は、Mozc 形式のユーザー辞書を読み込める。
- **LLM による書き換えや翻訳、音声入力**を付ける IME もあるが、多くは任意の機能である。

## Linux の入力基盤

- **GNOME** は Wayland の input-method プロトコルを使わず、IBus の D-Bus プロトコルで IME とつながる。Fcitx 5 も [IBus 互換のフロントエンド経由](https://fcitx-im.org/wiki/Using_Fcitx_5_on_Wayland)で GNOME に対応している。
- **KDE・Sway・Hyprland・COSMIC** は Wayland の input-method プロトコルを使う。2026 年 4 月の [IBus 1.5.34](https://fedoraproject.org/wiki/Changes/IBus_1.5.34) は、これらの環境向けに、入力欄の種類の通知や、周辺テキストの削除に対応した。

IBus の対応は今も進んでいるので、IBus 版を捨てる理由はない。一方で、上の表の Linux 向け IME は、どれも fcitx5 に対応している。

## 参考資料

- [2026 年 5 月の IME に関するできごと](https://zenn.dev/komatsuh/articles/komatsuh_ime_news_2026_05)
- [2026 年 6 月の IME に関するできごと](https://zenn.dev/komatsuh/articles/komatsuh_ime_news_2026_06)
- [azooKey-Desktop v1.0 に向けたロードマップ](https://github.com/azooKey/azooKey-Desktop/issues/181)
- [IBus 1.5.34 RC1 の告知](http://www.mail-archive.com/ibus-devel@googlegroups.com/msg13058.html)
- [AJIMEE-Bench](https://github.com/azooKey/AJIMEE-Bench)
