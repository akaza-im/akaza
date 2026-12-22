use crate::lm::base::SystemUnigramLM;
use crate::numeric_counter::{
    counter_surfaces_for, normalize_counter_key_for_lm, normalize_counter_yomi,
    parse_numeric_prefix_surface,
};

/// 辞書の候補に対応する単語 ID とコストを引く。そのままの表記で見つからなければ、数字を正規化した
/// キーでも引く。
///
/// 結果は辞書の索引 (`dict::lexicon`) に保存される。
pub(crate) fn find_word(
    lm: &(impl SystemUnigramLM + ?Sized),
    surface: &str,
    yomi: &str,
) -> Option<(i32, f32)> {
    let key = format!("{surface}/{yomi}");
    lm.find(&key)
        .or_else(|| normalize_surface_for_lm(&key).and_then(|key| lm.find(&key)))
}

/// surface が数字+接尾辞の場合、LM lookup 用のキーを `<NUM>` 正規化する。
/// `libakaza` は `akaza-data` に依存しないため、同等のロジックをインラインで持つ。
///
/// 裸の数字（suffix なし）はフォールバックしない。全数字カウント集約により
/// `<NUM>/<NUM>` のスコアが極端に高くなり、「に→2」「さん→3」等の退行を起こすため。
///
/// surface 側は漢字接尾辞を保持し、reading 側はかな読みを保持する。
/// - `"90行/90ぎょう"` → `"<NUM>行/<NUM>ぎょう"`
pub(crate) fn normalize_surface_for_lm(key: &str) -> Option<String> {
    if let Some(normalized_counter) = normalize_counter_key_for_lm(key) {
        return Some(normalized_counter);
    }

    let slash_pos = key.find('/')?;
    let surface = &key[..slash_pos];
    let reading = &key[slash_pos + 1..];

    // 助数詞単漢字フォールバック: "年/ねん" → "<NUM>年/<NUM>ねん"
    // 数字なしでも助数詞表面が辞書候補にある場合、<NUM> 正規化版のスコアを参照する。
    if let Some(canonical_yomi) = normalize_counter_yomi(reading)
        && let Some(surfaces) = counter_surfaces_for(canonical_yomi)
        && surfaces.contains(&surface)
    {
        return Some(format!("<NUM>{surface}/<NUM>{canonical_yomi}"));
    }

    let surface_prefix_end = parse_numeric_prefix_surface(surface)
        .map(|p| p.consumed_len)
        .unwrap_or(0);
    if surface_prefix_end == 0 {
        return None;
    }
    let surface_suffix = &surface[surface_prefix_end..];
    if surface_suffix.is_empty() {
        // 裸の数字はフォールバックしない
        None
    } else {
        // reading 側も先頭の数字部分を <NUM> に置換し、かな読みを保持
        let reading_prefix_end = parse_numeric_prefix_surface(reading)
            .map(|p| p.consumed_len)
            .unwrap_or(0);
        if reading_prefix_end == 0 {
            return None;
        }
        let reading_suffix = &reading[reading_prefix_end..];
        Some(format!("<NUM>{surface_suffix}/<NUM>{reading_suffix}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_surface_for_lm() {
        assert_eq!(
            normalize_surface_for_lm("1匹/1ひき"),
            Some("<NUM>匹/<NUM>ひき".to_string())
        );
        assert_eq!(
            normalize_surface_for_lm("100円/100えん"),
            Some("<NUM>円/<NUM>えん".to_string())
        );
        assert_eq!(
            normalize_surface_for_lm("90行/90ぎょう"),
            Some("<NUM>行/<NUM>ぎょう".to_string())
        );
        // 裸の数字はフォールバックしない（スコア集約による退行を防止）
        assert_eq!(normalize_surface_for_lm("1/1"), None);
        assert_eq!(
            normalize_surface_for_lm("５１６週間/５１６しゅうかん"),
            Some("<NUM>週間/<NUM>しゅうかん".to_string())
        );
        assert_eq!(
            normalize_surface_for_lm("0匹/ぜろひき"),
            Some("<NUM>匹/<NUM>ひき".to_string())
        );
        // 助数詞単漢字フォールバックにより <NUM> 正規化版を返す
        assert_eq!(
            normalize_surface_for_lm("匹/ひき"),
            Some("<NUM>匹/<NUM>ひき".to_string())
        );
        assert_eq!(normalize_surface_for_lm("第1回/だい1かい"), None);
        // 助数詞単漢字フォールバック
        assert_eq!(
            normalize_surface_for_lm("年/ねん"),
            Some("<NUM>年/<NUM>ねん".to_string())
        );
        assert_eq!(
            normalize_surface_for_lm("円/えん"),
            Some("<NUM>円/<NUM>えん".to_string())
        );
        // 「月/つき」は COUNTER_DEFS にないので None
        assert_eq!(normalize_surface_for_lm("月/つき"), None);
        // 「念/ねん」は助数詞 surface ではないので None
        assert_eq!(normalize_surface_for_lm("念/ねん"), None);
    }
}
