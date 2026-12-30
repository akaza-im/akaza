CIRRUS_DATE ?= 20251229
CIRRUS_DUMP = work/jawiki/jawiki-$(CIRRUS_DATE)-cirrussearch-content.json.gz
VIBRATO_IPADIC_SHA256 = 4764f983b7c3a9e1cb6a5ee945e00558efd812980e0dad61224f63ee3b0475d9
TOKENIZER_OPTS ?=
CC100_LIMIT ?= 5000000
CC100_WEIGHT ?= 0.3

# 変数の値が前回と違うときだけ更新する印。その値を使うファイルを作り直すために使う。
work/.param-%: FORCE
	@mkdir -p work
	@echo '$($*)' | cmp -s - $@ || echo '$($*)' > $@

FORCE:

# 文字 n-gram (変換候補の選び直し用)。CC-100 の抽出結果だけから作る。
# 変換エンジンはまだ使っていないので、1 を指定したときだけ full 版に入れる (KenLM のビルドに Boost が要る)
WITH_CHAR_NGRAM ?=
# 先頭から使う文書の数 (0 なら全部)、長さ、長さごとの「この回数以下なら捨てる」
CHAR_NGRAM_DOCUMENTS ?= 1000000
CHAR_NGRAM_ORDER ?= 4
CHAR_NGRAM_PRUNE ?= 0 4 16 32
# 集計に使うメモリの量。結果には影響しない
CHAR_NGRAM_MEMORY ?= 50%
# 版を変えるときは、SHA256 も一緒に変える
KENLM_COMMIT = 38cf695980384b4981b6db552cbd616d79a75855
KENLM_SHA256 = 07c26a92ca9fb3c00b900247fa0fa2ffacff7f758d2d71797a1bc113165d7a57
CHAR_NGRAM_BUILD_INFO = CHAR_NGRAM_DOCUMENTS=$(CHAR_NGRAM_DOCUMENTS) CHAR_NGRAM_ORDER=$(CHAR_NGRAM_ORDER) \
	CHAR_NGRAM_PRUNE='$(CHAR_NGRAM_PRUNE)' CHAR_NGRAM_KENLM_COMMIT=$(KENLM_COMMIT)

# ローカルビルドの akaza-data を優先的に使う
export PATH := $(CURDIR)/../target/release:$(PATH)

all: work/stats-vibrato-bigram.wordcnt.trie work/stats-vibrato-skip-bigram.wordcnt.trie work/vibrato-ipadic.vocab

all-full: work/stats-vibrato-bigram-full.wordcnt.trie work/stats-vibrato-skip-bigram-full.wordcnt.trie work/vibrato-ipadic-full.vocab $(if $(filter 1,$(WITH_CHAR_NGRAM)),work/char-ngram.arpa)

# =========================================================================
#  dist: 配布用 tarball の作成 (jawiki + 青空文庫のみ)
# =========================================================================

dist: all $(CIRRUS_DUMP).sha256
	mkdir -p dist/
	cp work/stats-vibrato-unigram.wordcnt.trie dist/
	cp work/stats-vibrato-bigram.wordcnt.trie dist/
	cp work/stats-vibrato-skip-bigram.wordcnt.trie dist/
	cp work/vibrato-ipadic.vocab dist/
	cp NOTICE dist/
	scripts/build-info.sh CIRRUS_DATE=$(CIRRUS_DATE) CIRRUS_SHA256=$$(cat $(CIRRUS_DUMP).sha256) \
		VIBRATO_IPADIC_SHA256=$(VIBRATO_IPADIC_SHA256) > dist/BUILD_INFO

# =========================================================================
#  dist-full: CC-100 込みの配布用 tarball の作成
# =========================================================================

dist-full: all-full $(CIRRUS_DUMP).sha256 work/cc100/ja.txt.xz.sha256
	mkdir -p dist-full/
	cp work/stats-vibrato-unigram-full.wordcnt.trie dist-full/stats-vibrato-unigram.wordcnt.trie
	cp work/stats-vibrato-bigram-full.wordcnt.trie dist-full/stats-vibrato-bigram.wordcnt.trie
	cp work/stats-vibrato-skip-bigram-full.wordcnt.trie dist-full/stats-vibrato-skip-bigram.wordcnt.trie
	cp work/vibrato-ipadic-full.vocab dist-full/vibrato-ipadic.vocab
	$(if $(filter 1,$(WITH_CHAR_NGRAM)),cp work/char-ngram.arpa dist-full/,rm -f dist-full/char-ngram.arpa)
	cp NOTICE dist-full/
	scripts/build-info.sh CIRRUS_DATE=$(CIRRUS_DATE) CIRRUS_SHA256=$$(cat $(CIRRUS_DUMP).sha256) \
		CC100_SHA256=$$(cat work/cc100/ja.txt.xz.sha256) CC100_LIMIT=$(CC100_LIMIT) CC100_WEIGHT=$(CC100_WEIGHT) \
		$(if $(filter 1,$(WITH_CHAR_NGRAM)),$(CHAR_NGRAM_BUILD_INFO)) \
		VIBRATO_IPADIC_SHA256=$(VIBRATO_IPADIC_SHA256) > dist-full/BUILD_INFO

# =========================================================================
#  release: CalVer タグ作成 + GitHub Release にアップロード
# =========================================================================

release: dist dist-full
	@VER_PREFIX="v$$(date +%Y.%m%d)"; \
	GIT_PREFIX="corpus-stats/$${VER_PREFIX}"; \
	EXISTING=$$(git tag -l "$${GIT_PREFIX}.*" | sort -t. -k4 -n | tail -1); \
	if [ -z "$$EXISTING" ]; then \
		PATCH=0; \
	else \
		PATCH=$$(( $$(echo "$$EXISTING" | rev | cut -d. -f1 | rev) + 1 )); \
	fi; \
	GIT_TAG="$${GIT_PREFIX}.$${PATCH}"; \
	RELEASE_TAG="$${VER_PREFIX}.$${PATCH}"; \
	echo "Creating git tag $$GIT_TAG, release $$RELEASE_TAG ..."; \
	tar czvf akaza-corpus-stats.tar.gz -C dist . && \
	tar czvf akaza-corpus-stats-full.tar.gz -C dist-full . && \
	git tag "$$GIT_TAG" && \
	git push origin "$$GIT_TAG" && \
	gh release create "$$RELEASE_TAG" akaza-corpus-stats.tar.gz akaza-corpus-stats-full.tar.gz \
		--repo akaza-im/akaza-corpus-stats --title "$$RELEASE_TAG" --generate-notes && \
	rm -f akaza-corpus-stats.tar.gz akaza-corpus-stats-full.tar.gz && \
	echo "Released $$RELEASE_TAG (git tag: $$GIT_TAG)"

# =========================================================================
#  Wikipedia (CirrusSearch ダンプ)
# =========================================================================

$(CIRRUS_DUMP):
	mkdir -p work/jawiki/
	wget --show-progress -O $@.tmp \
		https://dumps.wikimedia.org/other/cirrussearch/$(CIRRUS_DATE)/jawiki-$(CIRRUS_DATE)-cirrussearch-content.json.gz
	mv $@.tmp $@

work/jawiki/extracted/_SUCCESS: $(CIRRUS_DUMP)
	python3 scripts/extract-cirrus.py $(CIRRUS_DUMP) work/jawiki/extracted/
	touch work/jawiki/extracted/_SUCCESS

# =========================================================================
#  CC-100 Japanese
# =========================================================================

work/cc100/ja.txt.xz:
	mkdir -p work/cc100/
	wget --show-progress -O $@.tmp \
		https://data.statmt.org/cc-100/ja.txt.xz
	mv $@.tmp $@

work/cc100/extracted/_SUCCESS: work/cc100/ja.txt.xz work/.param-CC100_LIMIT
	python3 scripts/extract-cc100.py --limit=$(CC100_LIMIT) \
		work/cc100/ja.txt.xz work/cc100/extracted/
	touch work/cc100/extracted/_SUCCESS

# 取得したファイルのハッシュ。どのデータから作ったかを BUILD_INFO に残すために使う
%.sha256: %
	sha256sum $< | cut -d' ' -f1 > $@.tmp
	mv $@.tmp $@

# =========================================================================
#  Vibrato 辞書
# =========================================================================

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

# =========================================================================
#  トーカナイズ
# =========================================================================

work/jawiki/vibrato-ipadic/_SUCCESS: mecab-user-dict.csv reading-table.tsv work/jawiki/extracted/_SUCCESS work/vibrato/ipadic-mecab-2_7_0/system.dic
	akaza-data tokenize \
		--reader=jawiki \
		--user-dict=mecab-user-dict.csv \
		--reading-table=reading-table.tsv \
		--system-dict=work/vibrato/ipadic-mecab-2_7_0/system.dic \
		$(TOKENIZER_OPTS) \
		work/jawiki/extracted \
		work/jawiki/vibrato-ipadic/ \
		-vvv

work/aozora_bunko/vibrato-ipadic/_SUCCESS: mecab-user-dict.csv reading-table.tsv work/vibrato/ipadic-mecab-2_7_0/system.dic
	akaza-data tokenize \
		--reader=aozora_bunko \
		--user-dict=mecab-user-dict.csv \
		--reading-table=reading-table.tsv \
		--system-dict=work/vibrato/ipadic-mecab-2_7_0/system.dic \
		aozorabunko_text/cards/ \
		work/aozora_bunko/vibrato-ipadic/ -vv

work/cc100/vibrato-ipadic/_SUCCESS: mecab-user-dict.csv reading-table.tsv work/cc100/extracted/_SUCCESS work/vibrato/ipadic-mecab-2_7_0/system.dic
	akaza-data tokenize \
		--reader=jawiki \
		--user-dict=mecab-user-dict.csv \
		--reading-table=reading-table.tsv \
		--system-dict=work/vibrato/ipadic-mecab-2_7_0/system.dic \
		$(TOKENIZER_OPTS) \
		work/cc100/extracted \
		work/cc100/vibrato-ipadic/ \
		-vvv

# =========================================================================
#  統計データ生成 (jawiki + 青空文庫のみ)
# =========================================================================

work/vibrato-ipadic.wfreq: work/jawiki/vibrato-ipadic/_SUCCESS work/aozora_bunko/vibrato-ipadic/_SUCCESS
	akaza-data wfreq \
		--src-dir=work/jawiki/vibrato-ipadic/ \
		--src-dir=work/aozora_bunko/vibrato-ipadic/ \
		work/vibrato-ipadic.wfreq -vvv

work/vibrato-ipadic.vocab: work/vibrato-ipadic.wfreq
	akaza-data vocab --threshold 16 work/vibrato-ipadic.wfreq work/vibrato-ipadic.vocab -vvv

work/stats-vibrato-unigram.wordcnt.trie: work/vibrato-ipadic.wfreq
	akaza-data wordcnt-unigram \
		work/vibrato-ipadic.wfreq \
		work/stats-vibrato-unigram.wordcnt.trie -vvv

work/stats-vibrato-bigram.wordcnt.trie: work/stats-vibrato-unigram.wordcnt.trie work/jawiki/vibrato-ipadic/_SUCCESS work/aozora_bunko/vibrato-ipadic/_SUCCESS
	mkdir -p work/dump/
	akaza-data wordcnt-bigram --threshold=3 \
		--corpus-dirs work/jawiki/vibrato-ipadic/ \
		--corpus-dirs work/aozora_bunko/vibrato-ipadic/ \
		work/stats-vibrato-unigram.wordcnt.trie work/stats-vibrato-bigram.wordcnt.trie -vvv

work/stats-vibrato-skip-bigram.wordcnt.trie: work/stats-vibrato-unigram.wordcnt.trie work/jawiki/vibrato-ipadic/_SUCCESS work/aozora_bunko/vibrato-ipadic/_SUCCESS
	akaza-data wordcnt-skip-bigram --threshold=3 \
		--corpus-dirs work/jawiki/vibrato-ipadic/ \
		--corpus-dirs work/aozora_bunko/vibrato-ipadic/ \
		work/stats-vibrato-unigram.wordcnt.trie work/stats-vibrato-skip-bigram.wordcnt.trie -vvv

# =========================================================================
#  統計データ生成 -full (jawiki + 青空文庫 + CC-100)
# =========================================================================

work/vibrato-ipadic-full.wfreq: work/jawiki/vibrato-ipadic/_SUCCESS work/aozora_bunko/vibrato-ipadic/_SUCCESS work/cc100/vibrato-ipadic/_SUCCESS work/.param-CC100_WEIGHT
	akaza-data wfreq \
		--src-dir=work/jawiki/vibrato-ipadic/ \
		--src-dir=work/aozora_bunko/vibrato-ipadic/ \
		--src-dir=work/cc100/vibrato-ipadic/:$(CC100_WEIGHT) \
		work/vibrato-ipadic-full.wfreq -vvv

work/vibrato-ipadic-full.vocab: work/vibrato-ipadic-full.wfreq
	akaza-data vocab --threshold 16 work/vibrato-ipadic-full.wfreq work/vibrato-ipadic-full.vocab -vvv

work/stats-vibrato-unigram-full.wordcnt.trie: work/vibrato-ipadic-full.wfreq
	akaza-data wordcnt-unigram \
		work/vibrato-ipadic-full.wfreq \
		work/stats-vibrato-unigram-full.wordcnt.trie -vvv

work/stats-vibrato-bigram-full.wordcnt.trie: work/stats-vibrato-unigram-full.wordcnt.trie work/jawiki/vibrato-ipadic/_SUCCESS work/aozora_bunko/vibrato-ipadic/_SUCCESS work/cc100/vibrato-ipadic/_SUCCESS work/.param-CC100_WEIGHT
	mkdir -p work/dump/
	akaza-data wordcnt-bigram --threshold=3 \
		--corpus-dirs work/jawiki/vibrato-ipadic/ \
		--corpus-dirs work/aozora_bunko/vibrato-ipadic/ \
		--corpus-dirs work/cc100/vibrato-ipadic/:$(CC100_WEIGHT) \
		work/stats-vibrato-unigram-full.wordcnt.trie work/stats-vibrato-bigram-full.wordcnt.trie -vvv

work/stats-vibrato-skip-bigram-full.wordcnt.trie: work/stats-vibrato-unigram-full.wordcnt.trie work/jawiki/vibrato-ipadic/_SUCCESS work/aozora_bunko/vibrato-ipadic/_SUCCESS work/cc100/vibrato-ipadic/_SUCCESS work/.param-CC100_WEIGHT
	akaza-data wordcnt-skip-bigram --threshold=3 \
		--corpus-dirs work/jawiki/vibrato-ipadic/ \
		--corpus-dirs work/aozora_bunko/vibrato-ipadic/ \
		--corpus-dirs work/cc100/vibrato-ipadic/:$(CC100_WEIGHT) \
		work/stats-vibrato-unigram-full.wordcnt.trie work/stats-vibrato-skip-bigram-full.wordcnt.trie -vvv

# =========================================================================
#  文字 n-gram (CC-100)
# =========================================================================

char-ngram: work/char-ngram.arpa

work/kenlm/lmplz:
	mkdir -p work/kenlm/src work/kenlm/build
	wget -O work/kenlm/kenlm.tar.gz https://codeload.github.com/kpu/kenlm/tar.gz/$(KENLM_COMMIT)
	echo "$(KENLM_SHA256)  work/kenlm/kenlm.tar.gz" | sha256sum -c -
	tar -xzf work/kenlm/kenlm.tar.gz -C work/kenlm/src --strip-components=1
	cmake -S work/kenlm/src -B work/kenlm/build -DCMAKE_BUILD_TYPE=Release
	cmake --build work/kenlm/build --target lmplz --parallel
	cp work/kenlm/build/bin/lmplz $@

# 評価データ。学習データに同じ文が入ると精度を高く見誤るので、重なる行を除く
CHAR_NGRAM_AJIMEE = ../default-model/work/ajimee-bench/evaluation_items.json
CHAR_NGRAM_ANTHY = $(wildcard ../default-model/anthy-corpus/corpus.*.txt)
CHAR_NGRAM_TRAINING = $(wildcard ../default-model/training-corpus/*.txt)

$(CHAR_NGRAM_AJIMEE):
	$(MAKE) -C ../default-model work/ajimee-bench/evaluation_items.json

work/char-ngram.txt: work/cc100/extracted/_SUCCESS work/.param-CHAR_NGRAM_DOCUMENTS $(CHAR_NGRAM_AJIMEE) $(CHAR_NGRAM_ANTHY) $(CHAR_NGRAM_TRAINING)
	akaza-data char-ngram-text \
		--max-documents=$(CHAR_NGRAM_DOCUMENTS) \
		$(CHAR_NGRAM_ANTHY:%=--exclude-anthy=%) \
		$(CHAR_NGRAM_TRAINING:%=--exclude-training=%) \
		--exclude-ajimee=$(CHAR_NGRAM_AJIMEE) \
		work/cc100/extracted $@.tmp
	mv $@.tmp $@

work/char-ngram.arpa: work/char-ngram.txt work/kenlm/lmplz work/.param-CHAR_NGRAM_ORDER work/.param-CHAR_NGRAM_PRUNE
	mkdir -p work/char-ngram-tmp
	work/kenlm/lmplz -o $(CHAR_NGRAM_ORDER) --prune $(CHAR_NGRAM_PRUNE) \
		-S $(CHAR_NGRAM_MEMORY) -T work/char-ngram-tmp/ < work/char-ngram.txt > $@.tmp
	mv $@.tmp $@

# =========================================================================

clean:
	rm -rf dist/ dist-full/

# akaza-data が生成したファイル (tokenize 以降) を削除。Wikipedia 抽出結果は残す。
clean-tokenized:
	rm -rf work/jawiki/vibrato-ipadic/ work/aozora_bunko/vibrato-ipadic/ work/cc100/vibrato-ipadic/ \
		work/vibrato-ipadic.wfreq work/vibrato-ipadic.vocab \
		work/vibrato-ipadic-full.wfreq work/vibrato-ipadic-full.vocab \
		work/stats-vibrato-unigram.wordcnt.trie work/stats-vibrato-bigram.wordcnt.trie \
		work/stats-vibrato-skip-bigram.wordcnt.trie \
		work/stats-vibrato-unigram-full.wordcnt.trie work/stats-vibrato-bigram-full.wordcnt.trie \
		work/stats-vibrato-skip-bigram-full.wordcnt.trie \
		work/char-ngram.txt work/char-ngram.arpa \
		dist/ dist-full/

.PHONY: all all-full dist dist-full release char-ngram clean clean-tokenized
