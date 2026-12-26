//! 複数の辞書の候補を、読みごとにまとめる。
//!
//! システム辞書は候補が 100 万件を超え、文字列を 1 つずつ `String` にして `HashMap` へ入れると、
//! メモリの確保とハッシュの計算に時間の大半を使う。ここでは文字列をコピーせず、辞書のテキストを
//! 直接参照する。

use std::ops::Range;

use rustc_hash::FxHashMap;

/// 読みごとにまとめた候補。候補が 1 件もない読みは含まない。
pub(crate) struct Candidates<'a> {
    /// 読みと、その候補の `surfaces` 内の範囲
    rows: Vec<(&'a str, Range<usize>)>,
    surfaces: Vec<&'a str>,
}

impl<'a> Candidates<'a> {
    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn yomi(&self, row: usize) -> &'a str {
        self.rows[row].0
    }

    /// 行の候補の番号。番号はすべての行を通した通し番号になっている。
    pub(crate) fn range(&self, row: usize) -> Range<usize> {
        self.rows[row].1.clone()
    }

    pub(crate) fn surfaces(&self, row: usize) -> &[&'a str] {
        &self.surfaces[self.range(row)]
    }
}

#[derive(Default)]
pub(crate) struct CandidatesBuilder<'a> {
    yomi_indexes: FxHashMap<&'a str, u32>,
    yomis: Vec<&'a str>,
    /// 読みの番号と表記を、追加した順に並べたもの
    pairs: Vec<(u32, &'a str)>,
}

impl<'a> CandidatesBuilder<'a> {
    /// 候補を追加する。同じ読みの候補は、先に追加したものほど前に並ぶ。
    pub(crate) fn add(&mut self, yomi: &'a str, surfaces: impl Iterator<Item = &'a str>) {
        if yomi.is_empty() {
            return;
        }
        let index = *self.yomi_indexes.entry(yomi).or_insert_with(|| {
            self.yomis.push(yomi);
            self.yomis.len() as u32 - 1
        });
        self.pairs.extend(surfaces.map(|surface| (index, surface)));
    }

    pub(crate) fn build(self) -> Candidates<'a> {
        // 計数ソートで、追加した順を保ったまま読みごとに集める。starts[i] は読み i の候補の先頭
        let mut starts = vec![0; self.yomis.len() + 1];
        for (index, _) in &self.pairs {
            starts[*index as usize + 1] += 1;
        }
        for i in 1..starts.len() {
            starts[i] += starts[i - 1];
        }
        let mut next = starts.clone();
        let mut grouped = vec![""; self.pairs.len()];
        for (index, surface) in &self.pairs {
            let next = &mut next[*index as usize];
            grouped[*next] = surface;
            *next += 1;
        }

        drop(self.pairs);

        let mut rows = Vec::with_capacity(self.yomis.len());
        let mut surfaces: Vec<&str> = Vec::with_capacity(grouped.len());
        for (yomi, range) in self.yomis.iter().zip(starts.windows(2)) {
            let begin = surfaces.len();
            for surface in &grouped[range[0]..range[1]] {
                if !surfaces[begin..].contains(surface) {
                    surfaces.push(surface);
                }
            }
            if surfaces.len() > begin {
                rows.push((*yomi, begin..surfaces.len()));
            }
        }
        Candidates { rows, surfaces }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_by_yomi() {
        let mut builder = CandidatesBuilder::default();
        builder.add("ご", ["語", "後"].into_iter());
        builder.add("お", ["緒"].into_iter());
        builder.add("ない", [].into_iter());
        builder.add("", ["空"].into_iter());
        builder.add("ご", ["碁", "語", "五", "碁"].into_iter());
        let candidates = builder.build();

        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates.yomi(0), "ご");
        assert_eq!(candidates.surfaces(0), ["語", "後", "碁", "五"]);
        assert_eq!(candidates.range(0), 0..4);
        assert_eq!(candidates.yomi(1), "お");
        assert_eq!(candidates.surfaces(1), ["緒"]);
        assert_eq!(candidates.range(1), 4..5);
    }
}
