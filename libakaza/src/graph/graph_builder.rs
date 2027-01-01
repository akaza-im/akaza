use std::collections::btree_map::BTreeMap;
use std::rc::Rc;

use rustc_hash::FxHashSet;
use std::sync::{Arc, Mutex};

use crate::graph::candidate::Candidate;
use crate::graph::lattice_graph::LatticeGraph;
use crate::graph::segmenter::SegmentationResult;
use crate::graph::word_node::{BOS_TOKEN_KEY, EOS_TOKEN_KEY, WordNode};
use crate::kana_kanji::base::{KanaKanjiDict, ScoredSurface};
use crate::kansuji::int2kanji;
use crate::katakana::{to_halfwidth, to_katakana};
use crate::left_context::LeftContext;
use crate::lm::base::{SystemBigramLM, SystemUnigramLM};
use crate::lm::word_lookup::{find_word, normalize_surface_for_lm};
use crate::numeric_counter::{
    counter_surfaces_for, normalize_counter_yomi, number_words, parse_approximate_numbers,
    parse_kana_decimals, parse_kana_numeric_prefix_before_counter, parse_numeric_prefix_surface,
    to_fullwidth_digits, to_halfwidth_digits,
};
use crate::user_side_data::user_data::UserData;
use log::trace;

/// 言語モデルにない bigram のコスト。
///
/// ノードコスト (unigram) と合わせて、P(今の語 | 前の語) の代わりに P(今の語) を 10^-3 倍して使う
/// ことになる。`length_weight` が 1.0 のままなら、長い文と短い入力の
/// 両方で釣り合う値である (`docs/src/internals/notes/retune-without-anthy-2026-12.md`)。
const UNKNOWN_BIGRAM_COST: f32 = 3.0;

/// かな数詞の読み（"せんかい" 等）で `<NUM>` 正規化キーの LM スコアを使うときのペナルティ。
///
/// `<NUM>回/<NUM>かい` は全ての数値の出現回数を集約したものなので、
/// 特定の数値（1000回）の確率としては高すぎる。数字で入力された読みは数値表記が
/// 確定しているので問題ないが、かな数詞の読みでは「旋回」「仙台」「選曲」等の
/// 同音語と競合するため、P(数値 | <NUM>) に相当する分だけコストを上乗せする。
/// LM にリテラルのエントリ（"七回/ななかい" 等）がある場合はそちらが使われる。
/// Anthy コーパスを使わずに決め直すと、4 以上で同じ結果になった
/// (`docs/src/internals/notes/retune-without-anthy-2026-12.md`)。
const KANA_NUMERAL_GENERALIZATION_PENALTY: f32 = 6.0;

/// 数字だけの語すべての回数を合わせたときのコスト。
///
/// `<NUM>回/<NUM>かい` のコストは、どの数でもよい「数 + 回」の確率から求めてある。「3回」の確率に
/// するには、数が 3 である確率を掛ける必要がある。「3」のコストからこの値を引くと、そのコストになる。
/// 足さないと、「3」「と」の 2 語より「3都」のほうが、数の分だけ安くなる。
///
/// v2026.1231.0 の `unigram.model` で、数字だけの語 23,843 個の確率を合計した値。
const ANY_NUMBER_COST: f32 = 1.77;

/// 「3ぶんの」を「3分の」より「3文の」にするために、`UNKNOWN_BIGRAM_COST` に加えて足すコスト。
/// これより小さいと、「3文の日本語」が「3分の日本語」になる
const SENTENCE_COUNT_MARGIN: f32 = 1.0;

/// 数字に続く助詞。
///
/// 「54321」「と」の並びは言語モデルにないので、`UNKNOWN_BIGRAM_COST` がかかる。1 語の「54321都」には
/// かからず、その分だけ有利になるので、同じだけ足す。
const PARTICLES_AFTER_NUMBER: [&str; 17] = [
    "と",
    "や",
    "か",
    "は",
    "が",
    "で",
    "も",
    "の",
    "へ",
    "から",
    "まで",
    "より",
    "だけ",
    "ずつ",
    "くらい",
    "ほど",
    "だね",
];

/// 数に続く語がこの文字数以上なら、数の確率の分のコストを足さない。「438回答中」のような長い語は、
/// 読みだけでほぼ決まる
const LONG_WORD_LEN: usize = 4;

pub struct GraphBuilder<U: SystemUnigramLM, B: SystemBigramLM, KD: KanaKanjiDict> {
    system_kana_kanji_dict: KD,
    system_single_term_dict: KD,
    user_data: Arc<Mutex<UserData>>,
    system_unigram_lm: Rc<U>,
    system_bigram_lm: Rc<B>,
    unknown_bigram_cost: f32,
}

impl<U: SystemUnigramLM, B: SystemBigramLM, KD: KanaKanjiDict> GraphBuilder<U, B, KD> {
    pub fn new(
        system_kana_kanji_dict: KD,
        system_single_term_dict: KD,
        user_data: Arc<Mutex<UserData>>,
        system_unigram_lm: Rc<U>,
        system_bigram_lm: Rc<B>,
    ) -> GraphBuilder<U, B, KD> {
        GraphBuilder {
            system_kana_kanji_dict,
            system_single_term_dict,
            user_data,
            system_unigram_lm,
            system_bigram_lm,
            unknown_bigram_cost: UNKNOWN_BIGRAM_COST,
        }
    }

    pub fn with_unknown_bigram_cost(mut self, cost: f32) -> Self {
        self.unknown_bigram_cost = cost;
        self
    }

    /// 「3と」を「3都」にするように、数字のあとの助詞を漢字にした語へ足すコスト。
    ///
    /// 「票」「頭」のような助数詞にも足すと、「37089ひょうが」が「37089」「氷河」になるので、
    /// 助詞と同じ読みのときだけ足す。
    fn particle_penalty(&self, digits: &str, kana: &str, rest: &str) -> f32 {
        let is_particle = PARTICLES_AFTER_NUMBER.contains(&kana)
            // 「256以下」「5に違いない」
            || (kana == "い" && rest.starts_with("か") && !rest.starts_with("から"))
            || (kana == "にち" && rest.starts_with("がいな"));
        let margin = if is_particle {
            UNKNOWN_BIGRAM_COST
        } else if kana == "い" {
            0.0
        } else {
            return 0.0;
        };
        self.number_cost(digits) + margin
    }

    /// 数がその値である確率の分のコスト
    fn number_cost(&self, digits: &str) -> f32 {
        let cost = find_word(&*self.system_unigram_lm, digits, digits)
            .map_or(UNKNOWN_NUMBER_COST, |(_, cost)| cost);
        (cost - ANY_NUMBER_COST).max(0.0)
    }

    /// SKK 辞書に `yomi` の見出しがあっても 1 語にせず、記号で分けて変換するか
    fn is_split_at_symbol(&self, head: &str, yomi: &str, tail: &str) -> bool {
        // 「x=-.5」の「-.」を「…」に、「=|」を「〒」にしない
        if is_split_in_formula(head, yomi, tail) {
            return true;
        }
        // 「x<-1」の「<-」を「←」にしない
        if yomi == "<-" && head.ends_with(is_operand_end) && starts_with_numeric_term(tail) {
            return true;
        }
        // 「x>0かつz<1」の「0かつ」を、助数詞のように 1 語 (「0活」) にしない
        if let Some(digits) = yomi.strip_suffix("かつ")
            && !digits.is_empty()
            && is_number(digits)
            && is_between_formulas(&format!("{head}{digits}"), tail)
        {
            return true;
        }
        // SKK-JISYO.L の「だん> /団/」「>すずき /鈴木/」は、接頭辞と接尾辞の見出し。
        // 打った「>」を消さない
        let has_kana = yomi.contains(|c: char| ('ぁ'..='ん').contains(&c));
        if has_kana && (yomi.starts_with('>') || yomi.ends_with('>')) {
            return true;
        }
        // 「#ばん」は「#」と「ばん」に分ける
        yomi.len() > 1
            && yomi.contains('#')
            && (self.system_kana_kanji_dict.get(yomi)).is_some_and(|surfaces| {
                !surfaces.is_empty() && surfaces.iter().all(|it| is_number_template(yomi, it))
            })
    }

    /// 「4321めーる」を 1 語の「4321メール」にするときに足すコスト。言語モデルにない「数+語」なので、
    /// 辞書の候補と同じように、その数である確率の分を足す
    fn number_word_penalty(&self, yomi: &str) -> f32 {
        let kana = yomi.trim_start_matches(is_ascii_digit);
        let digits = &yomi[..yomi.len() - kana.len()];
        if digits.is_empty() || !(1..LONG_WORD_LEN).contains(&kana.chars().count()) {
            return 0.0;
        }
        self.number_cost(digits)
    }

    pub fn construct(&self, yomi: &str, words_ends_at: &SegmentationResult) -> LatticeGraph<U, B> {
        self.construct_with_context(yomi, words_ends_at, &LeftContext::default())
    }

    /// 文頭 (BOS) の代わりに、直前の単語から始まるラティスを作る。
    pub fn construct_with_context(
        &self,
        yomi: &str,
        words_ends_at: &SegmentationResult,
        context: &LeftContext,
    ) -> LatticeGraph<U, B> {
        // このグラフのインデクスは単語の終了位置。
        let mut graph: BTreeMap<i32, Vec<WordNode>> = BTreeMap::new();

        let mut bos = WordNode::create_bos();
        // 言語モデルの unigram には文頭の回数が入っていない (0 回として扱われる) ので、
        // 文頭からの bigram では P(文頭) で割る代わりに 0 を使う。
        // どの語にも同じ値が加わるだけなので、既知の bigram どうしの比較には影響しない。
        if let Some((word_id, _)) = self.system_unigram_lm.find(BOS_TOKEN_KEY) {
            bos.word_id_and_score = Some((word_id, 0.0));
        }
        let context_node = |word: &Candidate| {
            let find = |surface: &str| {
                let lm = &*self.system_unigram_lm;
                let dict = &self.system_kana_kanji_dict;
                dict.find_score(&word.yomi, surface, lm)
            };
            // 「9月」は、言語モデルには「９月」で入っていることがある
            let word_id_and_score =
                find(&word.surface).or_else(|| find(&to_fullwidth_digits(&word.surface)));
            WordNode::new(0, &word.surface, &word.yomi, word_id_and_score, false)
        };
        let mut bos_for_context = None;
        let start = match context.last() {
            Some(word) => {
                let mut node = context_node(word);
                if node.word_id_and_score.is_none() {
                    // 言語モデルにない単語からは何もわからないので、文頭と同じ扱いにする
                    node.word_id_and_score = bos.word_id_and_score;
                }
                bos_for_context = Some(bos);
                node
            }
            None => bos,
        };
        graph.insert(0, vec![start]);

        let mut eos = WordNode::create_eos(yomi.len() as i32);
        if let Some((word_id, _)) = self.system_unigram_lm.find(EOS_TOKEN_KEY) {
            eos.word_id_and_score = Some((word_id, 0.0));
        }
        graph.insert((yomi.len() + 1) as i32, vec![eos]);

        let mut key_buf = String::new();
        let mut seen: FxHashSet<String> = FxHashSet::default();

        for (end_pos, segmented_yomis) in words_ends_at.iter() {
            for segmented_yomi in segmented_yomis {
                let vec = graph.entry(*end_pos as i32).or_default();
                let first_node = vec.len();

                seen.clear();

                let start = end_pos - segmented_yomi.len();
                let is_split =
                    self.is_split_at_symbol(&yomi[..start], segmented_yomi, &yomi[*end_pos..]);

                // TODO このへんコピペすぎるので整理必要。
                // システム辞書にある候補を元に候補をリストアップする
                for ScoredSurface {
                    surface,
                    word_id_and_score,
                } in with_halfwidth_digits(
                    segmented_yomi,
                    self.system_kana_kanji_dict
                        .get_scored(segmented_yomi, &*self.system_unigram_lm),
                    self.system_unigram_lm.get_cost(1),
                ) {
                    if is_number_template(segmented_yomi, &surface) {
                        continue;
                    }
                    let mut node = WordNode::new(
                        (end_pos - segmented_yomi.len()) as i32,
                        &surface,
                        segmented_yomi,
                        word_id_and_score,
                        false,
                    );
                    if is_fullwidth_of_kana(segmented_yomi, &surface) {
                        node.penalty = FULLWIDTH_PENALTY;
                    }
                    trace!("WordIDScore: {:?}", node.word_id_and_score);
                    vec.push(node);
                    seen.insert(surface);
                }
                if let Some(surfaces) = self.user_data.lock().unwrap().dict.get(segmented_yomi) {
                    for surface in surfaces {
                        if seen.contains(surface) {
                            continue;
                        }
                        let word_id_and_score = self.system_kana_kanji_dict.find_score(
                            segmented_yomi,
                            surface,
                            &*self.system_unigram_lm,
                        );
                        let node = WordNode::new(
                            (end_pos - segmented_yomi.len()) as i32,
                            surface,
                            segmented_yomi,
                            word_id_and_score,
                            false,
                        );
                        trace!("WordIDScore: {:?}", node.word_id_and_score);
                        vec.push(node);
                        seen.insert(surface.to_string());
                    }
                }
                // 数字だけの読みで、辞書の先頭の候補も数字かどうか。ユーザー辞書の「110 /警察/」のように、
                // 数字以外が先頭にあれば、打った数字より優先したままにする
                let is_plain_number = is_number(segmented_yomi)
                    && vec[first_node..]
                        .first()
                        .is_none_or(|node| node.surface().chars().all(is_numeral));
                // ひらがな候補をリストアップする
                let katakana = to_katakana(segmented_yomi);
                let half_katakana = to_halfwidth(&katakana);
                for (i, surface) in [segmented_yomi, katakana.as_str(), half_katakana.as_str()]
                    .into_iter()
                    .enumerate()
                {
                    // 記号などはカタカナにしても変わらないので、同じ候補を重ねない。
                    if seen.contains(surface) || (i > 0 && surface == segmented_yomi) {
                        continue;
                    }
                    // かぎ括弧は、入力した記号そのものの頻度を言語モデルから引く。
                    // SKK-JISYO.L の「「」の項には『』などの別の括弧しかなく、
                    // 未知語扱いのままだと必ずそちらに負けてしまう。
                    // 数字も同じ。未知語扱いのままだと高くつくので、「9にいく」が「9新く」になる。
                    let word_id_and_score = if is_corner_bracket(surface) || is_plain_number {
                        find_word(&*self.system_unigram_lm, surface, segmented_yomi)
                    } else {
                        None
                    };
                    // ひらがなそのものと、カタカナ表現もエントリーとして登録しておく。
                    let mut node = WordNode::new(
                        (end_pos - segmented_yomi.len()) as i32,
                        surface,
                        segmented_yomi,
                        word_id_and_score,
                        true,
                    );
                    if is_plain_number {
                        // 「99999は」が「99999派」にならないように、未知語ほど高くしない
                        node.unknown_cost = Some(UNKNOWN_NUMBER_COST);
                    }
                    if i > 0 {
                        node.penalty = self.number_word_penalty(segmented_yomi);
                    }
                    vec.push(node);
                }

                // 「にさんにち」を「二、三日」にする
                let start = end_pos - segmented_yomi.len();
                for number in parse_approximate_numbers(&yomi[..start], &yomi[start..]) {
                    if number.len != segmented_yomi.len() {
                        continue;
                    }
                    let lowest = (number.lm_keys.iter())
                        .filter_map(|key| self.system_unigram_lm.find(key))
                        .min_by(|a, b| a.1.total_cmp(&b.1));
                    for surface in number.surfaces {
                        if seen.insert(surface.clone()) {
                            let mut node = WordNode::new(
                                start as i32,
                                &surface,
                                segmented_yomi,
                                lowest,
                                false,
                            );
                            // おおよその数は、ふつう漢数字で書く (「公用文作成の考え方」)。
                            // 候補の選び直しでも、算用数字にしない
                            if surface.starts_with(is_ascii_digit) {
                                node.penalty = 2.0 * UNKNOWN_BIGRAM_COST;
                            }
                            vec.push(node);
                        }
                    }
                }

                // 「れいてんご」を「0.5」にする
                let decimal = (parse_kana_decimals(&yomi[..start], &yomi[start..]).into_iter())
                    .find(|it| it.len == segmented_yomi.len());
                if let Some(decimal) = decimal {
                    let mut node =
                        WordNode::new(start as i32, &decimal.surface, segmented_yomi, None, true);
                    node.unknown_cost = Some(UNKNOWN_NUMBER_COST);
                    if decimal.may_end_with_particle {
                        // 「0.52」より「0.5に」を優先する
                        node.unknown_cost = Some(UNKNOWN_NUMBER_COST + 2.0 * UNKNOWN_BIGRAM_COST);
                    }
                    vec.insert(first_node, node);
                    seen.insert(decimal.surface);
                }

                // 数字トークン: 数値表記候補（半角/全角/漢数字）を補完する
                if let Some(numeric) = parse_numeric_prefix_surface(segmented_yomi)
                    .or_else(|| parse_kana_numeric_prefix_before_counter(segmented_yomi))
                {
                    let start_pos = (end_pos - segmented_yomi.len()) as i32;
                    if numeric.consumed_len == segmented_yomi.len() {
                        let fullwidth = to_fullwidth_digits(&numeric.ascii_digits);
                        if !seen.contains(&fullwidth) {
                            vec.push(WordNode::new(
                                start_pos,
                                &fullwidth,
                                segmented_yomi,
                                None,
                                true,
                            ));
                            seen.insert(fullwidth);
                        }
                        let kansuji = int2kanji(numeric.value);
                        if !seen.contains(&kansuji) {
                            vec.push(WordNode::new(
                                start_pos,
                                &kansuji,
                                segmented_yomi,
                                None,
                                true,
                            ));
                            seen.insert(kansuji);
                        }
                    }

                    // 数字+かな複合セグメント（例: "90ぎょう", "５１６しゅうかん", "ぜろひき"）
                    if numeric.consumed_len < segmented_yomi.len() {
                        let kana_part = &segmented_yomi[numeric.consumed_len..];
                        // 読みの数値部分がかな数詞（"せん", "なな" 等）か
                        let is_kana_numeral = !segmented_yomi.starts_with(|c: char| {
                            c.is_ascii_digit() || ('０'..='９').contains(&c)
                        });
                        let mut kanjis: Vec<String> = Vec::new();
                        let mut lm_kana_part = kana_part;

                        if let Some(from_dict) = self.system_kana_kanji_dict.get(kana_part) {
                            kanjis.extend(from_dict.iter().cloned());
                        }
                        if let Some(canonical_yomi) = normalize_counter_yomi(kana_part) {
                            lm_kana_part = canonical_yomi;
                            if let Some(counter_surfaces) = counter_surfaces_for(canonical_yomi) {
                                for s in counter_surfaces {
                                    kanjis.push((*s).to_string());
                                }
                            }
                        }

                        let head = &yomi[..start_pos as usize];
                        let rest = &yomi[*end_pos..];
                        let has_day_reading = is_day_reading(head, &numeric.ascii_digits, rest);
                        let is_between_numbers =
                            !has_day_reading && rest.starts_with(is_ascii_digit);
                        let number_word = number_words(numeric.value).find(|it| {
                            !is_kana_numeral
                                && it.yomi == kana_part
                                && (kana_part != "か" || can_be_day(head))
                                && (kana_part != "がい" || is_floor_reading(head, rest))
                        });
                        let by_context = match kana_part {
                            // SKK-JISYO.L には全角の「％」しかない
                            "ぱーせんと" => Some(("%", "<NUM>パーセント/<NUM>ぱーせんと")),
                            _ if is_kana_numeral => None,
                            // 「3割5分」
                            "ぶ" if is_after_counter(head, "わり") => {
                                Some(("分", "<NUM>部/<NUM>ぶ"))
                            }
                            // 言語モデルは「3行」を「3こう」と読んでいる
                            "ぎょう" => Some(("行", "行/ぎょう")),
                            // 「3兆円」「554兆2000億」
                            "ちょう" if is_part_of_large_number(rest) => {
                                Some(("兆", "<NUM>丁/<NUM>ちょう"))
                            }
                            _ => None,
                        };
                        if let Some((surface, _)) = by_context {
                            kanjis.insert(0, surface.to_string());
                        }
                        // 「か」が助詞らしいときは、「日」は候補の後ろに出す
                        let is_unlikely_day = kana_part == "か" && !has_day_reading;
                        if let Some(word) = number_word {
                            let position = if is_unlikely_day { kanjis.len() } else { 0 };
                            kanjis.insert(position, word.surface.to_string());
                        }
                        let normalized_penalty = if is_kana_numeral {
                            KANA_NUMERAL_GENERALIZATION_PENALTY
                        } else {
                            let penalty =
                                self.particle_penalty(&numeric.ascii_digits, kana_part, rest);
                            // 「10か20」
                            if is_between_numbers && kana_part == "か" {
                                penalty + UNKNOWN_BIGRAM_COST
                            } else {
                                penalty
                            }
                        };

                        let day_penalty = self.number_cost(&numeric.ascii_digits);
                        let mut seen_kanji: FxHashSet<String> = FxHashSet::default();
                        for kanji in kanjis {
                            // SKK-JISYO.L の「に」には「2」や「二」もある。「9に」を「92」のような
                            // 別の数にしない。数字で打ったときは、「20にどめ」を「202度目」にもしない
                            if kanji.chars().all(is_single_digit)
                                || (!is_kana_numeral && kanji.starts_with(is_single_digit))
                            {
                                continue;
                            }
                            if !seen_kanji.insert(kanji.clone()) {
                                continue;
                            }
                            let ascii_surface = format!("{}{}", numeric.ascii_digits, kanji);
                            let fullwidth_surface =
                                format!("{}{}", to_fullwidth_digits(&numeric.ascii_digits), kanji);
                            let kansuji_surface = format!("{}{}", int2kanji(numeric.value), kanji);

                            let reading_for_lm =
                                format!("{}{}", numeric.ascii_digits, lm_kana_part);
                            key_buf.clear();
                            key_buf.push_str(&ascii_surface);
                            key_buf.push('/');
                            key_buf.push_str(&reading_for_lm);
                            let direct = self.system_unigram_lm.find(&key_buf);
                            let borrowed =
                                (number_word.map(|it| (it.surface, it.lm_key)).into_iter())
                                    .chain(by_context)
                                    .find(|(surface, _)| *surface == kanji);
                            let normalized = match borrowed {
                                Some((_, key)) => self.system_unigram_lm.find(key),
                                None => normalize_surface_for_lm(&key_buf)
                                    .and_then(|key| self.system_unigram_lm.find(&key)),
                            };
                            // 「24課に」が「24」「蟹」にならないように、「か」と読む助数詞には足さない
                            let normalized_penalty = match kanji.as_str() {
                                "課" | "科"
                                    if !is_kana_numeral
                                        && !is_between_numbers
                                        && !head.ends_with('.') =>
                                {
                                    0.0
                                }
                                "日" if number_word.is_some() && is_unlikely_day => {
                                    day_penalty + 3.0 * UNKNOWN_BIGRAM_COST
                                }
                                "日" if number_word.is_some() => day_penalty,
                                // 「3文の英文」。時間の「3分」は「さんぷん」と読むので、「3ぶんの」は分数か
                                // 文の数のことが多い。10 以上は文の数にしては多いので、変えない
                                "分の"
                                    if !is_kana_numeral
                                        && numeric.value < 10
                                        && !is_followed_by_numerator(rest) =>
                                {
                                    UNKNOWN_BIGRAM_COST + SENTENCE_COUNT_MARGIN
                                }
                                // 「50%」があるので、「５０％」は選びたいときだけ使う
                                "％" => 3.0 * UNKNOWN_BIGRAM_COST,
                                _ if by_context.is_some() && borrowed.is_none() => {
                                    UNKNOWN_BIGRAM_COST
                                }
                                _ => normalized_penalty,
                            };
                            let (word_id_and_score, penalty) = match (direct, normalized) {
                                (Some(d), Some(n)) if d.1 <= n.1 + normalized_penalty => {
                                    (Some(d), 0.0)
                                }
                                (Some(d), None) => (Some(d), 0.0),
                                (_, Some(n)) => (Some(n), normalized_penalty),
                                (None, None)
                                    if is_kana_numeral
                                        || kana_part.chars().count() >= LONG_WORD_LEN
                                        || kanji.starts_with(['万', '億', '兆']) =>
                                {
                                    (None, 0.0)
                                }
                                (None, None) => (
                                    None,
                                    self.number_cost(&numeric.ascii_digits)
                                        .max(normalized_penalty),
                                ),
                            };

                            let mut surfaces =
                                [&ascii_surface, &fullwidth_surface, &kansuji_surface];
                            if segmented_yomi.starts_with(|c| ('０'..='９').contains(&c)) {
                                surfaces.swap(0, 1);
                            }
                            for surface in surfaces {
                                // 「50%」「５０％」のように、数と幅をそろえる
                                let is_fullwidth = *surface == fullwidth_surface;
                                if (kanji == "%" && is_fullwidth)
                                    || (kanji == "％" && (is_kana_numeral || !is_fullwidth))
                                {
                                    continue;
                                }
                                // 「3時」は、「３時」から作った候補より、数から作った候補のほうが
                                // 安いことがある。安いほうを残す
                                let same = (vec[first_node..].iter_mut())
                                    .find(|it| is_kana_numeral && it.surface() == surface);
                                if let (Some(same), Some((_, score))) = (same, word_id_and_score)
                                    && (same.word_id_and_score)
                                        .is_some_and(|(_, it)| score + penalty < it + same.penalty)
                                {
                                    same.word_id_and_score = word_id_and_score;
                                    same.penalty = penalty;
                                }
                                if seen.contains(surface) {
                                    continue;
                                }
                                let mut node = WordNode::new(
                                    start_pos,
                                    surface,
                                    segmented_yomi,
                                    word_id_and_score,
                                    false,
                                );
                                node.penalty = penalty;
                                vec.push(node);
                                seen.insert(surface.to_string());
                            }
                        }
                    }
                }

                // 「1月1日」の「ついたち」。辞書の「朔」や「一日」は、数字の月に続かない
                if segmented_yomi == "ついたち"
                    && is_after_counter(&yomi[..end_pos - segmented_yomi.len()], "がつ")
                {
                    let node = WordNode::new(
                        (end_pos - segmented_yomi.len()) as i32,
                        "1日",
                        segmented_yomi,
                        self.system_unigram_lm.find("<NUM>日/<NUM>にち"),
                        false,
                    );
                    match vec[first_node..]
                        .iter()
                        .position(|it| it.surface() == "1日")
                    {
                        Some(same) => vec[first_node + same] = node,
                        None => vec.push(node),
                    }
                }

                // 「x<-yまたはx>3」の「<-」は、矢印と同じコストで「＜-」を先頭にする。コストを変えると、
                // 打ち間違いの補正が「または」を別の語に直して、矢印のままにすることがある
                if segmented_yomi == "<-"
                    && !is_split
                    && is_in_compound_condition(&yomi[..start], &yomi[*end_pos..])
                    && let Some(arrow) = vec[first_node..].iter().find(|it| it.surface() == "←")
                {
                    let mut node = WordNode::new(
                        start as i32,
                        "＜-",
                        segmented_yomi,
                        arrow.word_id_and_score,
                        false,
                    );
                    node.unknown_cost = arrow.unknown_cost;
                    node.penalty = arrow.penalty;
                    vec.insert(first_node, node);
                    for other in &mut vec[first_node + 1..] {
                        other.penalty += OTHER_SYMBOL_PENALTY;
                    }
                }

                // 変換範囲が全体になっていれば single term 辞書を利用する。
                if segmented_yomi == yomi {
                    for ScoredSurface {
                        surface,
                        word_id_and_score,
                    } in self
                        .system_single_term_dict
                        .get_scored(yomi, &*self.system_unigram_lm)
                    {
                        let node = WordNode::new(
                            (end_pos - segmented_yomi.len()) as i32,
                            &surface,
                            segmented_yomi,
                            word_id_and_score,
                            false,
                        );
                        vec.push(node);
                    }
                }

                // 「20ににちかん」を「202日間」のような別の数にしない
                let is_digit = |c: char| matches!(c, '0'..='9' | '０'..='９');
                if yomi[..end_pos - segmented_yomi.len()].ends_with(is_digit)
                    && !segmented_yomi.starts_with(is_digit)
                {
                    let mut index = 0;
                    vec.retain(|node| {
                        index += 1;
                        index <= first_node || !node.surface().starts_with(is_digit)
                    });
                }

                // 「-3.14」や「(123)」の記号は、数字と同じく打ったとおりの半角を先頭にする
                let start = end_pos - segmented_yomi.len();
                let is_symbol = match segmented_yomi.as_str() {
                    "(" | ")" | "[" | "]" if is_numeric_parenthesis(yomi, start) => true,
                    // 「x<=(y)」の「(」は、辞書の「［」などにしない
                    "(" if yomi[..start].ends_with(is_operator) => true,
                    "+" | "-" | "." | "," => {
                        // 「-.5」の「-」も数字に付いたものとみなす
                        let next = &yomi[*end_pos..];
                        yomi[..start].ends_with(|c: char| c.is_ascii_digit())
                            || next.starts_with(|c: char| c.is_ascii_digit())
                            || next
                                .strip_prefix('.')
                                .is_some_and(|it| it.starts_with(|c: char| c.is_ascii_digit()))
                            // 「x=1+-y」。読みに「-」が残るのは、式の中だけ
                            || (segmented_yomi != "."
                                && segmented_yomi != ","
                                && yomi[..start].contains(['=', '<', '>'])
                                && next.starts_with(|c: char| {
                                    c.is_ascii_alphabetic() || matches!(c, '(' | '|')
                                }))
                    }
                    // 「12/31」「10km/h」
                    "/" => {
                        yomi[..start].ends_with(|c: char| c.is_ascii_alphanumeric())
                            && yomi[*end_pos..].starts_with(|c: char| c.is_ascii_alphanumeric())
                    }
                    // 「x>3」「値段>100」。辞書の「→」「accent」を先にしない
                    "<" | ">" => is_inequality(yomi, start, *end_pos),
                    // 「x>0かつz<1」を「活」にしない
                    "かつ" => is_between_formulas(&yomi[..start], &yomi[*end_pos..]),
                    _ => false,
                };
                // 不等号は、辞書の「＞」を先頭にする
                let typed_symbol = match segmented_yomi.as_str() {
                    "<" => "＜",
                    ">" => "＞",
                    "(" if !is_numeric_parenthesis(yomi, start) => "（",
                    it => it,
                };
                if is_symbol {
                    let cost = |node: &WordNode| {
                        node.word_id_and_score
                            .map_or(self.system_unigram_lm.get_cost(0), |(_, cost)| cost)
                    };
                    let lowest = vec[first_node..]
                        .iter()
                        .map(cost)
                        .fold(f32::INFINITY, f32::min);
                    if let Some(typed) =
                        (vec[first_node..].iter()).position(|node| node.surface() == typed_symbol)
                    {
                        let typed = first_node + typed;
                        vec[typed].word_id_and_score = None;
                        vec[typed].unknown_cost = Some(lowest);
                        vec[first_node..=typed].rotate_right(1);
                        // 「x<=-3」の「<=」のあとには、言語モデルで「～」や「…」が続きやすい
                        // 閉じ括弧は、開き括弧とそろえる
                        if matches!(segmented_yomi.as_str(), ")" | "かつ")
                            || yomi[..start].ends_with(|c| is_operator(c) || c == '(')
                        {
                            for node in &mut vec[first_node + 1..] {
                                node.penalty += OTHER_SYMBOL_PENALTY;
                            }
                        }
                        // 「10-20人」の「～」を、2 番目の候補にする
                        let is_range = segmented_yomi == "-"
                            && yomi[..start].ends_with(is_ascii_digit)
                            && yomi[*end_pos..].starts_with(is_ascii_digit);
                        if is_range
                            && let Some(tilde) =
                                (vec[first_node..].iter()).position(|node| node.surface() == "～")
                        {
                            let tilde = first_node + tilde;
                            vec[tilde].word_id_and_score = None;
                            vec[tilde].unknown_cost = Some(lowest);
                            vec[first_node + 1..=tilde].rotate_right(1);
                        }
                    }
                }

                // 文節の長さを変えて選べるように、かなの候補は残す
                if is_split {
                    let user_data = self.user_data.lock().unwrap();
                    let registered = user_data.dict.get(segmented_yomi);
                    let is_registered = |surface: &str| {
                        registered.is_some_and(|it| it.iter().any(|it| it == surface))
                    };
                    let katakana = to_katakana(segmented_yomi);
                    let mut index = 0;
                    vec.retain_mut(|node| {
                        index += 1;
                        if index <= first_node || is_registered(node.surface()) {
                            return true;
                        }
                        node.penalty += SPLIT_PENALTY;
                        node.surface() == segmented_yomi || node.surface() == katakana
                    });
                }

                // SKK-JISYO.L には「14 /十四/フォーティーン/」のような見出しがある。コストが同じ候補は
                // 先に並べたものが選ばれるので、数字は打ったとおりの表記を先頭にする
                if is_plain_number
                    && let Some(typed) =
                        (vec[first_node..].iter()).position(|node| node.surface() == segmented_yomi)
                {
                    vec[first_node..=first_node + typed].rotate_right(1);
                }
            }
        }
        LatticeGraph {
            graph,
            yomi: yomi.to_string(),
            user_data: self.user_data.clone(),
            system_unigram_lm: self.system_unigram_lm.clone(),
            system_bigram_lm: self.system_bigram_lm.clone(),
            unknown_bigram_cost: self.unknown_bigram_cost,
            node_before_start: context.second_last().map(context_node),
            bos_for_context,
        }
    }
}

/// 言語モデルにない数のコスト。言語モデルにある数のうち、最も珍しいものと同じくらいにする。
///
/// 珍しい数でも数字であることに変わりはないので、未知語ほど高くしない。
pub(crate) const UNKNOWN_NUMBER_COST: f32 = 8.2;

/// 記号で分けて変換する区切りを、1 語にした候補に足すコスト
const SPLIT_PENALTY: f32 = 30.0;

/// 式の演算子のあとで、打った記号と違う候補に足すコスト。並びのコストの差より大きければよい
const OTHER_SYMBOL_PENALTY: f32 = 10.0;

/// 全角の数字の候補に足すコスト。
///
/// 半角の候補と同じコストのままだと、表記だけが違う経路が k-best の枠を埋め、「三階」のような
/// 別の候補との比べ方まで変わる。
const FULLWIDTH_PENALTY: f32 = 3.0;

/// かなで打った読み `yomi` に対する、「９月」のような全角の数字の候補かどうか
pub(crate) fn is_fullwidth_of_kana(yomi: &str, surface: &str) -> bool {
    let is_fullwidth = |c: char| ('０'..='９').contains(&c);
    surface.contains(is_fullwidth)
        && !yomi.contains(|c: char| c.is_ascii_digit() || is_fullwidth(c))
}

/// 「９月」のような全角の数字の候補を「9月」に置き換え、全角は後ろに回す。
///
/// システム辞書には、全角の数字で始まる語がある。「１２月」と「31日」のように、半角の候補と混ざって
/// しまうので、全角にするのはユーザーが選んだときだけにする。学習した候補には学習データのコストを
/// 使うので、ここで足すコストは影響しない。数字を打った読みは、別に候補を作るので対象にしない。
///
/// 辞書に「3時」もあるときは、安いほうのコストを使う。`unscored_cost` は、言語モデルにない候補の
/// コスト。
fn with_halfwidth_digits(
    yomi: &str,
    words: Vec<ScoredSurface>,
    unscored_cost: f32,
) -> Vec<ScoredSurface> {
    if !(words.iter()).any(|it| is_fullwidth_of_kana(yomi, &it.surface)) {
        return words;
    }
    let cost_of = |it: &ScoredSurface| it.word_id_and_score.map_or(unscored_cost, |(_, cost)| cost);
    let mut result: Vec<ScoredSurface> = Vec::with_capacity(words.len() + 1);
    for word in words {
        let halfwidth = ScoredSurface {
            surface: to_halfwidth_digits(&word.surface),
            word_id_and_score: word.word_id_and_score,
        };
        let is_fullwidth = halfwidth.surface != word.surface;
        match result.iter().position(|it| it.surface == halfwidth.surface) {
            Some(index) if cost_of(&halfwidth) < cost_of(&result[index]) => {
                result.remove(index);
                result.push(halfwidth);
            }
            Some(_) => {}
            None => result.push(halfwidth),
        }
        if is_fullwidth {
            result.push(word);
        }
    }
    result
}

/// SKK-JISYO.L の「#がつ /#1月/」のような、「#」と「#1」を数に置き換えて使う候補かどうか
fn is_number_template(yomi: &str, surface: &str) -> bool {
    yomi.contains('#')
        && (surface.split('#').skip(1)).any(|it| it.starts_with(|c: char| c.is_ascii_digit()))
}

fn is_operator(c: char) -> bool {
    matches!(c, '=' | '<' | '>' | '+' | '-' | '*' | '/' | '^')
}

/// 式の中で、記号 `symbols` をまとめて 1 語にせず、1 文字ずつに分けるかどうか
fn is_split_in_formula(head: &str, symbols: &str, tail: &str) -> bool {
    let is_symbol = |c: char| is_operator(c) || matches!(c, '.' | '(' | ')' | '|' | '!');
    symbols.len() > 1
        && symbols.chars().all(is_symbol)
        && !matches!(
            symbols,
            "<=" | ">=" | "!=" | "==" | "<>" | "->" | "=>" | "<-" | "<->" | "<=>" | "<<" | ">>"
        )
        && (head.contains(['=', '<', '>']) || symbols.contains('='))
        && head.contains(|c: char| c.is_ascii_alphanumeric())
        && tail.starts_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '('))
}

/// 比較や等式の直後で、続きも式で始まるか
fn is_between_formulas(head: &str, tail: &str) -> bool {
    let formula_start = head
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || is_operator(c) || "().,|%!".contains(c)))
        .map_or(0, |i| {
            i + head[i..].chars().next().map_or(0, char::len_utf8)
        });
    head[formula_start..].contains(['=', '<', '>'])
        && tail.starts_with(|c: char| c.is_ascii_alphanumeric() || "(|-.".contains(c))
}

/// 「3」か「.5」で始まるか
fn starts_with_number(text: &str) -> bool {
    text.strip_prefix('.')
        .unwrap_or(text)
        .starts_with(|c: char| c.is_ascii_digit())
}

/// `text` の `index` 文字目 (バイト位置) のカンマが、「1,000」の桁区切りか
fn is_digit_separator(text: &str, index: usize) -> bool {
    let next = &text.as_bytes()[index + 1..];
    text[..index].ends_with(is_ascii_digit)
        && next.len() >= 3
        && next[..3].iter().all(u8::is_ascii_digit)
}

/// 「(1+2)」「(1,000)」「(1e-3)」のように、数と演算子だけの括弧で始まるか
fn starts_with_numeric_group(text: &str) -> bool {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if is_digit_separator(text, i) => {}
            'e' if text[..i].ends_with(is_ascii_digit)
                && text[i + 1..].starts_with(|c: char| is_ascii_digit(c) || "+-".contains(c)) => {}
            _ if is_ascii_digit(c) || is_operator(c) || matches!(c, '.' | '%') => {}
            _ => return false,
        }
        if depth == 0 {
            return text[..i].contains(is_ascii_digit);
        }
    }
    false
}

/// 数か、数だけの括弧で始まるか。「<-」のあとなら、「-」は負号とみなせる
fn starts_with_numeric_term(text: &str) -> bool {
    starts_with_number(text) || starts_with_numeric_group(text)
}

/// 「x<-yまたはx>3」のように、`head` と `tail` にはさまれた「<-」が、別の比較と並べた条件の中にあるか。
///
/// 「x<-y」だけでは矢印や代入とも読めるが、並べた条件の中なら「<」と負号とみなせる
fn is_in_compound_condition(head: &str, tail: &str) -> bool {
    if !head.ends_with(is_operand_end) {
        return false;
    }
    const CONNECTIVES: [&str; 5] = ["または", "もしくは", "あるいは", "かつ", "および"];
    let is_formula = |text: &str| {
        text.char_indices().all(|(i, c)| {
            c.is_ascii_alphanumeric()
                || is_operator(c)
                || "().|%!".contains(c)
                || (c == ',' && is_digit_separator(text, i))
        })
    };
    // 「値段>3」の「値段」
    let is_word = |text: &str| !text.contains(|c: char| c.is_ascii() || "、。".contains(c));
    let is_comparison = |text: &str, i: usize| {
        let next = &text[i + 1..];
        next.starts_with('=')
            || (is_inequality(text, i, i + 1)
                && (!text[i..].starts_with("<-") || starts_with_numeric_term(&next[1..])))
    };
    let is_equation = |text: &str, i: usize| {
        text[..i].ends_with(|c| is_operand_end(c) || "=!".contains(c))
            && text[i + 1..].starts_with(|c| is_operand_end(c) || "=+-.".contains(c))
    };
    CONNECTIVES.iter().any(|it| {
        let has_condition = |text: &str, is_adjacent: &dyn Fn(usize) -> bool| {
            text.match_indices(['<', '>', '=']).any(|(i, symbol)| {
                is_adjacent(i)
                    && if symbol == "=" {
                        // 「x<-yおよびz=3」は、代入を並べたものとも読める
                        *it != "および" && is_equation(text, i)
                    } else {
                        is_comparison(text, i)
                    }
            })
        };
        // 「a>3かつb<2のときx<-y」のように離れた「<-」や、「a=3なら、x<-yまたはz<-w」の「a=3」の
        // ように離れた式は、並べた条件とみなさない
        (tail.split_once(it)).is_some_and(|(inner, rest)| {
            is_formula(inner)
                && has_condition(rest, &|i| is_formula(&rest[..i]) || is_word(&rest[..i]))
        }) || (head.rsplit_once(it)).is_some_and(|(rest, inner)| {
            is_formula(inner) && has_condition(rest, &|i| is_formula(&rest[i..]))
        })
    })
}

/// 不等号の左に来る文字か。「x」「値段」「50%」「好き!」
fn is_operand_end(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, 'ー' | '(' | ')' | '|' | '%' | '!' | '?')
}

/// 「x>3」「x<-.5」の「>」「<」のように、語や数にはさまれた不等号かどうか。「->」「<div>」は含まない
fn is_inequality(yomi: &str, start: usize, end: usize) -> bool {
    let next = &yomi[end..];
    let next = next.strip_prefix(['-', '+']).unwrap_or(next);
    yomi[..start].ends_with(is_operand_end)
        && (next.starts_with(|c: char| is_operand_end(c) && !matches!(c, '%' | '!' | '?'))
            || starts_with_number(next))
}

/// 「(123)」「1)」のように、括弧の中が数字と記号だけかどうか。
///
/// 「(3人)」や「(うち3)」まで半角にすると、左右の幅がそろわないことがある
fn is_numeric_parenthesis(yomi: &str, position: usize) -> bool {
    let inner = if let Some(rest) = yomi[position..].strip_prefix(['(', '[']) {
        (rest.split_once([')', ']'])).map(|(inner, _)| inner)
    } else {
        // 「1)」のように、対になる括弧がないときもある
        let head = &yomi[..position];
        Some(
            head.rsplit_once(['(', '['])
                .map_or(head, |(_, inner)| inner),
        )
    };
    inner.is_some_and(|it| {
        it.contains(|c: char| c.is_ascii_digit())
            && it
                .chars()
                .all(|c| c.is_ascii_digit() || "+-.,/:%".contains(c))
    })
}

fn is_ascii_digit(c: char) -> bool {
    c.is_ascii_digit()
}

/// 「554兆2000億」「3兆円」のように、`rest` が「兆」の続きかどうか。「2丁4番5号」は違う
fn is_part_of_large_number(rest: &str) -> bool {
    let unit = rest.trim_start_matches(is_ascii_digit);
    unit.starts_with("えん")
        || (unit.len() < rest.len() && ["おく", "まん"].iter().any(|it| unit.starts_with(it)))
}

/// 「3わり」のように、数と助数詞で終わる読みかどうか
fn is_after_counter(head: &str, counter: &str) -> bool {
    head.strip_suffix(counter)
        .is_some_and(|it| it.ends_with(is_ascii_digit))
}

/// 「3ぶんの」のあとに、分数の分子が続くか。
///
/// 1 桁の数では「4分の3」が「4文の」よりずっと多いので、数で始まる読みは分子とみなし、
/// 「3ぶんのいちぶ」(3 文の一部)「3ぶんのにほんご」のような、数と紛らわしい語だけを除く
fn is_followed_by_numerator(rest: &str) -> bool {
    let words = [
        "いちぶ",
        "いちらん",
        "いちれい",
        "にほん",
        "にっき",
        "にんしき",
        "にんげん",
        "にちじょう",
        "にちえい",
        "にゅう",
        "さんこう",
        "さんせい",
        "さんぎょう",
        "さんかしゃ",
        "さんぷる",
        "さんしょう",
        "さんぶん",
        "ごい",
        "ごじ",
        "ごじゅん",
        "ごやく",
        "ごび",
        "ごうけい",
        "ろくおん",
        "じゅうよう",
        "じゅうふく",
    ];
    let numerals = [
        "いち",
        "に",
        "さん",
        "よん",
        "ご",
        "ろく",
        "なな",
        "はち",
        "きゅう",
        "じゅう",
    ];
    rest.is_empty()
        || rest.starts_with(|c: char| is_ascii_digit(c) || is_numeral(c))
        || (numerals.iter().any(|it| rest.starts_with(it))
            && !words.iter().any(|it| rest.starts_with(it)))
}

/// 「3がい」を「3階」と読んでよい場所か。「0.003がいい」「3がいく」の「が」は助詞
fn is_floor_reading(head: &str, rest: &str) -> bool {
    let has_particle = [
        "に", "で", "の", "が", "は", "も", "へ", "を", "と", "や", "だ", "から", "まで", "より",
        "せき", "、", "。",
    ]
    .iter()
    .any(|it| rest.starts_with(it));
    !head.ends_with('.') && (has_particle || rest.is_empty() || rest == "か")
}

/// 数のあとの「か」を「日」と読むほうを先にするかどうか。`head` は数の前、`rest` は「か」のあとの読み。
///
/// 「か」は、「2か3時間」「3か確認する」「3かと思った」のように、助詞のことが多い。「3月3日」
/// 「2泊3日」「3日10時」「3日に」のように、日付や日数だと分かるときだけ「日」を先にする。
fn is_day_reading(head: &str, digits: &str, rest: &str) -> bool {
    if ["がつ", "はく", "ぱく"].iter().any(|it| head.ends_with(it)) {
        return !["もし", "どうか"].iter().any(|it| rest.starts_with(it));
    }
    // 「第3課」「3.5か」「1か2か」「A4か」
    let is_choice = (head.strip_suffix('か')).is_some_and(|it| it.ends_with(is_ascii_digit));
    if is_choice || !can_be_day(head) || head.ends_with("だい") {
        return false;
    }
    if rest.starts_with(is_ascii_digit) {
        return is_followed_by_time(digits, rest);
    }
    // 「3かわからない」「3かと思った」「答えが3かは不明」の「か」は助詞
    let words_after_question = [
        "わから",
        "わかり",
        "しら",
        "しりたい",
        "しりま",
        "ふめい",
        "おもう",
        "おもい",
        "おもっ",
        "おもわ",
        "おもえ",
        "かんが",
        "きい",
        "きかれ",
        "いわれ",
        "うたが",
        "かくにん",
        "きになる",
        "いう",
    ];
    if let Some(next) = rest.strip_prefix(['は', 'が', 'を', 'と']) {
        return !words_after_question.iter().any(|it| next.starts_with(it));
    }
    // 「3かも」「3かもしれない」「3かもな」
    if let Some(next) = rest.strip_prefix('も') {
        return !["", "ね", "よ"].contains(&next)
            && !["し", "な"].iter().any(|it| next.starts_with(it));
    }
    // 日や日数のあとに続く語。「14日未明」「4日午後」「7日ほど」「3日連続」
    let words_after_day = [
        "に",
        "の",
        "で",
        "から",
        "まで",
        "、",
        "。",
        "・",
        "だ",
        "あさ",
        "ひる",
        "よる",
        "ゆうがた",
        "ごぜん",
        "ごご",
        "みめい",
        "そうちょう",
        "しんや",
        "ひけ",
        "ほど",
        "くらい",
        "ぐらい",
        "ていど",
        "だけ",
        "しか",
        "ごろ",
        "ころ",
        "ごと",
        "おき",
        "ぶり",
        "ぶん",
        "いない",
        "いこう",
        "いぜん",
        "いじょう",
        "あまり",
        "あと",
        "すぎ",
        "はん",
        "ちゅう",
        "れんぞく",
        "つづ",
        "かか",
        "かけ",
        "たっ",
        "たつ",
        "たて",
        "やす",
        "おくれ",
        "あれば",
        "よてい",
        "はっぴょう",
        "けってい",
        "きゅうけい",
    ];
    rest.is_empty() || words_after_day.iter().any(|it| rest.starts_with(it))
}

/// 「3.5」の「5」や「A4」の「4」は日にならない
fn can_be_day(head: &str) -> bool {
    !head.ends_with(|c: char| c == '.' || c.is_ascii_alphabetic())
}

/// 「3日10時」のように、「か」のあとに時刻が続くか。
///
/// 「2か3次元」「2か3時間」の「じ」は時刻ではない。「2か3時」のように隣り合う数は、どちらかを選ぶ
/// 言い方とみなす。
fn is_followed_by_time(digits: &str, rest: &str) -> bool {
    let kana = rest.trim_start_matches(is_ascii_digit);
    let hour: Option<u64> = rest[..rest.len() - kana.len()].parse().ok();
    let Some(after) = kana.strip_prefix('じ') else {
        return false;
    };
    let is_time = after.is_empty()
        || after.starts_with(is_ascii_digit)
        || [
            "に",
            "の",
            "は",
            "で",
            "も",
            "を",
            "と",
            "から",
            "まで",
            "ごろ",
            "すぎ",
            "まえ",
            "ちょうど",
            "、",
            "。",
        ]
        .iter()
        .any(|it| after.starts_with(it));
    // 大きすぎて読めない数は、隣り合っていないとみなす
    let is_neighbor = (digits.parse::<u64>().ok())
        .and_then(|it| it.checked_add(1))
        .is_some_and(|it| Some(it) == hour);
    is_time && !is_neighbor
}

/// 半角の数字だけでできた読みかどうか。
pub(crate) fn is_number(yomi: &str) -> bool {
    yomi.bytes().all(|c| c.is_ascii_digit())
}

/// 全角の数字か漢数字かどうか。
pub(crate) fn is_numeral(c: char) -> bool {
    matches!(c, '０'..='９') || "〇零一二三四五六七八九十百千".contains(c)
}

/// 日本語入力中にそのまま打てるかぎ括弧かどうか。
fn is_corner_bracket(surface: &str) -> bool {
    matches!(surface, "「" | "」" | "『" | "』")
}

/// 0 から 9 までの 1 桁の数字かどうか。「十」や「千」のような位は含まない。
fn is_single_digit(c: char) -> bool {
    matches!(c, '0'..='9' | '０'..='９') || "〇零一二三四五六七八九".contains(c)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::kana_kanji::hashmap_vec::HashmapVecKanaKanjiDict;
    use crate::lm::system_bigram::MarisaSystemBigramLMBuilder;
    use crate::lm::system_unigram_lm::MarisaSystemUnigramLMBuilder;

    use super::*;

    #[test]
    fn test_is_split_in_formula() {
        for (yomi, symbols, expected) in [
            ("x=-.5", "-.", true),
            ("x<=-.5", "-.", true),
            ("x=|y|", "=|", true),
            ("x<=3", "<=", false),
            ("えー...3", "...", false),
            ("x=1...", "...", false),
        ] {
            let start = yomi.find(symbols).unwrap();
            let (head, tail) = (&yomi[..start], &yomi[start + symbols.len()..]);
            assert_eq!(is_split_in_formula(head, symbols, tail), expected, "{yomi}");
        }
    }

    #[test]
    fn test_is_number_template() {
        assert!(is_number_template("#", "#1"));
        assert!(is_number_template("#がつ#にち", "#1月#1日"));
        assert!(!is_number_template("#", "＃"));
        assert!(!is_number_template("C#", "C#"));
        assert!(!is_number_template("いちばん", "#1"));
    }

    #[test]
    fn test_is_inequality() {
        for (yomi, expected) in [
            ("x>3", true),
            ("x<-1", true),
            ("ねだん>100", true),
            (">3", false),
            ("x>", false),
            ("x->y", false),
            ("50%>30%", true),
            ("<div>", false),
            ("x<.5", true),
            ("x<-.5", true),
            ("x<-1またはx>1", true),
        ] {
            let start = yomi.find(['<', '>']).unwrap();
            assert_eq!(is_inequality(yomi, start, start + 1), expected, "{yomi}");
        }
    }

    /// 離れた式は、並べた条件に数えない
    #[test]
    fn test_is_not_in_compound_condition_with_distant_formula() {
        assert!(!is_in_compound_condition("a=3なら、x<-yまたはz", "w"));
        assert!(!is_in_compound_condition("a>3なら、x<-yまたはz", "w"));
        assert!(is_in_compound_condition("a=3なら、ねだん>3またはz", "w"));
    }

    #[test]
    fn test_is_between_formulas() {
        for (head, tail, expected) in [
            ("x>0", "z<1", true),
            ("もしx<-(1,000)", "-1<z", true),
            ("z=1のときに", "x", false),
            ("x=1", "やく", false),
            ("3", "x", false),
            ("", "x<1", false),
        ] {
            assert_eq!(
                is_between_formulas(head, tail),
                expected,
                "{head}かつ{tail}"
            );
        }
    }

    #[test]
    fn test_starts_with_numeric_group() {
        for (text, expected) in [
            ("(1+2)", true),
            ("((1+2)*3)のとき", true),
            ("(-.5)", true),
            ("(1,000)", true),
            ("(1,234,567+1)", true),
            ("(1e-3)", true),
            ("(5%)", true),
            ("(1,2)", false),
            ("(1e)", false),
            ("(y+1)", false),
            ("(3にん)", false),
            ("()", false),
            ("(1+2", false),
            ("1+2", false),
            ("", false),
        ] {
            assert_eq!(starts_with_numeric_group(text), expected, "{text}");
        }
    }

    #[test]
    fn test_is_in_compound_condition() {
        for (yomi, expected) in [
            ("x<-(1+2)またはx>3", true),
            ("x<-(y+1)またはx>3", true),
            ("x<-yまたはx>y", true),
            ("x<-yかつx>=3", true),
            ("x>3またはx<-y", true),
            ("x<-yまたはz<-1", true),
            ("x<-yまたはz<-(1,000)", true),
            ("x<-y*1,000またはx>3", true),
            ("x<-yまたはx=0", true),
            ("x<-yまたはx!=-1", true),
            ("x<-yまたはねだん>3", true),
            // 矢印や代入とも読めるもの
            ("x<-yまたはz<-wのときa>3", false),
            ("x<-y,zまたはx>3", false),
            ("x<-yおよびz=3", false),
            ("x<-y", false),
            ("x<-(y+1)", false),
            ("x<-yまたはz<-y", false),
            ("x<-yまたはy->x", false),
            ("x<-yとしてz>3", false),
            ("x<-yとしてz>3かつw<2", false),
            ("a>3かつb<2のときx<-y", false),
            ("a>3またはb<2ならx<-y", false),
            ("<-1", false),
        ] {
            let (head, tail) = yomi.split_once("<-").unwrap();
            assert_eq!(is_in_compound_condition(head, tail), expected, "{yomi}");
        }
    }

    /// 「3ぶんの」のあとが、分数の分子か
    #[test]
    fn test_is_followed_by_numerator() {
        for (rest, expected) in [
            ("", true),
            ("2", true),
            ("いち", true),
            ("いちのひと", true),
            ("えいぶんをよむ", false),
            ("わやく", false),
            ("いちぶ", false),
            ("にほんご", false),
            ("さんていど", true),
            ("さんから", true),
            ("さんかくとく", true),
            ("よんでおわり", true),
            ("さんぷる", false),
            ("じゅうような", false),
            ("さんほど", true),
            ("にちかく", true),
            ("にびょうし", true),
        ] {
            assert_eq!(is_followed_by_numerator(rest), expected, "{rest}");
        }
    }

    #[test]
    fn test_single_term() -> anyhow::Result<()> {
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            HashmapVecKanaKanjiDict::new(HashMap::from([(
                "すし".to_string(),
                vec!["🍣".to_string()],
            )])),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(
                MarisaSystemUnigramLMBuilder::default()
                    .set_unique_words(20)
                    .set_total_words(19)
                    .build()?,
            ),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        let yomi = "すし";
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(6, vec!["すし".to_string()])])),
        );
        let nodes = got.node_list(6).unwrap();
        let got_surfaces: Vec<String> = nodes.iter().map(|f| f.surface().to_string()).collect();
        assert_eq!(
            got_surfaces,
            vec![
                "すし".to_string(),
                "スシ".to_string(),
                "ｽｼ".to_string(),
                "🍣".to_string()
            ]
        );
        Ok(())
    }

    /// 辞書に「14 /十四/」があっても、打った数字を先に並べる
    #[test]
    fn test_typed_number_comes_first() -> anyhow::Result<()> {
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([
                (
                    "14".to_string(),
                    vec!["十四".to_string(), "fourteen".to_string()],
                ),
                ("110".to_string(), vec!["警察".to_string()]),
            ])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(
                MarisaSystemUnigramLMBuilder::default()
                    .set_unique_words(20)
                    .set_total_words(19)
                    .build()?,
            ),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        for (yomi, expected) in [
            ("14", vec!["14", "十四", "fourteen", "１４"]),
            // ユーザー辞書などの、数字以外の語は優先したままにする
            ("110", vec!["警察", "110", "１１０", "百十"]),
            // 漢数字のほうが短くなっても、優先しない
            ("0001", vec!["0001", "０００１", "一"]),
        ] {
            let got = graph_builder.construct(
                yomi,
                &SegmentationResult::new(BTreeMap::from([(yomi.len(), vec![yomi.to_string()])])),
            );
            let nodes = got.node_list(yomi.len() as i32).unwrap();
            let surfaces: Vec<_> = nodes.iter().map(|it| it.surface()).collect();
            assert_eq!(surfaces, expected);
            let costs: Vec<_> = nodes.iter().map(|it| got.get_node_cost(it)).collect();
            assert!(costs.iter().all(|it| *it == costs[0]), "{yomi} {costs:?}");
        }
        Ok(())
    }

    /// 辞書に「（」しかなくても、数字に隣り合う「(」は打ったとおりを先頭にする
    #[test]
    fn test_symbol_next_to_number() -> anyhow::Result<()> {
        let mut unigram = MarisaSystemUnigramLMBuilder::default();
        unigram.set_unique_words(20).set_total_words(19);
        unigram.add("（/(", 0.5);
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([
                ("(".to_string(), vec!["（".to_string()]),
                ("/".to_string(), vec!["・".to_string()]),
                ("[".to_string(), vec!["［".to_string()]),
                (
                    "-".to_string(),
                    vec!["−".to_string(), "～".to_string(), "-".to_string()],
                ),
                (")".to_string(), vec!["）".to_string()]),
                (".".to_string(), vec!["．".to_string(), ".".to_string()]),
            ])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        // (読み, 記号, 打ったとおりが先頭か)
        for (yomi, symbol, is_typed) in [
            ("(1)", "(", true),
            ("(+1)", "(", true),
            ("(1)", ")", true),
            ("[1]", "[", true),
            ("1)", ")", true),
            ("にん)", ")", false),
            ("(1にん)", "(", false),
            ("10-20", "-", true),
            ("km/h", "/", true),
            ("あ/い", "/", false),
            ("3.1", ".", true),
            ("(あ", "(", false),
            ("あ.", ".", false),
        ] {
            let end = yomi.find(symbol).unwrap() + 1;
            let segments = BTreeMap::from([(end, vec![symbol.to_string()])]);
            let got = graph_builder.construct(yomi, &SegmentationResult::new(segments));
            let nodes = got.node_list(end as i32).unwrap();
            assert_eq!(nodes[0].surface() == symbol, is_typed, "{yomi}");
            let cost = |node: &WordNode| got.get_node_cost(node);
            if is_typed {
                assert!(nodes.iter().all(|it| cost(&nodes[0]) <= cost(it)), "{yomi}");
            }
            if yomi == "10-20" {
                assert_eq!(nodes[1].surface(), "～");
                assert!(nodes.iter().all(|it| cost(&nodes[1]) <= cost(it)));
            }
        }
        Ok(())
    }

    /// 打った数字に語が続いても、数を漢数字にした候補を安くしない。続きのかなを数字にもしない
    #[test]
    fn test_typed_number_with_word() -> anyhow::Result<()> {
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([
                ("つめ".to_string(), vec!["詰".to_string()]),
                (
                    "にどめ".to_string(),
                    vec!["２度目".to_string(), "二度目".to_string()],
                ),
            ])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(
                MarisaSystemUnigramLMBuilder::default()
                    .set_unique_words(100)
                    .set_total_words(1000)
                    .build()?,
            ),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        let construct = |yomi: &str| {
            graph_builder.construct(
                yomi,
                &SegmentationResult::new(BTreeMap::from([(yomi.len(), vec![yomi.to_string()])])),
            )
        };

        let yomi = "1000つめ";
        let got = construct(yomi);
        let nodes = got.node_list(yomi.len() as i32).unwrap();
        let cost_of = |surface: &str| {
            got.get_node_cost(nodes.iter().find(|it| it.surface() == surface).unwrap())
        };
        assert!(cost_of("千詰") > cost_of("1000詰"));

        let yomi = "20にどめ";
        let got = construct(yomi);
        let nodes = got.node_list(yomi.len() as i32).unwrap();
        assert!(nodes.iter().all(|it| !it.surface().ends_with("度目")));

        // 「20」と「にどめ」に分けても、「202度目」にしない
        let segments = BTreeMap::from([
            (2, vec!["20".to_string()]),
            (11, vec!["にどめ".to_string()]),
        ]);
        let got = graph_builder.construct("20にどめ", &SegmentationResult::new(segments));
        let nodes = got.node_list(11).unwrap();
        let has = |surface: &str| nodes.iter().any(|it| it.surface() == surface);
        assert!(!has("２度目") && has("二度目") && has("にどめ"));
        Ok(())
    }

    /// 全角の数字の候補を半角にし、全角は後ろに回す
    #[test]
    fn test_halfwidth_digits_come_first() {
        let word = |surface: &str, word_id_and_score| ScoredSurface {
            surface: surface.to_string(),
            word_id_and_score,
        };
        let words = vec![
            word("九月", Some((1, 5.6))),
            word("9月", None),
            word("９月", Some((2, 6.0))),
            word("長月", None),
        ];
        assert_eq!(
            with_halfwidth_digits("くがつ", words.clone(), 6.5),
            [
                word("九月", Some((1, 5.6))),
                word("9月", Some((2, 6.0))),
                word("９月", Some((2, 6.0))),
                word("長月", None),
            ]
        );
        // 言語モデルにない「9月」のほうが安ければ、そのまま使う
        let got = with_halfwidth_digits("くがつ", words.clone(), 5.8);
        assert_eq!(got[1], word("9月", None));
        // 「９月」が先に並んでいても、「9月」は重ねない
        let reversed = vec![word("９月", Some((2, 6.0))), word("9月", None)];
        assert_eq!(with_halfwidth_digits("くがつ", reversed, 6.5).len(), 2);
        assert_eq!(with_halfwidth_digits("9がつ", words.clone(), 6.5), words);
    }

    // ひらがな、カタカナのエントリーが自動的に入るようにする。
    /// 辞書に別の括弧しかなくても、入力した括弧の頻度を言語モデルから引く
    #[test]
    fn test_corner_bracket_uses_lm_score() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder
            .set_unique_words(20)
            .set_total_words(19)
            .add("「/「", 2.1);
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([(
                "「".to_string(),
                vec!["『".to_string()],
            )])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        let got = graph_builder.construct(
            "「",
            &SegmentationResult::new(BTreeMap::from([(3, vec!["「".to_string()])])),
        );
        let nodes = got.node_list(3).unwrap();
        let score = |surface: &str| {
            nodes
                .iter()
                .find(|n| n.surface() == surface)
                .unwrap()
                .word_id_and_score
                .map(|(_, score)| score)
        };
        assert_eq!(score("「"), Some(2.1));
        assert_eq!(score("『"), None);
        assert_eq!(nodes.iter().filter(|n| n.surface() == "「").count(), 1);
        Ok(())
    }

    #[test]
    fn test_default_terms() -> anyhow::Result<()> {
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(
                MarisaSystemUnigramLMBuilder::default()
                    .set_unique_words(20)
                    .set_total_words(19)
                    .build()?,
            ),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        let yomi = "す";
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(3, vec!["す".to_string()])])),
        );
        let nodes = got.node_list(3).unwrap();
        let got_surfaces: Vec<String> = nodes.iter().map(|f| f.surface().to_string()).collect();
        assert_eq!(
            got_surfaces,
            vec!["す".to_string(), "ス".to_string(), "ｽ".to_string()]
        );
        Ok(())
    }

    // ひらがな、カタカナがすでにかな漢字辞書から提供されている場合でも、重複させない。
    #[test]
    fn test_default_terms_duplicated() -> anyhow::Result<()> {
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([(
                "す".to_string(),
                vec!["す".to_string(), "ス".to_string()],
            )])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(
                MarisaSystemUnigramLMBuilder::default()
                    .set_unique_words(20)
                    .set_total_words(19)
                    .build()?,
            ),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        let yomi = "す";
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(3, vec!["す".to_string()])])),
        );
        let nodes = got.node_list(3).unwrap();
        let got_surfaces: Vec<String> = nodes.iter().map(|f| f.surface().to_string()).collect();
        assert_eq!(
            got_surfaces,
            vec!["す".to_string(), "ス".to_string(), "ｽ".to_string()]
        );
        Ok(())
    }

    #[test]
    fn test_numeric_counter_variants() -> anyhow::Result<()> {
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(
                MarisaSystemUnigramLMBuilder::default()
                    .set_unique_words(20)
                    .set_total_words(19)
                    .build()?,
            ),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );

        let yomi = "ぜろひき";
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(12, vec![yomi.to_string()])])),
        );
        let nodes = got.node_list(12).unwrap();
        let got_surfaces: Vec<String> = nodes.iter().map(|f| f.surface().to_string()).collect();
        assert!(got_surfaces.contains(&"0匹".to_string()));
        assert!(got_surfaces.contains(&"０匹".to_string()));
        assert!(got_surfaces.contains(&"零匹".to_string()));

        let yomi2 = "516しゅうかん";
        let got2 = graph_builder.construct(
            yomi2,
            &SegmentationResult::new(BTreeMap::from([(18, vec![yomi2.to_string()])])),
        );
        let nodes2 = got2.node_list(18).unwrap();
        let got_surfaces2: Vec<String> = nodes2.iter().map(|f| f.surface().to_string()).collect();
        assert!(got_surfaces2.contains(&"516週間".to_string()));
        assert!(got_surfaces2.contains(&"５１６週間".to_string()));
        assert!(got_surfaces2.contains(&"五百十六週間".to_string()));

        let yomi3 = "にせんにじゅうろくしゅうかん";
        let got3 = graph_builder.construct(
            yomi3,
            &SegmentationResult::new(BTreeMap::from([(42, vec![yomi3.to_string()])])),
        );
        let nodes3 = got3.node_list(42).unwrap();
        let got_surfaces3: Vec<String> = nodes3.iter().map(|f| f.surface().to_string()).collect();
        assert!(got_surfaces3.contains(&"2026週間".to_string()));
        assert!(got_surfaces3.contains(&"２０２６週間".to_string()));
        assert!(got_surfaces3.contains(&"二千二十六週間".to_string()));

        let yomi4 = "3ぼん";
        let got4 = graph_builder.construct(
            yomi4,
            &SegmentationResult::new(BTreeMap::from([(7, vec![yomi4.to_string()])])),
        );
        let nodes4 = got4.node_list(7).unwrap();
        let got_surfaces4: Vec<String> = nodes4.iter().map(|f| f.surface().to_string()).collect();
        assert!(got_surfaces4.contains(&"3本".to_string()));
        assert!(got_surfaces4.contains(&"３本".to_string()));
        assert!(got_surfaces4.contains(&"三本".to_string()));

        let yomi5 = "じゅっぷん";
        let got5 = graph_builder.construct(
            yomi5,
            &SegmentationResult::new(BTreeMap::from([(15, vec![yomi5.to_string()])])),
        );
        let nodes5 = got5.node_list(15).unwrap();
        let got_surfaces5: Vec<String> = nodes5.iter().map(|f| f.surface().to_string()).collect();
        assert!(got_surfaces5.contains(&"10分".to_string()));
        assert!(got_surfaces5.contains(&"１０分".to_string()));
        assert!(got_surfaces5.contains(&"十分".to_string()));
        Ok(())
    }

    /// 数値複合語の LM スコア選択で、リテラルと <NUM> 正規化版の両方を検索し、
    /// スコアが良い方（値が小さい方）を採用することを確認する。
    #[test]
    fn test_numeric_compound_picks_better_score() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.set_unique_words(100);
        unigram_builder.set_total_words(1000);
        // リテラル "1日/1にち" は悪いスコア（高い値）
        unigram_builder.add("1日/1にち", 9.386);
        // 正規化版 "<NUM>日/<NUM>にち" は良いスコア（低い値）
        unigram_builder.add("<NUM>日/<NUM>にち", 2.123);

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([(
                "にち".to_string(),
                vec!["日".to_string()],
            )])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );

        let yomi = "1にち";
        let end_pos = yomi.len(); // 7 bytes: 1(1) + に(3) + ち(3)
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(end_pos, vec![yomi.to_string()])])),
        );
        let nodes = got.node_list(end_pos as i32).unwrap();
        let node_1nichi = nodes.iter().find(|n| n.surface() == "1日").unwrap();
        // 正規化版の良いスコア (2.123) が採用されるべき
        let (_word_id, score) = node_1nichi.word_id_and_score.unwrap();
        assert!(
            (score - 2.123_f32).abs() < 0.001,
            "Expected normalized score 2.123, got {}",
            score
        );
        Ok(())
    }

    /// <NUM> 正規化版のスコアを使う場合、かな数詞の読みではペナルティが乗り、
    /// 数字入力の読みでは、その数が現れる確率の分だけ乗ることを確認する。
    #[test]
    fn test_kana_numeral_normalized_score_has_penalty() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.set_unique_words(100);
        unigram_builder.set_total_words(1000);
        unigram_builder.add("<NUM>回/<NUM>かい", 3.0);

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );

        let cost_of = |yomi: &str, surface: &str| -> f32 {
            let got = graph_builder.construct(
                yomi,
                &SegmentationResult::new(BTreeMap::from([(yomi.len(), vec![yomi.to_string()])])),
            );
            let nodes = got.node_list(yomi.len() as i32).unwrap();
            let node = nodes.iter().find(|n| n.surface() == surface).unwrap();
            // bigram の計算に使う値には、ペナルティを含めない
            assert!((node.word_id_and_score.unwrap().1 - 3.0).abs() < 0.001);
            got.get_node_cost(node)
        };

        let digit = cost_of("1000かい", "1000回");
        assert!((digit - 3.0).abs() < 0.001, "got {digit}");

        let kana = cost_of("せんかい", "1000回");
        assert!(
            (kana - (3.0 + KANA_NUMERAL_GENERALIZATION_PENALTY)).abs() < 0.001,
            "got {kana}"
        );
        Ok(())
    }

    /// 「54321と」を「54321都」にしないように、助詞と同じ読みの漢字には、数の珍しさの分のコストを足す
    #[test]
    fn test_particle_after_number() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.set_unique_words(20).set_total_words(19);
        unigram_builder.add("3/3", ANY_NUMBER_COST + 1.5);
        for word in [
            "都/<NUM>と",
            "課/<NUM>か",
            "下/<NUM>か",
            "位/<NUM>い",
            "頭/<NUM>とう",
        ] {
            unigram_builder.add(&format!("<NUM>{word}"), 4.0);
        }
        let dict = |yomi: &str, surfaces: &[&str]| {
            let surfaces = surfaces.iter().map(|it| it.to_string()).collect();
            (yomi.to_string(), surfaces)
        };
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([
                dict("と", &["都"]),
                dict("か", &["課", "下"]),
                dict("い", &["位"]),
                dict("とう", &["頭"]),
            ])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        let unknown = UNKNOWN_NUMBER_COST - ANY_NUMBER_COST;
        for (yomi, surface, penalty) in [
            ("3と", "3都", 1.5 + UNKNOWN_BIGRAM_COST),
            ("54321と", "54321都", unknown + UNKNOWN_BIGRAM_COST),
            ("3い", "3位", 1.5),
            ("3か", "3下", 1.5 + UNKNOWN_BIGRAM_COST),
            ("3か", "3課", 0.0),
            ("3とう", "3頭", 0.0),
        ] {
            let got = graph_builder.construct(
                yomi,
                &SegmentationResult::new(BTreeMap::from([(yomi.len(), vec![yomi.to_string()])])),
            );
            let nodes = got.node_list(yomi.len() as i32).unwrap();
            let node = nodes.iter().find(|it| it.surface() == surface).unwrap();
            assert!(
                (node.penalty - penalty).abs() < 0.001,
                "{surface} {}",
                node.penalty
            );
        }
        Ok(())
    }

    /// 前後の語で読み方が決まる、数のあとの語
    #[test]
    fn test_words_after_number_by_context() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.set_unique_words(100).set_total_words(1000);
        unigram_builder.add("3/3", ANY_NUMBER_COST);
        unigram_builder.add("行/ぎょう", 2.0);
        for (word, cost) in [
            ("日/<NUM>にち", 1.5),
            ("番目/<NUM>ばんめ", 2.0),
            ("部/<NUM>ぶ", 2.0),
            ("丁/<NUM>ちょう", 2.0),
            ("課/<NUM>か", 2.0),
            ("等賞/<NUM>とうしょう", 2.0),
            ("パーセント/<NUM>ぱーせんと", 2.0),
        ] {
            unigram_builder.add(&format!("<NUM>{word}"), cost);
        }
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([
                ("か".to_string(), vec!["課".to_string()]),
                ("つめ".to_string(), vec!["爪".to_string()]),
                ("ぱーせんと".to_string(), vec!["％".to_string()]),
                ("ぶ".to_string(), vec!["部".to_string()]),
                ("ちょう".to_string(), vec!["丁".to_string()]),
                ("ついたち".to_string(), vec!["朔".to_string()]),
            ])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        // (読み, 調べる文節, 最も安い候補)
        for (yomi, segment, expected) in [
            ("3がつ3か", "3か", "3日"),
            ("3がつ3か10じ", "3か", "3日"),
            ("3か10じ", "3か", "3日"),
            ("2024ねん3かに", "3か", "3日"),
            // 「か」が助詞か「課」のときは「日」にしない
            ("1か2", "1か", "1か"),
            ("3か4", "3か", "3課"),
            ("3かもしれない", "3か", "3課"),
            ("だい3か", "3か", "3課"),
            ("11か", "11か", "11課"),
            ("10つめの", "10つめ", "10つ目"),
            ("3わり5ぶ", "5ぶ", "5分"),
            ("5ぶを", "5ぶ", "5部"),
            ("3ちょうえん", "3ちょう", "3兆"),
            ("554ちょう2000おく", "554ちょう", "554兆"),
            ("2ちょう4ばん", "2ちょう", "2丁"),
            ("1か2か", "2か", "2課"),
            ("2か3じげん", "2か", "2か"),
            ("3か4じげん", "3か", "3課"),
            ("2か3じかん", "2か", "2か"),
            ("2か3じに", "2か", "2か"),
            ("3か10じに", "3か", "3日"),
            // 大きな数でも落ちない
            (
                "9223372036854775807か10じ",
                "9223372036854775807か",
                "9223372036854775807課",
            ),
            (
                "18446744073709551615か10じ",
                "18446744073709551615か",
                "18446744073709551615か",
            ),
            ("すうじが3かかくにんする", "3か", "3課"),
            ("こたえは3かとおもった", "3か", "3課"),
            ("ばんごうは3かわすれた", "3か", "3課"),
            ("2はく3かとおか", "3か", "3日"),
            ("3ぶんの1", "3ぶんの", "3分の"),
            ("3ぶんのいち", "3ぶんの", "3分の"),
            ("3かみめいに", "3か", "3日"),
            ("3かれんぞく", "3か", "3日"),
            ("らいしゅうの3かは", "3か", "3日"),
            ("こたえが3かはわからない", "3か", "3課"),
            ("3かもつづく", "3か", "3日"),
            ("せいふは3か", "3か", "3日"),
            ("3がいに", "3がい", "3階"),
            ("3がいから", "3がい", "3階"),
            ("3がいく", "3がい", "3がい"),
            ("3がいま", "3がい", "3がい"),
            ("0.003がい", "003がい", "003がい"),
            ("3.5か", "5か", "5か"),
            ("A4か", "4か", "4課"),
            ("3ちょうめ", "3ちょう", "3丁"),
            ("1がつついたち", "ついたち", "1日"),
            ("にさんにち", "にさんにち", "二、三日"),
            ("3ぎょう", "3ぎょう", "3行"),
            ("100きん", "100きん", "100均"),
            ("３つめ", "３つめ", "３つ目"),
            ("50ぱーせんと", "50ぱーせんと", "50%"),
            ("ごじゅっぱーせんと", "ごじゅっぱーせんと", "50%"),
            ("らいげつついたち", "ついたち", "朔"),
        ] {
            let end = yomi.rfind(segment).unwrap() + segment.len();
            let segments = BTreeMap::from([(end, vec![segment.to_string()])]);
            let got = graph_builder.construct(yomi, &SegmentationResult::new(segments));
            let nodes = got.node_list(end as i32).unwrap();
            let best = (nodes.iter())
                .min_by(|a, b| got.get_node_cost(a).total_cmp(&got.get_node_cost(b)))
                .unwrap();
            assert_eq!(best.surface(), expected, "{yomi}");
            // 「3か4」は、「3課」より「3」「か」に分けるほうを安くする
            let is_choice = matches!(yomi, "3か4" | "3か4じげん");
            if yomi.starts_with(is_ascii_digit) {
                assert_eq!(best.penalty > 0.0, is_choice, "{yomi} {}", best.penalty);
            }
        }
        Ok(())
    }

    /// リテラルのスコアが正規化版より良い場合は、リテラルが採用されることを確認する。
    #[test]
    fn test_numeric_compound_keeps_better_literal_score() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.set_unique_words(100);
        unigram_builder.set_total_words(1000);
        // リテラル "1日/1にち" は良いスコア（低い値）
        unigram_builder.add("1日/1にち", 2.0);
        // 正規化版 "<NUM>日/<NUM>にち" は悪いスコア（高い値）
        unigram_builder.add("<NUM>日/<NUM>にち", 9.0);

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([(
                "にち".to_string(),
                vec!["日".to_string()],
            )])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );

        let yomi = "1にち";
        let end_pos = yomi.len(); // 7 bytes: 1(1) + に(3) + ち(3)
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(end_pos, vec![yomi.to_string()])])),
        );
        let nodes = got.node_list(end_pos as i32).unwrap();
        let node_1nichi = nodes.iter().find(|n| n.surface() == "1日").unwrap();
        // リテラルの良いスコア (2.0) が採用されるべき
        let (_word_id, score) = node_1nichi.word_id_and_score.unwrap();
        assert!(
            (score - 2.0_f32).abs() < 0.001,
            "Expected literal score 2.0, got {}",
            score
        );
        Ok(())
    }

    /// 助数詞単漢字（"年/ねん" 等）が数字プレフィックスなしでも
    /// <NUM> 正規化版の LM スコアにフォールバックすることを確認する。
    #[test]
    fn test_counter_bare_kanji_lm_fallback() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.set_unique_words(100);
        unigram_builder.set_total_words(1000);
        unigram_builder.add("<NUM>年/<NUM>ねん", 3.5);

        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([(
                "ねん".to_string(),
                vec!["年".to_string()],
            )])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );

        let yomi = "ねん";
        let end_pos = yomi.len(); // 6 bytes
        let got = graph_builder.construct(
            yomi,
            &SegmentationResult::new(BTreeMap::from([(end_pos, vec![yomi.to_string()])])),
        );
        let nodes = got.node_list(end_pos as i32).unwrap();
        let node_nen = nodes.iter().find(|n| n.surface() == "年").unwrap();
        let (_word_id, score) = node_nen.word_id_and_score.unwrap();
        assert!(
            (score - 3.5_f32).abs() < 0.001,
            "Expected <NUM> fallback score 3.5, got {}",
            score
        );
        Ok(())
    }

    /// 数字のあとのかなを数字にして、別の数を作らない
    #[test]
    fn test_number_is_not_joined_with_digit() -> anyhow::Result<()> {
        let dict = |yomi: &str, surfaces: &[&str]| {
            let surfaces = surfaces.iter().map(|it| it.to_string()).collect();
            (yomi.to_string(), surfaces)
        };
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([
                dict("に", &["二", "荷", "２", "2"]),
                dict("せん", &["千", "線"]),
            ])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(
                MarisaSystemUnigramLMBuilder::default()
                    .set_unique_words(20)
                    .set_total_words(19)
                    .build()?,
            ),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        let surfaces = |yomi: &str| {
            let got = graph_builder.construct(
                yomi,
                &SegmentationResult::new(BTreeMap::from([(yomi.len(), vec![yomi.to_string()])])),
            );
            let nodes = got.node_list(yomi.len() as i32).unwrap();
            nodes
                .iter()
                .map(|it| it.surface().to_string())
                .collect::<Vec<_>>()
        };
        let got = surfaces("9に");
        assert!(got.contains(&"9荷".to_string()), "{got:?}");
        for wrong in ["92", "9２", "９2", "９２", "9二", "九二"] {
            assert!(!got.contains(&wrong.to_string()), "{wrong} {got:?}");
        }
        // 「千」は数の位なので残す
        let got = surfaces("2せん");
        assert!(got.contains(&"2千".to_string()), "{got:?}");
        Ok(())
    }

    /// 打った数字の頻度を言語モデルから引く。辞書の先頭が数字以外の語なら、その語を優先する
    #[test]
    fn test_typed_number_uses_lm_score() -> anyhow::Result<()> {
        let mut unigram_builder = MarisaSystemUnigramLMBuilder::default();
        unigram_builder.set_unique_words(20).set_total_words(19);
        unigram_builder.add("14/14", 4.0);
        unigram_builder.add("110/110", 4.0);
        let graph_builder = GraphBuilder::new(
            HashmapVecKanaKanjiDict::new(HashMap::from([
                ("14".to_string(), vec!["十四".to_string()]),
                ("110".to_string(), vec!["警察".to_string()]),
            ])),
            HashmapVecKanaKanjiDict::new(HashMap::new()),
            Arc::new(Mutex::new(UserData::default())),
            Rc::new(unigram_builder.build()?),
            Rc::new(
                MarisaSystemBigramLMBuilder::default()
                    .set_default_edge_cost(20_f32)
                    .build()?,
            ),
        );
        for (yomi, expected) in [("14", Some(4.0)), ("110", None)] {
            let got = graph_builder.construct(
                yomi,
                &SegmentationResult::new(BTreeMap::from([(yomi.len(), vec![yomi.to_string()])])),
            );
            let nodes = got.node_list(yomi.len() as i32).unwrap();
            let node = nodes.iter().find(|it| it.surface() == yomi).unwrap();
            let score = node.word_id_and_score.map(|(_, score)| score);
            assert_eq!(score, expected, "{yomi}");
        }
        Ok(())
    }
}
