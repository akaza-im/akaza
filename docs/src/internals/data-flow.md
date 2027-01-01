# データフロー

Akaza の言語モデルとシステム辞書は、2つのディレクトリに分かれたパイプラインで構築される。

| ディレクトリ | 役割 |
|---|---|
| [`corpus-stats/`](https://github.com/akaza-im/akaza/tree/main/corpus-stats) | コーパスの収集・トーカナイズ・統計データ生成 |
| [`default-model/`](https://github.com/akaza-im/akaza/tree/main/default-model) | 統計データからモデルと辞書を構築 |

## 1. コーパス統計の生成 (corpus-stats)

オープンなコーパスからトーカナイズ済みの n-gram 統計データを生成する。
わかちがき処理及びよみがな処理には [Vibrato](https://github.com/daac-tools/vibrato) (ipadic) を利用している。
複数の読みがある語は、`corpus-stats/reading-table.tsv` の割合で読みを振り分ける ([ADR 0023](https://github.com/akaza-im/akaza/blob/main/docs/adr/0023-split-readings-in-tokenizer.md))。

### データソース

| ソース | 内容 |
|---|---|
| 日本語 Wikipedia | CirrusSearch ダンプ (NDJSON) |
| 青空文庫 | git submodule で取り込み |
| CC-100 Japanese | Common Crawl ベースの大規模テキスト (品質フィルタ適用) |

CC-100 は `-full` バリアントで使用され、重み付き（デフォルト 0.3）で統計に組み込まれる。

#### CC-100 の重み 0.3 の根拠

Wikipedia は百科事典的な語彙に偏り、日常語（買う・結構・寝る・使う等）の頻度が低い。CC-100 はこれを補うために導入されたが、CC-100 は jawiki の約 1.9 倍のボリュームがあり、そのまま統合すると機能語の崩壊（`と→途`、`さい→賽` 等）が発生し再現率が 1.28% 低下する。

weight=0.3 を適用すると実効的な寄与は `1.9 × 0.3 ≒ 0.57 倍`となり、jawiki の統計を基盤としつつ CC-100 で日常語を補強する構成が実現できる。この設定で Good +316、再現率 +0.59% の改善が確認された。

詳細な評価は [CC-100 重み付き統合レポート](notes/default-model/cc100-weighted-integration.md) を参照。

full バリアントには、CC-100 だけから作った文字 4-gram の確率 (`char-ngram.arpa`) も入る。変換候補の選び直しに使う（[ADR 0022](https://github.com/akaza-im/akaza/blob/main/docs/adr/0022-char-ngram-table.md)）。

### パイプライン

```mermaid
graph TD
    subgraph データソース
        jawiki[日本語 Wikipedia]
        aozora[青空文庫]
        cc100[CC-100 Japanese]
    end

    subgraph テキスト抽出
        jawiki --> extract_cirrus[extract-cirrus.py]
        cc100 --> extract_cc100[extract-cc100.py]
    end

    subgraph "Vibrato でトーカナイズ"
        extract_cirrus --> tokenize_jawiki[jawiki/vibrato-ipadic/]
        aozora --> tokenize_aozora[aozora_bunko/vibrato-ipadic/]
        extract_cc100 --> tokenize_cc100[cc100/vibrato-ipadic/]
    end

    subgraph 統計データ生成
        tokenize_jawiki --> wfreq[wfreq 単語頻度集計]
        tokenize_aozora --> wfreq
        tokenize_cc100 -.->|weight=0.3| wfreq

        wfreq --> vocab[vocab 語彙抽出 threshold=16]
        wfreq --> unigram_trie[unigram.wordcnt.trie]

        unigram_trie --> bigram_trie[bigram.wordcnt.trie threshold=3]
        tokenize_jawiki --> bigram_trie
        tokenize_aozora --> bigram_trie
        tokenize_cc100 -.-> bigram_trie

        unigram_trie --> skip_bigram_trie[skip-bigram.wordcnt.trie threshold=3]
        tokenize_jawiki --> skip_bigram_trie
        tokenize_aozora --> skip_bigram_trie
        tokenize_cc100 -.-> skip_bigram_trie
    end

    subgraph "成果物 (GitHub Releases)"
        unigram_trie --> release[akaza-corpus-stats.tar.gz]
        bigram_trie --> release
        skip_bigram_trie --> release
        vocab --> release
    end
```

※ 破線は `-full` バリアントのみで使用される CC-100 のフローを示す。

## 2. モデル構築 (default-model)

[akaza-corpus-stats](https://github.com/akaza-im/akaza-corpus-stats/releases) のリリースから成果物をダウンロードし、コーパス補正を加えてモデルと辞書を構築する。

### コーパス補正

Wikipedia・青空文庫のデータには偏りがあるため、手作業で作成したコーパスでスコアを補正する。

| ファイル | エポック数 | 用途 |
|----------|-----------|------|
| `must.txt` | 10,000 | 必ず変換できなくてはならない表現 |
| `should.txt` | 100 | 変換できてほしい表現 |
| `may.txt` | 10 | できれば変換できてほしい表現 |

### パイプライン

```mermaid
graph TD
    subgraph 入力
        corpus_stats[akaza-corpus-stats<br/>GitHub Releases]
        training[training-corpus/<br/>must/should/may.txt]
        unidic[UniDic]
        sudachi[SudachiDict]
        skk_base[dict/SKK-JISYO.akaza]
    end

    corpus_stats --> |unigram/bigram/skip-bigram<br/>wordcnt trie| learn_corpus[akaza-data learn-corpus]
    training --> learn_corpus

    learn_corpus --> unigram_model[unigram.model]
    learn_corpus --> bigram_model[bigram.model]
    learn_corpus --> skip_bigram_model[skip_bigram.model]

    corpus_stats --> |char-ngram.arpa| make_char_ngram[akaza-data make-char-ngram]
    make_char_ngram --> char_ngram_model[char_ngram.model]
    training --> make_corpus_pairs[akaza-data make-corpus-pairs]
    make_corpus_pairs --> corpus_pairs_model[corpus_pairs.model]

    corpus_stats --> |vocab| make_dict[akaza-data make-dict]
    training --> make_dict
    unidic --> make_dict
    sudachi --> make_dict
    skk_base --> make_dict
    make_dict --> system_dict[SKK-JISYO.akaza<br/>システム辞書]
```

### UniDic からのカタカナ語抽出

システム辞書の構築時に、[UniDic](https://clrd.ninjal.ac.jp/unidic/) CSJ（話し言葉コーパス版）の語彙データ (`lex_3_1.csv`) からカタカナ語を抽出してシステム辞書に追加している。

IPAdic はコーパス（Wikipedia・青空文庫）のトーカナイズに使用する辞書であり、語彙のカバー範囲が限定的である。UniDic は国立国語研究所が整備した大規模な辞書で、IPAdic に含まれないカタカナ外来語（例: アグリゲーション、インフラストラクチャー等）を豊富に収録している。これらの語彙をシステム辞書に取り込むことで、カタカナ語の変換カバレッジを補強している。

抽出条件: 表層形が全てカタカナで構成されるエントリのみを対象とし、読み（ひらがな）→ 表層形（カタカナ）の辞書エントリとして登録する。

### 成果物

| ファイル | 内容 |
|---|---|
| `unigram.model` | 単語出現コスト (MARISA Trie) |
| `bigram.model` | 単語間遷移コスト (n-gram テーブル) |
| `skip_bigram.model` | 1語スキップ遷移コスト (n-gram テーブル) |
| `char_ngram.model` | 文字 4-gram の確率。変換候補の選び直しに使う |
| `corpus_pairs.model` | 学習コーパスにある単語の並びの一覧 (テキスト)。変換候補の選び直しに使う |
| `SKK-JISYO.akaza` | システム辞書 (SKK-JISYO.L に含まれない語彙) |

## 3. ユーザー言語モデル

Akaza はユーザーごとに学習が可能なように設計されている。
学習データは、変換履歴をそのまま読めないように、暗号化したバイナリ形式で保存される。
詳細は[ユーザーデータ](user-data.md)と[ユーザーデータの保護](data-protection.md)を参照。
