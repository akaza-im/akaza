use cedarwood::Cedar;
use log::{debug, warn};

use crate::kana_trie::base::KanaTrie;

pub struct CedarwoodKanaTrie {
    cedar: Cedar,
    words: Vec<String>,
}

impl Default for CedarwoodKanaTrie {
    fn default() -> Self {
        let cedar = Cedar::new();
        CedarwoodKanaTrie {
            cedar,
            words: Vec::new(),
        }
    }
}

impl CedarwoodKanaTrie {
    pub fn build(keys: Vec<String>) -> CedarwoodKanaTrie {
        let mut cedar = Cedar::new();
        let mut words: Vec<String> = Vec::new();
        for key in keys {
            // 空文字列や NUL を含むキーは cedarwood 0.6 以降エラーになるので読み飛ばす
            if let Err(err) = cedar.update(key.as_str(), words.len() as i32) {
                warn!("Skip invalid key for CedarwoodKanaTrie: {key:?}: {err}");
                continue;
            }
            words.push(key);
        }
        CedarwoodKanaTrie { cedar, words }
    }

    pub fn contains(&self, key: &str) -> bool {
        self.cedar.exact_match_search(key).is_some()
    }

    pub fn update(&mut self, key: &str) {
        assert!(!key.is_empty());
        if let Err(err) = self.cedar.update(key, self.words.len() as i32) {
            warn!("Skip invalid key for CedarwoodKanaTrie: {key:?}: {err}");
            return;
        }
        self.words.push(key.to_string());
    }

    pub fn remove(&mut self, key: &str) {
        // 値は `words` の添字なので、ほかのキーの値がずれないように `words` からは消さない
        self.cedar.erase(key);
    }
}

impl KanaTrie for CedarwoodKanaTrie {
    fn common_prefix_search(&self, query: &str) -> Vec<String> {
        debug!("Search with CedarwoodKanaTrie: {}", query);
        self.cedar
            .common_prefix_iter(query)
            .map(|(n, _)| self.words[n as usize].clone())
            .collect::<Vec<String>>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello() -> anyhow::Result<()> {
        let trie = CedarwoodKanaTrie::build(vec![
            "わたし".to_string(),
            "わた".to_string(),
            "わし".to_string(),
            "ほげほげ".to_string(),
        ]);
        assert_eq!(
            trie.common_prefix_search("わたしのきもち"),
            vec!("わた", "わたし")
        );
        Ok(())
    }

    #[test]
    fn remove_key() {
        let mut trie =
            CedarwoodKanaTrie::build(["わたし", "わた", "わし"].map(str::to_string).into());
        trie.remove("わた");
        assert!(!trie.contains("わた"));
        assert_eq!(trie.common_prefix_search("わたしの"), ["わたし"]);

        trie.update("わた");
        assert_eq!(trie.common_prefix_search("わたしの"), ["わた", "わたし"]);
        assert_eq!(trie.common_prefix_search("わしの"), ["わし"]);
    }
}
