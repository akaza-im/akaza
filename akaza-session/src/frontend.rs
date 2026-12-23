use std::ops::Range;

use crate::candidate_list::CandidateList;
use crate::input_mode::InputMode;

/// 未確定文字列。位置はすべて文字数（Unicode コードポイント数）で表す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preedit<'a> {
    /// 空なら何も表示しない
    pub text: &'a str,
    /// 強調表示する範囲。`text` の長さを超えることはない
    pub highlight: Range<usize>,
}

/// 入力メソッドフレームワークに対する出力。
///
/// [`Session`](crate::Session) は、キー入力などを処理している間に、表示の更新や確定をここに伝える。
pub trait Frontend {
    /// 文字列をアプリケーションに入力する
    fn commit_text(&mut self, text: &str);

    /// 未確定文字列の表示を更新する。カーソルは末尾に置く
    fn update_preedit(&mut self, preedit: Preedit);

    fn hide_preedit(&mut self);

    /// 候補の近くに表示する読みを更新する。`None` なら隠す
    fn update_auxiliary_text(&mut self, text: Option<&str>);

    /// 候補の一覧を更新する。`visible` が `false` なら隠す
    fn update_candidates(&mut self, candidates: &CandidateList, visible: bool);

    /// 入力モードが変わった。メニューなどの表示を合わせる
    fn update_input_mode(&mut self, input_mode: &InputMode);
}
