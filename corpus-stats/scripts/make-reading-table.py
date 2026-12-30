#!/usr/bin/env python3
"""ipadic の CSV から、複数の読みがある語の読みの割合の表 (reading-table.tsv) を作る。

Usage: make-reading-table.py MECAB_IPADIC_DIR > reading-table.tsv

MECAB_IPADIC_DIR は https://github.com/taku910/mecab の mecab-ipadic/ (mecab-ipadic-2.7.0-20070801)。

分かち書きは、同じ表記・同じ品詞に複数の読みがあっても、コストが一番低い読みしか出さない。
MeCab のコストは -800 * log(確率) にあたるので、exp(-コスト / 800) の比を読みの割合にする。
"""
import collections
import csv
import glob
import math
import sys

COST_FACTOR = 800  # mecab-ipadic の dicrc の cost-factor

# 接尾辞と接頭辞の読みは前後の語で決まるので分けない (政治家/せいじか、漫画家/まんがか)。
# 固有名詞は、読みが違えば別のものを指すことが多いので分けない。
SKIP_POS = ("接尾", "固有名詞", "数")


def hiragana(s):
    return "".join(chr(ord(c) - 0x60) if "ァ" <= c <= "ヶ" else c for c in s)


entries = collections.defaultdict(dict)
for path in sorted(glob.glob(sys.argv[1] + "/*.csv")):
    with open(path, encoding="euc-jp") as f:
        for r in csv.reader(f):
            surface, cost, pos, yomi = r[0], int(r[3]), r[4:10], hiragana(r[11])
            if pos[0] in ("接頭詞", "記号"):
                continue
            if pos[1] in SKIP_POS and not surface.startswith("日本"):
                continue
            g = entries[surface, ",".join(pos)]
            g[yomi] = min(cost, g.get(yomi, cost))

print("# scripts/make-reading-table.py で作ったファイル。直接書き換えない。")
print("# mecab-ipadic-2.7.0-20070801 (Copyright 2000-2003 Nara Institute of Science and Technology)")
print("# から作った。ライセンスは https://github.com/taku910/mecab/blob/master/mecab-ipadic/COPYING")
print("# 表記\t品詞\t読み\t割合")
for (surface, pos), g in sorted(entries.items()):
    best = min(g, key=g.get)
    share = {y: math.exp((g[best] - c) / COST_FACTOR) for y, c in g.items()}
    # 「日本」は「にっぽん」に大きく偏ったコストが付いているが、「にほん」も普通に使う。
    # 割合の根拠になるデータがないので半々にする
    if surface.startswith("日本") and best.startswith("にっぽん"):
        share = {best: 0.5, "にほん" + best[4:]: 0.5}
    if len(share) < 2:
        continue
    total = sum(share.values())
    for y, s in sorted(share.items(), key=lambda x: (-x[1], x[0])):
        if s / total >= 0.0001:
            print(f"{surface}\t{pos}\t{y}\t{s / total:.4f}")
