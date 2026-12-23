/// 1 ページに表示する候補の数
const PAGE_SIZE: usize = 10;

/// 候補の一覧と、選択中の位置。
///
/// 端まで動かすと反対の端に回る。動き方は、以前使っていた `IBusLookupTable` に合わせている。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CandidateList {
    candidates: Vec<String>,
    cursor_pos: usize,
}

impl CandidateList {
    /// 候補を入れ替え、先頭を選択する
    pub fn set(&mut self, candidates: Vec<String>) {
        self.candidates = candidates;
        self.cursor_pos = 0;
    }

    pub fn candidates(&self) -> &[String] {
        &self.candidates
    }

    pub fn is_empty(&self) -> bool {
        self.candidates.is_empty()
    }

    pub fn page_size(&self) -> usize {
        PAGE_SIZE
    }

    /// 全体の中で選択中の位置
    pub fn cursor_pos(&self) -> usize {
        self.cursor_pos
    }

    /// 範囲外なら何もせず `false` を返す
    pub fn set_cursor_pos(&mut self, pos: usize) -> bool {
        if pos >= self.candidates.len() {
            return false;
        }
        self.cursor_pos = pos;
        true
    }

    /// 今のページの `index` 番目を選択する。候補がなければ何もせず `false` を返す
    pub fn set_cursor_pos_in_current_page(&mut self, index: usize) -> bool {
        let page = self.cursor_pos / PAGE_SIZE;
        index < PAGE_SIZE && self.set_cursor_pos(page * PAGE_SIZE + index)
    }

    /// 候補がなければ `false` を返す。ほかの移動も同じ
    pub fn cursor_up(&mut self) -> bool {
        let Some(last) = self.last() else {
            return false;
        };
        self.cursor_pos = self.cursor_pos.checked_sub(1).unwrap_or(last);
        true
    }

    pub fn cursor_down(&mut self) -> bool {
        let Some(last) = self.last() else {
            return false;
        };
        self.cursor_pos = if self.cursor_pos == last {
            0
        } else {
            self.cursor_pos + 1
        };
        true
    }

    pub fn page_up(&mut self) -> bool {
        let Some(last) = self.last() else {
            return false;
        };
        self.cursor_pos = self.cursor_pos.checked_sub(PAGE_SIZE).unwrap_or(last);
        true
    }

    pub fn page_down(&mut self) -> bool {
        let Some(last) = self.last() else {
            return false;
        };
        self.cursor_pos = if self.cursor_pos / PAGE_SIZE == last / PAGE_SIZE {
            self.cursor_pos % PAGE_SIZE
        } else {
            (self.cursor_pos + PAGE_SIZE).min(last)
        };
        true
    }

    fn last(&self) -> Option<usize> {
        self.candidates.len().checked_sub(1)
    }
}
