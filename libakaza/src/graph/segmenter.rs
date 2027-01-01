use std::collections::btree_map::{BTreeMap, Iter};
use std::ops::Range;

use rustc_hash::FxHashSet;
use std::sync::{Arc, Mutex};

use log::{debug, info, trace, warn};

use crate::kana_trie::base::KanaTrie;
use crate::numeric_counter::{
    counter_yomi_aliases, is_certain_kana_counter, number_words, parse_approximate_numbers,
    parse_kana_decimals, parse_kana_numeric_prefix_before_counter, parse_numeric_prefix_surface,
};

#[derive(PartialEq, Debug)]
pub struct SegmentationResult {
    base: BTreeMap<usize, Vec<String>>,
}

impl SegmentationResult {
    pub(crate) fn new(base: BTreeMap<usize, Vec<String>>) -> SegmentationResult {
        SegmentationResult { base }
    }

    pub(crate) fn iter(&self) -> Iter<'_, usize, Vec<String>> {
        self.base.iter()
    }

    pub fn dump_dot(&self) -> String {
        let mut buf = String::new();
        buf += "digraph Lattice {\n";
        // start 及び end は、byte 数単位
        for (end_pos, yomis) in self.base.iter() {
            for yomi in yomis {
                buf += &*format!(r#"    {} -> "{}"{}"#, end_pos - yomi.len(), yomi, "\n");
                buf += &*format!(r#"    {} -> "{}"{}"#, yomi, end_pos, "\n");
            }
        }
        buf += &*"}\n".to_string();
        buf
    }
}

pub struct Segmenter {
    tries: Vec<Arc<Mutex<dyn KanaTrie>>>,
}

impl Segmenter {
    pub fn new(tries: Vec<Arc<Mutex<dyn KanaTrie>>>) -> Segmenter {
        info!("Registering tries for Segmenter: {}", tries.len());
        Segmenter { tries }
    }

    /**
     * 「読み」を受け取って Lattice を構築する。
     *
     * force_ranges: 一般的な IME でシフトおしてから→をおして、ユーザーが明示的に範囲選択した場合
     *               の選択範囲。
     */
    // シフトを押して → を押したときのような処理の場合、
    // このメソッドに入ってくる前に別に処理する前提。
    pub fn build(&self, yomi: &str, force_ranges: Option<&[Range<usize>]>) -> SegmentationResult {
        if let Some(force_ranges) = force_ranges
            && !force_ranges.is_empty()
        {
            for force_range in force_ranges {
                if let Some(selected) = yomi.get(force_range.start..force_range.end) {
                    trace!("force_range detected: {}", selected);
                } else {
                    warn!(
                        "Invalid force_range: {:?} for yomi(len={})",
                        force_range,
                        yomi.len()
                    );
                }
            }
        }

        let mut queue: Vec<usize> = Vec::new(); // 検索対象となる開始位置
        queue.push(0);
        let mut seen: FxHashSet<usize> = FxHashSet::default();

        // 終了位置ごとの候補単語リスト
        let mut words_ends_at: BTreeMap<usize, Vec<String>> = BTreeMap::new();

        let mut candidates: FxHashSet<String> = FxHashSet::default();

        'queue_processing: while let Some(start_pos) = queue.pop() {
            if seen.contains(&start_pos) {
                continue;
            } else {
                seen.insert(start_pos);
            }

            // start_pos が force の範囲に入っていたら処理しない。
            if let Some(force_ranges) = force_ranges {
                for force_range in force_ranges {
                    if force_range.start == start_pos {
                        trace!("force_range detected.");
                        let Some(selected) = yomi.get(force_range.start..force_range.end) else {
                            warn!(
                                "Invalid force_range: {:?} for yomi(len={})",
                                force_range,
                                yomi.len()
                            );
                            continue 'queue_processing;
                        };
                        let vec = words_ends_at.entry(force_range.end).or_default();
                        vec.push(selected.to_string());
                        queue.push(start_pos + selected.len());
                        continue 'queue_processing;
                    }
                    if force_range.contains(&start_pos) {
                        continue 'queue_processing;
                    }
                }
            }

            let (head, yomi) = yomi.split_at(start_pos);
            if yomi.is_empty() {
                continue;
            }

            candidates.clear();
            for it in parse_approximate_numbers(head, yomi) {
                candidates.insert(yomi[..it.len].to_string());
            }
            for decimal in parse_kana_decimals(head, yomi) {
                candidates.insert(yomi[..decimal.len].to_string());
            }

            // ASCII/全角数字プレフィックスの検出（明確なので排他的に処理）
            let ascii_numeric_prefix = parse_numeric_prefix_surface(yomi);
            // かな数詞プレフィックスの検出（曖昧性があるので trie 探索と並行）
            let kana_numeric_prefix = if ascii_numeric_prefix.is_none() {
                parse_kana_numeric_prefix_before_counter(yomi)
            } else {
                None
            };

            if let Some(prefix) = ascii_numeric_prefix
                .as_ref()
                .or(kana_numeric_prefix.as_ref())
            {
                // 数字は一つの単語として処理する。
                let s = &yomi[..prefix.consumed_len];
                candidates.insert(s.to_string());

                // 数字の後にかなが続く場合、複合セグメント（例: "90ぎょう"）も追加する。
                // Viterbi が LM スコアに基づいて個別/複合を選択する。
                let after_num = &yomi[s.len()..];
                if !after_num.is_empty() {
                    for trie in &self.tries {
                        let got = trie.lock().unwrap().common_prefix_search(after_num);
                        for kana_word in got {
                            // 「1)」を 1 語にすると、閉じ括弧だけが半角になる
                            if kana_word.starts_with(['(', ')', '[', ']', '{', '}']) {
                                continue;
                            }
                            let compound = format!("{}{}", s, kana_word);
                            candidates.insert(compound);
                        }
                    }
                    if ascii_numeric_prefix.is_some() {
                        for word in number_words(prefix.value) {
                            if after_num.starts_with(word.yomi) {
                                candidates.insert(format!("{s}{}", word.yomi));
                            }
                        }
                    }
                    // 助数詞はコーパス外でも扱いたいので、最小セットを規則で補完する。
                    // かな数詞パスの場合は完全一致のみ（starts_with だと「じょう」→「じ」誤爆）。
                    let require_exact = kana_numeric_prefix.is_some();
                    for counter_yomi in counter_yomi_aliases() {
                        // 「3か月ごろ」「3か月ごとの」を「3か月後」にしない
                        if *counter_yomi == "かげつご"
                            && after_num
                                .strip_prefix(counter_yomi)
                                .is_some_and(|it| it.starts_with(['ろ', 'と']))
                        {
                            continue;
                        }
                        if require_exact {
                            if after_num == *counter_yomi
                                || is_certain_kana_counter(s, after_num, counter_yomi)
                            {
                                candidates.insert(format!("{s}{counter_yomi}"));
                            }
                        } else if after_num.starts_with(counter_yomi) {
                            candidates.insert(format!("{s}{counter_yomi}"));
                        }
                    }
                }
            }

            // かな数詞の場合は曖昧性があるため、trie 探索も並行して行い
            // Viterbi に両方の解釈を渡す。
            // ASCII/全角数字の場合は明確なので trie 探索は不要。
            if ascii_numeric_prefix.is_none() {
                for trie in &self.tries {
                    let got = trie.lock().unwrap().common_prefix_search(yomi);
                    debug!("Common prefix search: {:?}", got);
                    'insert: for word in got {
                        let ends_at = start_pos + word.len();

                        // end_pos が force の範囲に入っていたら処理しない。
                        if let Some(force_ranges) = force_ranges {
                            for force_range in force_ranges {
                                // force_range は exclusive で、厳しい。
                                if force_range.contains(&ends_at) || force_range.end == ends_at {
                                    trace!("Blocked candidate range: {}, {:?}", word, force_range);
                                    continue 'insert;
                                } else {
                                    trace!("Accepted candidate range: {}, {:?}", word, force_range);
                                }
                            }
                        }

                        candidates.insert(word);
                    }
                }
            }
            if !candidates.is_empty() {
                for candidate in &candidates {
                    let ends_at = start_pos + candidate.len();

                    let vec = words_ends_at.entry(ends_at).or_default();
                    trace!("Add candidate: {}", candidate);
                    vec.push(candidate.clone());

                    queue.push(start_pos + candidate.len());
                }
            } else {
                // 辞書に1文字も候補がない場合は先頭文字を取り出してグラフに入れる
                // ここは改善の余地がありそう。

                trace!("There's no candidates. '{}'", yomi);

                let Some((_, c)) = yomi.char_indices().next() else {
                    warn!("Empty yomi in segmentation at start_pos={}", start_pos);
                    continue;
                };
                let first = &yomi[0..c.len_utf8()];
                let ends_at = start_pos + first.len();

                let vec = words_ends_at.entry(ends_at).or_default();
                vec.push(first.to_string());

                queue.push(start_pos + first.len())
            }
        }

        SegmentationResult {
            base: words_ends_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kana_trie::cedarwood_kana_trie::CedarwoodKanaTrie;

    #[test]
    fn test_simple() {
        let kana_trie = CedarwoodKanaTrie::build(vec![
            "わたし".to_string(),
            "わた".to_string(),
            "し".to_string(),
        ]);

        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("わたし", None);
        assert_eq!(
            graph,
            SegmentationResult::new(BTreeMap::from([
                (6, vec!["わた".to_string()]),
                (9, vec!["わたし".to_string(), "し".to_string()]),
            ]))
        )
    }

    /// 辞書になくても、数のあとの語をつなげる。括弧はつなげない
    #[test]
    fn test_words_after_number() {
        let kana_trie = CedarwoodKanaTrie::build(vec![")".to_string()]);
        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        for (yomi, compound, expected) in [
            ("3かご", "3かご", true),
            ("11かご", "11かご", false),
            ("10つめ", "10つめ", true),
            ("3かげつご", "3かげつご", true),
            ("3)", "3)", false),
        ] {
            let graph = segmenter.build(yomi, None);
            let words = &graph.base[&yomi.len()];
            assert_eq!(words.iter().any(|it| it == compound), expected, "{yomi}");
        }
    }

    #[test]
    fn test_without_kanatrie() {
        let kana_trie = CedarwoodKanaTrie::build(vec![]);

        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("わたし", None);
        assert_eq!(
            graph,
            SegmentationResult::new(BTreeMap::from([
                (3, vec!["わ".to_string()]),
                (6, vec!["た".to_string()]),
                (9, vec!["し".to_string()]),
            ]))
        )
    }

    #[test]
    fn test_number() {
        let kana_trie = CedarwoodKanaTrie::build(vec![]);

        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("365", None);
        assert_eq!(
            graph,
            SegmentationResult::new(BTreeMap::from([(3, vec!["365".to_string()]),]))
        )
    }

    #[test]
    fn test_number_with_kana_suffix() {
        let kana_trie = CedarwoodKanaTrie::build(vec!["ぎょう".to_string(), "ぎょ".to_string()]);

        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("90ぎょう", None);
        // "90" (数字のみ), "90ぎょ" (複合), "90ぎょう" (複合) が候補に入る
        let ends_at_11 = graph.base.get(&11).unwrap();
        assert!(ends_at_11.contains(&"90ぎょう".to_string()));
        // 数字単体も存在する
        assert!(graph.base.get(&2).unwrap().contains(&"90".to_string()));
    }

    #[test]
    fn test_fullwidth_number_with_kana_suffix() {
        let kana_trie = CedarwoodKanaTrie::build(vec!["しゅうかん".to_string()]);
        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("５１６しゅうかん", None);
        assert!(graph.base.get(&9).unwrap().contains(&"５１６".to_string()));
        assert!(
            graph
                .base
                .get(&24)
                .unwrap()
                .contains(&"５１６しゅうかん".to_string())
        );
    }

    #[test]
    fn test_kana_numeral_with_counter_suffix() {
        let kana_trie = CedarwoodKanaTrie::build(vec![]);
        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("ぜろひき", None);
        assert!(graph.base.get(&6).unwrap().contains(&"ぜろ".to_string()));
        assert!(
            graph
                .base
                .get(&12)
                .unwrap()
                .contains(&"ぜろひき".to_string())
        );
    }

    #[test]
    fn test_kana_numeral_with_fun_counter_suffix() {
        let kana_trie = CedarwoodKanaTrie::build(vec![]);
        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let graph = segmenter.build("じゅっぷん", None);
        assert!(graph.base.get(&9).unwrap().contains(&"じゅっ".to_string()));
        assert!(
            graph
                .base
                .get(&15)
                .unwrap()
                .contains(&"じゅっぷん".to_string())
        );
    }

    #[test]
    fn test_force() -> anyhow::Result<()> {
        // env_logger::Env::default().filter_or(env_logger::DEFAULT_FILTER_ENV, "info");
        // env_logger::builder().is_test(true).try_init()?;

        let kana_trie = CedarwoodKanaTrie::build(Vec::from([
            "わたし".to_string(),
            "わた".to_string(),
            "わ".to_string(),
            "し".to_string(),
        ]));

        let segmenter = Segmenter::new(vec![Arc::new(Mutex::new(kana_trie))]);
        let yomi = "わたし";
        // force_range に "たし" を指定する。
        let (i2, _) = yomi.char_indices().nth(1).unwrap();
        let (i3, c3) = yomi.char_indices().nth(2).unwrap();
        let force_range = i2..(i3 + c3.len_utf8());
        let force_ranges = std::slice::from_ref(&force_range);
        let graph = segmenter.build(yomi, Some(force_ranges));
        assert_eq!(
            graph,
            SegmentationResult::new(BTreeMap::from([
                (3, vec!["わ".to_string()]),
                (9, vec!["たし".to_string()]),
            ]))
        );
        Ok(())
    }
}
