use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};

pub const BOS_TOKEN_KEY: &str = "__BOS__/__BOS__";
pub const EOS_TOKEN_KEY: &str = "__EOS__/__EOS__";

#[derive(Debug, Clone)]
pub struct WordNode {
    pub start_pos: i32,
    pub cost: f32,
    pub word_id_and_score: Option<(i32, f32)>,
    pub auto_generated: bool,
    /// ノードコストに上乗せする値。言語モデルのコストそのものとは分けて持ち、
    /// bigram のコストの計算には含めない。
    pub(crate) penalty: f32,
    /// 言語モデルにないときのコスト。`None` なら、ほかの未知語と同じにする
    pub(crate) unknown_cost: Option<f32>,
    /// `表層/読み` の形の文字列。言語モデルを引くキーにもなる。
    /// ノードは 1 回の変換で 1,000 個ほど作るので、表層と読みを別の `String` にはせず、
    /// この文字列の一部として持つ。
    key: String,
    /// `key` のうち、表層の長さ (バイト数)
    surface_len: usize,
}

impl Hash for WordNode {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.start_pos.hash(state);
        self.surface().hash(state);
        self.yomi().hash(state);
        u32::from_le_bytes(self.cost.to_le_bytes()).hash(state);
    }
}

impl PartialEq<Self> for WordNode {
    fn eq(&self, other: &Self) -> bool {
        self.start_pos == other.start_pos
            && self.surface() == other.surface()
            && self.yomi() == other.yomi()
            && self.cost == other.cost
    }
}

impl Eq for WordNode {}

impl WordNode {
    /// LM 参照用の `surface/yomi` キー。生成時にキャッシュ済みの値を返す。
    pub fn key(&self) -> &str {
        &self.key
    }

    /// 表層
    pub fn surface(&self) -> &str {
        &self.key[..self.surface_len]
    }

    /// 読み仮名
    pub fn yomi(&self) -> &str {
        &self.key[self.surface_len + 1..]
    }

    fn build_key(surface: &str, yomi: &str) -> String {
        let mut buf = String::with_capacity(surface.len() + 1 + yomi.len());
        buf.push_str(surface);
        buf.push('/');
        buf.push_str(yomi);
        buf
    }

    pub(crate) fn create_bos() -> WordNode {
        WordNode {
            start_pos: 0,
            cost: 0_f32,
            word_id_and_score: None,
            auto_generated: true,
            penalty: 0.0,
            unknown_cost: None,
            key: BOS_TOKEN_KEY.to_string(),
            surface_len: "__BOS__".len(),
        }
    }
    pub(crate) fn create_eos(start_pos: i32) -> WordNode {
        WordNode {
            start_pos,
            cost: 0_f32,
            word_id_and_score: None,
            auto_generated: true,
            penalty: 0.0,
            unknown_cost: None,
            key: EOS_TOKEN_KEY.to_string(),
            surface_len: "__EOS__".len(),
        }
    }
    pub fn new(
        start_pos: i32,
        surface: &str,
        yomi: &str,
        word_id_and_score: Option<(i32, f32)>,
        auto_generated: bool,
    ) -> WordNode {
        assert!(
            !surface.is_empty(),
            "Kanji shouldn't be empty: {surface}/{yomi}"
        );

        WordNode {
            start_pos,
            cost: 0_f32,
            word_id_and_score,
            auto_generated,
            penalty: 0.0,
            unknown_cost: None,
            key: Self::build_key(surface, yomi),
            surface_len: surface.len(),
        }
    }
}

impl Display for WordNode {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_key_cached() {
        let node = WordNode::new(0, "私", "わたし", None, false);
        assert_eq!(node.key(), "私/わたし");
        // 何度呼んでも同じ値（キャッシュ済み）
        assert_eq!(node.key(), "私/わたし");
    }

    #[test]
    fn test_key_bos_eos() {
        assert_eq!(WordNode::create_bos().key(), BOS_TOKEN_KEY);
        assert_eq!(WordNode::create_eos(3).key(), EOS_TOKEN_KEY);
    }

    #[test]
    fn test_surface_and_yomi() {
        let node = WordNode::new(0, "私", "わたし", None, false);
        assert_eq!((node.surface(), node.yomi()), ("私", "わたし"));

        // 表層や読みに `/` が入っていても、境目を間違えない
        let node = WordNode::new(0, "1/2", "1/2", None, false);
        assert_eq!((node.surface(), node.yomi()), ("1/2", "1/2"));

        let bos = WordNode::create_bos();
        assert_eq!((bos.surface(), bos.yomi()), ("__BOS__", "__BOS__"));
        let eos = WordNode::create_eos(3);
        assert_eq!((eos.surface(), eos.yomi()), ("__EOS__", "__EOS__"));
    }

    #[test]
    fn test_key_survives_clone() {
        let node = WordNode::new(0, "天気", "てんき", None, false);
        let cloned = node.clone();
        assert_eq!(cloned.key(), "天気/てんき");
    }
}
