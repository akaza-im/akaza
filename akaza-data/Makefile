VIBRATO_IPADIC_SHA256 = 4764f983b7c3a9e1cb6a5ee945e00558efd812980e0dad61224f63ee3b0475d9

test-data: work/vibrato/ipadic-mecab-2_7_0/system.dic

work/vibrato/ipadic-mecab-2_7_0.tar.xz:
	mkdir -p work/vibrato/
	wget --no-verbose -O $@.tmp \
		https://github.com/daac-tools/vibrato/releases/download/v0.5.0/ipadic-mecab-2_7_0.tar.xz
	echo "$(VIBRATO_IPADIC_SHA256)  $@.tmp" | sha256sum -c -
	mv $@.tmp $@

work/vibrato/ipadic-mecab-2_7_0/system.dic: work/vibrato/ipadic-mecab-2_7_0.tar.xz
	mkdir -p work/vibrato/
	tar -xmJf work/vibrato/ipadic-mecab-2_7_0.tar.xz -C work/vibrato/
	zstd -d work/vibrato/ipadic-mecab-2_7_0/system.dic.zst -o work/vibrato/ipadic-mecab-2_7_0/system.dic

evaluate:
	cargo run --release -- evaluate \
		 --corpus=../default-model/anthy-corpus/corpus.0.txt \
		 --corpus=../default-model/anthy-corpus/corpus.1.txt \
		 --corpus=../default-model/anthy-corpus/corpus.2.txt \
		 --corpus=../default-model/anthy-corpus/corpus.3.txt \
		 --corpus=../default-model/anthy-corpus/corpus.4.txt \
		 --corpus=../default-model/anthy-corpus/corpus.5.txt \
		 --eucjp-dict=/usr/share/skk/SKK-JISYO.L \
		 -v

.PHONY: test-data evaluate

