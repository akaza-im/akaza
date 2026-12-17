use std::cmp::Ordering;

use jiff::civil::DateTime;

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub surface: String,
    pub yomi: String,
    pub cost: f32,
    /// 複合語か? 複合語だったら、true になるので、その場合は学習時にユーザー辞書に登録する必要がある。
    pub compound_word: bool,
}

impl Eq for Candidate {}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.cost.total_cmp(&other.cost)
    }
}

impl PartialOrd<Self> for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Candidate {
    pub(crate) fn key(&self) -> String {
        self.surface.to_string() + "/" + self.yomi.as_str()
    }
}

impl Candidate {
    pub fn new(yomi: &str, surface: &str, cost: f32) -> Candidate {
        Candidate {
            yomi: yomi.to_string(),
            surface: surface.to_string(),
            cost,
            compound_word: false,
        }
    }

    /// 動的なエントリーも考慮した上での surface を得る。
    pub fn surface_with_dynamic(&self) -> String {
        if self.surface.starts_with("(*(*(") {
            match self.surface.as_str() {
                "(*(*(TODAY-HYPHEN" => now().strftime("%Y-%m-%d").to_string(),
                "(*(*(TODAY-SLASH" => now().strftime("%Y/%m/%d").to_string(),
                "(*(*(TODAY-KANJI" => now().strftime("%Y年%m月%d日").to_string(),
                "(*(*(NOW-KANJI" => now().strftime("%H時%M分").to_string(),
                _ => "不明な動的変換: ".to_string() + self.surface.as_str(),
            }
        } else {
            self.surface.to_string()
        }
    }
}

#[cfg(not(test))]
fn now() -> DateTime {
    jiff::ZonedDateTime::now().datetime()
}

#[cfg(test)]
fn now() -> DateTime {
    jiff::civil::date(2023, 1, 16).at(15, 14, 16, 0)
}

#[cfg(test)]
mod tests {
    use crate::graph::candidate::Candidate;

    #[test]
    fn dynamic() {
        fn test(surface: &str) -> String {
            Candidate::new("きょう", surface, 0.0_f32).surface_with_dynamic()
        }

        assert_eq!(test("(*(*(TODAY-HYPHEN"), "2023-01-16");
        assert_eq!(test("(*(*(TODAY-SLASH"), "2023/01/16");
        assert_eq!(test("(*(*(TODAY-KANJI"), "2023年01月16日");
        assert_eq!(test("(*(*(NOW-KANJI"), "15時14分");
    }
}
