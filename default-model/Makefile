PREFIX ?= /usr
DATADIR ?= $(PREFIX)/share
DESTDIR ?=
MODELDIR ?= $(DESTDIR)$(DATADIR)/akaza/model/default/

CORPUS_STATS_VERSION ?= v2026.1231.0

# 取得するファイルの版を変えるときは、SHA256 も一緒に変える。
SUDACHI_VERSION = 20260116
SUDACHI_SHA256_small = 0ad4a03a55ae1f71cd86be615c38b93a649ee7f9a089a1ac9049ea1829586c6d
SUDACHI_SHA256_core = e74b86d76fd07bfb162aee45f52c57958a4abc1f627ec0013327a64202362499
SUDACHI_SHA256_notcore = 8a1ca143a0e44b800c4ab0fbdaf646a1e02971108d64f9a9c9183b5602bb7f84
VIBRATO_IPADIC_SHA256 = 4764f983b7c3a9e1cb6a5ee945e00558efd812980e0dad61224f63ee3b0475d9

# AJIMEE-Bench と SKK-JISYO.L は、値を比べられるようにコミットを固定する。
# 更新するときは SHA256 も一緒に変える。
AJIMEE_BENCH_COMMIT = 401666cd56d1a570c2021798b64b6da4396bfd45
AJIMEE_BENCH_SHA256 = e9eb668fd6aa14b1e26436f429b5550108af0a1dfd443b8cea0bcb3ab3028fca
SKK_DICT_COMMIT = 0a164e6b990c5eb5b59eb7d8789f08865dc2f644
SKK_JISYO_L_SHA256 = c791f578d1b4040fce282db29bc22b2cc7ea46f83e269fab2e0fa779e2967e40

# ローカルビルドの akaza-data を優先的に使う
export PATH := $(CURDIR)/../target/release:$(PATH)

all: data/bigram.model \
	 data/skip_bigram.model \
	 data/char_ngram.model \
	 data/corpus_pairs.model \
	 data/SKK-JISYO.akaza

# -------------------------------------------------------------------------
# corpus-stats tarball ダウンロード
# -------------------------------------------------------------------------

work/corpus-stats/_SUCCESS:
	mkdir -p work/
	gh release download $(CORPUS_STATS_VERSION) \
		--repo akaza-im/akaza-corpus-stats \
		--pattern 'akaza-corpus-stats-full.tar.gz' \
		--output work/akaza-corpus-stats.tar.gz
	# 作った時刻を展開した時刻にする。元の時刻のままだと、版を変えても古い成果物が残ることがある
	tar xzmf work/akaza-corpus-stats.tar.gz -C work/
	rm work/akaza-corpus-stats.tar.gz
	mkdir -p work/corpus-stats && touch work/corpus-stats/_SUCCESS

# -------------------------------------------------------------------------
#  Unidic の処理
# -------------------------------------------------------------------------

work/unidic/unidic.zip:
	mkdir -p work/unidic/
	gh release download unidic-mirror \
		--repo akaza-im/akaza \
		--pattern 'unidic-csj-3.1.1.zip' \
		--output work/unidic/unidic.zip

work/unidic/lex_3_1.csv: work/unidic/unidic.zip
	unzip -D -o -j work/unidic/unidic.zip -d work/unidic/
	touch work/unidic/lex_3_1.csv

# -------------------------------------------------------------------------
#  Vibrato (ipadic) 辞書ダウンロード — tokenize-line.sh と evaluate-ajimee で使用
# -------------------------------------------------------------------------

work/vibrato/ipadic-mecab-2_7_0.tar.xz:
	mkdir -p work/vibrato/
	wget --show-progress -O $@.tmp \
		https://github.com/daac-tools/vibrato/releases/download/v0.5.0/ipadic-mecab-2_7_0.tar.xz
	echo "$(VIBRATO_IPADIC_SHA256)  $@.tmp" | sha256sum -c -
	mv $@.tmp $@

work/vibrato/ipadic-mecab-2_7_0/system.dic: work/vibrato/ipadic-mecab-2_7_0.tar.xz
	mkdir -p work/vibrato/
	tar -xmJf work/vibrato/ipadic-mecab-2_7_0.tar.xz -C work/vibrato/
	zstd -d work/vibrato/ipadic-mecab-2_7_0/system.dic.zst -o work/vibrato/ipadic-mecab-2_7_0/system.dic

# -------------------------------------------------------------------------

# 統計的仮名かな漢字変換のためのモデル作成処理

data/bigram.model: work/corpus-stats/_SUCCESS training-corpus/must.txt training-corpus/should.txt training-corpus/may.txt data/SKK-JISYO.akaza
	mkdir -p data
	akaza-data learn-corpus \
		--delta=2000 \
		--may-epochs=10 \
		--should-epochs=100 \
		--must-epochs=10000 \
		training-corpus/may.txt \
		training-corpus/should.txt \
		training-corpus/must.txt \
		work/stats-vibrato-unigram.wordcnt.trie work/stats-vibrato-bigram.wordcnt.trie \
		data/unigram.model data/bigram.model \
		--src-skip-bigram=work/stats-vibrato-skip-bigram.wordcnt.trie \
		--dst-skip-bigram=data/skip_bigram.model \
		-v

data/unigram.model: data/bigram.model

data/skip_bigram.model: data/bigram.model

# -------------------------------------------------------------------------
#  Sudachi 辞書ダウンロード（固有名詞の取り込み用）
# -------------------------------------------------------------------------

work/sudachi/%_lex.csv: | work/sudachi
	wget -O work/sudachi/$*_lex.zip \
		https://sudachi.s3.ap-northeast-1.amazonaws.com/sudachidict-raw/$(SUDACHI_VERSION)/$*_lex.zip
	echo "$(SUDACHI_SHA256_$*)  work/sudachi/$*_lex.zip" | sha256sum -c -
	unzip -o work/sudachi/$*_lex.zip -d work/sudachi/
	rm work/sudachi/$*_lex.zip

work/sudachi:
	mkdir -p work/sudachi

# -------------------------------------------------------------------------

# システム辞書の構築。dict/SKK-JISYO.akaza、コーパスに書かれている語彙および work/vibrato-ipadic.vocab にある語彙。
# から、SKK-JISYO.L に含まれる語彙を除いたものが登録されている。

data/SKK-JISYO.akaza: work/corpus-stats/_SUCCESS dict/SKK-JISYO.akaza training-corpus/must.txt training-corpus/should.txt training-corpus/may.txt work/unidic/lex_3_1.csv work/sudachi/small_lex.csv work/sudachi/core_lex.csv work/sudachi/notcore_lex.csv
	mkdir -p data
	akaza-data make-dict \
		--corpus training-corpus/must.txt \
		--corpus training-corpus/should.txt \
		--corpus training-corpus/may.txt \
		--unidic work/unidic/lex_3_1.csv \
		--vocab work/vibrato-ipadic.vocab \
		--sudachi-lex work/sudachi/small_lex.csv \
		--sudachi-lex work/sudachi/core_lex.csv \
		--sudachi-lex work/sudachi/notcore_lex.csv \
		data/SKK-JISYO.akaza \
		-vvv

# -------------------------------------------------------------------------

# 変換候補の選び直しに使う、文字 n-gram の表。
# 入力は corpus-stats の full 版に入っている。手元で作ったものは CHAR_NGRAM_ARPA で指定できる。
CHAR_NGRAM_ARPA ?= work/char-ngram.arpa

work/char-ngram.arpa: | work/corpus-stats/_SUCCESS
	@test -f $@ || { echo "corpus-stats $(CORPUS_STATS_VERSION) に char-ngram.arpa がありません"; exit 1; }

data/char_ngram.model: $(CHAR_NGRAM_ARPA)
	mkdir -p data
	akaza-data make-char-ngram $(CHAR_NGRAM_ARPA) $@.tmp
	mv $@.tmp $@

# 学習コーパスで隣り合う 2 語の一覧。例文で直した変換が、選び直しで戻らないようにする。
data/corpus_pairs.model: training-corpus/must.txt training-corpus/should.txt training-corpus/may.txt
	mkdir -p data
	akaza-data make-corpus-pairs \
		--corpus training-corpus/must.txt \
		--corpus training-corpus/should.txt \
		--corpus training-corpus/may.txt \
		$@

# -------------------------------------------------------------------------

# corpus.4.txt は誤変換をおさめたものなので評価用には使わない
evaluate: all work/skk/SKK-JISYO.L
	CORPUS_STATS_VERSION=$(CORPUS_STATS_VERSION) scripts/run-evaluate.sh

# -------------------------------------------------------------------------
#  AJIMEE-Bench による評価
#
#  AJIMEE-Bench のコードと問題データは、ライセンスの都合でリポジトリに入れない。
#  実行時に work/ (git の管理外) へダウンロードする。問題文を含む評価の出力もコミットしない。
# -------------------------------------------------------------------------

work/ajimee-bench/evaluation_items.json:
	mkdir -p work/ajimee-bench
	wget -O $@.tmp https://raw.githubusercontent.com/azooKey/AJIMEE-Bench/$(AJIMEE_BENCH_COMMIT)/JWTD_v2/v1/evaluation_items.json
	echo "$(AJIMEE_BENCH_SHA256)  $@.tmp" | sha256sum -c -
	mv $@.tmp $@

work/skk/SKK-JISYO.L:
	mkdir -p work/skk
	wget -O $@.tmp https://raw.githubusercontent.com/skk-dev/dict/$(SKK_DICT_COMMIT)/SKK-JISYO.L
	echo "$(SKK_JISYO_L_SHA256)  $@.tmp" | sha256sum -c -
	mv $@.tmp $@

evaluate-ajimee: all work/ajimee-bench/evaluation_items.json work/skk/SKK-JISYO.L work/vibrato/ipadic-mecab-2_7_0/system.dic
	akaza-data evaluate-ajimee \
		--vibrato-dict=work/vibrato/ipadic-mecab-2_7_0/system.dic \
		--eucjp-dict=work/skk/SKK-JISYO.L \
		--model-dir=data/ \
		work/ajimee-bench/evaluation_items.json

# -------------------------------------------------------------------------

install:
	install -m 0755 -d $(MODELDIR)
	install -m 0644 data/*.model $(MODELDIR)
	install -m 0644 data/SKK-JISYO.* $(MODELDIR)

# -------------------------------------------------------------------------

.PHONY: all install evaluate evaluate-ajimee
