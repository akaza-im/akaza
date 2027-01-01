use std::collections::HashMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use encoding_rs::Encoding;
use log::info;
use rustc_hash::FxHashMap;

use crate::dict::candidates::CandidatesBuilder;
use crate::dict::merge_dict::merge_dict;
use crate::dict::skk::ari2nasi::Ari2Nasi;

pub fn read_skkdict(
    path: &Path,
    encoding: &'static Encoding,
) -> Result<HashMap<String, Vec<String>>> {
    parse_skkdict(&read_text(path, encoding)?)
}

/// 辞書ファイルを読み、UTF-8 にする
pub(crate) fn read_text(path: &Path, encoding: &'static Encoding) -> Result<String> {
    let bytes = fs::read(path).with_context(|| path.to_string_lossy().to_string())?;
    Ok(encoding.decode(&bytes).0.into_owned())
}

/**
 * SKK 辞書をパースします。
 */
pub fn parse_skkdict(src: &str) -> Result<HashMap<String, Vec<String>>> {
    let dict = SkkDict::parse(src)?;
    let nasi = dict.okuri_nasi.iter().map(|(yomi, surfaces)| {
        let surfaces = split_surfaces(surfaces).map(str::to_string).collect();
        (yomi.to_string(), surfaces)
    });
    let nasi = nasi.chain(dict.escaped).collect();
    Ok(merge_dict(vec![dict.okuri_ari, nasi]))
}

/// パースした SKK 辞書。大半を占める送りなしの項目は、元のテキストを直接参照する。
pub(crate) struct SkkDict<'a> {
    /// 送りありの項目を、送り仮名を補って展開したもの
    okuri_ari: HashMap<String, Vec<String>>,
    /// 読みと、`/` で区切られたままの候補
    okuri_nasi: Vec<(&'a str, &'a str)>,
    /// 送りなしの項目のうち、`(concat "TCP\057IP")` のような候補を含むもの
    escaped: HashMap<String, Vec<String>>,
}

/// 辞書の行を、ファイルの順に並べたもの。
///
/// `HashMap` の順にたどると、テキストの離れた場所を読むことになり、キャッシュが効かず遅い。
#[derive(Default)]
struct Lines<'a> {
    lines: Vec<(&'a str, &'a str)>,
    indexes: FxHashMap<&'a str, usize>,
}

impl<'a> Lines<'a> {
    /// 行を追加する。同じ読みの行がすでにあれば置き換える。
    fn insert(&mut self, yomi: &'a str, surfaces: &'a str) {
        let index = *self.indexes.entry(yomi).or_insert(self.lines.len());
        match self.lines.get_mut(index) {
            Some(line) => line.1 = surfaces,
            None => self.lines.push((yomi, surfaces)),
        }
    }
}

impl<'a> SkkDict<'a> {
    pub(crate) fn parse(src: &'a str) -> Result<Self> {
        // 同じ読みの行が 2 つ以上あれば、最後の行を使う
        let mut ari = Lines::default();
        let mut nasi = Lines::default();
        let mut target = &mut ari;

        for line in src.lines() {
            if line.starts_with(";;") {
                if line.contains(";; okuri-ari entries.") {
                    target = &mut ari;
                } else if line.contains(";; okuri-nasi entries.") {
                    target = &mut nasi;
                }
                continue;
            }
            if line.is_empty() {
                // skip empty line
                continue;
            }

            let Some((yomi, surfaces)) = line.split_once(' ') else {
                info!("Invalid line: {}", line);
                continue;
            };
            if yomi.is_empty() {
                info!("No reading: {}", line);
                continue;
            }

            // 読み仮名がアルファベットのものは除外する。
            // `kk /株式会社/` のようなエントリーがライブコンバージョン時に邪魔になるため。
            // https://github.com/akaza-im/akaza/issues/260
            if yomi.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }

            target.insert(yomi, surfaces);
        }

        let ari = ari
            .lines
            .into_iter()
            .map(|(yomi, surfaces)| (yomi.to_string(), unescape_surfaces(surfaces)));
        let (escaped, nasi): (Vec<_>, _) =
            (nasi.lines.into_iter()).partition(|(_, surfaces)| surfaces.contains(ESCAPED_PREFIX));
        let escaped = escaped.into_iter();
        Ok(SkkDict {
            okuri_ari: Ari2Nasi::default().ari2nasi(&ari.collect())?,
            okuri_nasi: nasi,
            escaped: escaped
                .map(|(yomi, surfaces)| (yomi.to_string(), unescape_surfaces(surfaces)))
                .collect(),
        })
    }

    /// すべての候補を `builder` に追加する
    pub(crate) fn add_to<'b>(&'b self, builder: &mut CandidatesBuilder<'b>) {
        for (yomi, surfaces) in self.okuri_ari.iter().chain(&self.escaped) {
            builder.add(yomi, surfaces.iter().map(String::as_str));
        }
        for (yomi, surfaces) in &self.okuri_nasi {
            builder.add(yomi, split_surfaces(surfaces));
        }
    }
}

/// 区切り文字を含む候補の始まり
const ESCAPED_PREFIX: &str = "(concat \"";

fn unescape_surfaces(surfaces: &str) -> Vec<String> {
    split_surfaces(surfaces)
        .map(|it| unescape(it).unwrap_or_else(|| it.to_string()))
        .collect()
}

/// `(concat "TCP\057IP")` を `TCP/IP` に戻す。1 つの文字列だけの、この形でなければ `None` を返す
fn unescape(surface: &str) -> Option<String> {
    let body = surface.strip_prefix(ESCAPED_PREFIX)?.strip_suffix("\")")?;
    let mut result = String::new();
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        match c {
            // `(concat "a" "b")` のように、文字列が 2 つ以上ある
            '"' => return None,
            '\\' => {
                let rest = chars.as_str();
                if rest.starts_with(|c: char| c.is_ascii_digit()) {
                    // 8 進数 3 桁の文字コード。ASCII 以外は、辞書の文字コードによって意味が変わるので扱わない
                    let code = u8::from_str_radix(rest.get(..3)?, 8).ok()?;
                    result.push(Some(code).filter(u8::is_ascii)?.into());
                    chars = rest[3..].chars();
                } else {
                    result.push(chars.next()?);
                }
            }
            _ => result.push(c),
        }
    }
    Some(result)
}

// example:
// とくひろ /徳宏/徳大/徳寛/督弘/
// 末尾の slash が抜けてる場合もあるエントリーが SKK-JISYO.L に入っていたりするので注意。
fn split_surfaces(surfaces: &str) -> impl Iterator<Item = &str> {
    surfaces
        .trim_start_matches('/')
        .trim_end_matches('/')
        .split('/')
        // `;` より後ろは注釈
        .map(|s| s.split_once(';').map_or(s, |(surface, _)| surface))
        .filter(|it| !it.is_empty())
}

#[cfg(test)]
mod tests {
    use encoding_rs::EUC_JP;
    use log::warn;

    use super::*;

    #[test]
    fn test_skk_l() -> anyhow::Result<()> {
        let dictpath = Path::new("/usr/share/skk/SKK-JISYO.L");
        if !dictpath.exists() {
            warn!("There's no SKK-JISYO.L... Skip this test case.");
            return Ok(());
        }

        let dict = read_skkdict(dictpath, EUC_JP)?;
        assert!(!dict.is_empty());

        Ok(())
    }

    /// 末尾のスラッシュが落ちていても許容する。
    // sars-cov /severe acute respiratory syndrome coronavirus/SARSコロナウイルス
    #[test]
    fn missing_trailing_slash() -> anyhow::Result<()> {
        let src = ";; okuri-nasi entries.\n\
           こな /粉";
        let dict = parse_skkdict(src)?;
        assert_eq!(*dict.get("こな").unwrap(), vec!["粉".to_string()]);

        Ok(())
    }

    /// パース結果が空になる場合は無視する
    #[test]
    fn empty() -> anyhow::Result<()> {
        let src = ";; okuri-nasi entries.\n\
            せみころん /; [Semicolon]/\n\
            お /尾/\n";
        let dict = parse_skkdict(src)?;
        assert_eq!(*dict.get("せみころん").unwrap(), Vec::<String>::new());
        assert_eq!(*dict.get("お").unwrap(), vec!["尾".to_string()]);

        Ok(())
    }

    /// パース結果が空になる場合は無視する
    #[test]
    fn kk() -> anyhow::Result<()> {
        let src = ";; okuri-nasi entries.\n\
            kk /株式会社/\n";
        let dict = parse_skkdict(src)?;
        assert_eq!(dict.get("kk"), None);

        Ok(())
    }

    /// 候補の `;` より後ろは注釈なので取り除く
    #[test]
    fn annotation() -> anyhow::Result<()> {
        let src = ";; okuri-nasi entries.\n\
            こうえん /公園;park/講演;speech;lecture/後援/\n";
        let dict = parse_skkdict(src)?;
        assert_eq!(*dict.get("こうえん").unwrap(), vec!["公園", "講演", "後援"]);

        Ok(())
    }

    /// 同じ読みの行が 2 つあれば、後の行を使う
    #[test]
    fn duplicated_lines() -> anyhow::Result<()> {
        let src = ";; okuri-nasi entries.\n\
            お /尾/\n\
            お /緒/\n";
        let dict = parse_skkdict(src)?;
        assert_eq!(*dict.get("お").unwrap(), vec!["緒".to_string()]);

        Ok(())
    }

    /// 送りありと送りなしで読みが重なれば、送りありの候補を先に並べる
    #[test]
    fn adds_okuri_ari_first() -> anyhow::Result<()> {
        let src = ";; okuri-ari entries.\n\
            いu /言/\n\
            ;; okuri-nasi entries.\n\
            いう /云う;注釈/言う/\n";
        let dict = SkkDict::parse(src)?;
        let mut builder = CandidatesBuilder::default();
        dict.add_to(&mut builder);
        let candidates = builder.build();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates.surfaces(0), ["言う", "云う"]);
        assert_eq!(parse_skkdict(src)?["いう"], ["言う", "云う"]);

        Ok(())
    }

    /// 読みのない行があっても、ほかの行は読み込む
    #[test]
    fn line_without_reading() -> anyhow::Result<()> {
        let src = ";; okuri-nasi entries.\n \
            /粉/\n\
            お /尾/\n";
        let dict = parse_skkdict(src)?;
        assert_eq!(dict.len(), 1);
        assert_eq!(*dict.get("お").unwrap(), vec!["尾".to_string()]);

        Ok(())
    }
}
