use std::borrow::Cow;
use std::collections::HashMap;
#[cfg(unix)]
use std::fs::Permissions;
use std::fs::{File, OpenOptions};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

use log::info;
#[cfg(unix)]
use log::warn;

use crate::dict::merge_dict::merge_dict;

/// ユーザー辞書を書き出す。ほかのユーザーデータと同じく、所有者だけが読み書きできるようにする。
pub fn write_skk_dict(
    ofname: &str,
    dicts: Vec<HashMap<String, Vec<String>>>,
) -> anyhow::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    options.mode(0o600);
    let file = options.open(ofname)?;
    // mode が効くのは新しく作るときだけなので、既存のファイルにも設定する。
    // 権限を変えられないファイルシステムでも、保存はできるようにする
    #[cfg(unix)]
    if let Err(err) = file.set_permissions(Permissions::from_mode(0o600)) {
        warn!("Cannot change permissions of {ofname}: {err}");
    }
    write_to(file, ofname, dicts, &[])
}

/// 配布する辞書を書き出す
pub fn write_skk_dict_with_header(
    ofname: &str,
    dicts: Vec<HashMap<String, Vec<String>>>,
    header_comments: &[String],
) -> anyhow::Result<()> {
    write_to(File::create(ofname)?, ofname, dicts, header_comments)
}

fn write_to(
    mut wfp: File,
    ofname: &str,
    dicts: Vec<HashMap<String, Vec<String>>>,
    header_comments: &[String],
) -> anyhow::Result<()> {
    info!("Writing {}", ofname);
    let merged_dict = merge_dict(dicts);
    for comment in header_comments {
        wfp.write_fmt(format_args!(";; {comment}\n"))?;
    }
    wfp.write_all(";; okuri-ari entries.\n".as_bytes())?;
    wfp.write_all(";; okuri-nasi entries.\n".as_bytes())?;
    let mut keys = merged_dict.keys().collect::<Vec<_>>();
    keys.sort();
    for yomi in keys {
        let kanjis = merged_dict.get(yomi).unwrap();
        assert!(!yomi.is_empty(), "yomi must not be empty: {kanjis:?}");
        let kanjis: Vec<_> = kanjis.iter().map(|it| escape(it)).collect();
        let kanjis = kanjis.join("/");
        wfp.write_fmt(format_args!("{yomi} /{kanjis}/\n"))?;
    }
    Ok(())
}

/// 候補の区切りの `/` や、注釈の始まりの `;` を含む表記を、SKK と同じ `(concat "TCP\057IP")` の形にする
fn escape(surface: &str) -> Cow<'_, str> {
    if !surface.contains(['/', ';']) && !surface.starts_with("(concat \"") {
        return Cow::Borrowed(surface);
    }
    let escaped = surface
        .replace('\\', r"\\")
        .replace('"', r#"\""#)
        .replace('/', r"\057")
        .replace(';', r"\073");
    Cow::Owned(format!("(concat \"{escaped}\")"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn user_dict_is_private() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let new = dir.path().join("new");
        let existing = dir.path().join("existing");
        std::fs::write(&existing, "")?;
        std::fs::set_permissions(&existing, Permissions::from_mode(0o644))?;

        for path in [new, existing] {
            write_skk_dict(path.to_str().unwrap(), vec![])?;
            assert_eq!(
                std::fs::metadata(&path)?.permissions().mode() & 0o777,
                0o600
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod escape_tests {
    use super::*;
    use crate::dict::skk::read::parse_skkdict;

    /// 区切り文字を含む表記は、SKK と同じ書き方にする
    #[test]
    fn escape_separators() -> anyhow::Result<()> {
        for (surface, expected) in [
            ("TCP/IP", r#"(concat "TCP\057IP")"#),
            (r#"a;b"\"#, r#"(concat "a\073b\"\\")"#),
            (r#"C#"\"#, r#"C#"\"#),
        ] {
            assert_eq!(escape(surface), expected);
            let src = format!(";; okuri-nasi entries.\nよみ /候補/{expected};注釈/\n");
            assert_eq!(parse_skkdict(&src)?["よみ"], ["候補", surface]);
        }
        // 書き出すことのない形は、そのまま残す
        for surface in [
            r#"(concat "\343\201\202")"#,
            r#"(concat "a" "b")"#,
            r#"(concat "a\9")"#,
        ] {
            let src = format!(";; okuri-nasi entries.\nよみ /{surface}/\n");
            assert_eq!(parse_skkdict(&src)?["よみ"], [surface]);
        }
        Ok(())
    }
}

#[cfg(test)]
mod random_tests {
    use encoding_rs::UTF_8;
    use proptest::prelude::*;

    use super::*;
    use crate::dict::skk::read::read_skkdict;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

        /// どんな表記を登録しても、書き出した辞書を読み直すと元に戻る
        #[test]
        fn random_user_dict_survives_save_and_load(
            dict in prop::collection::hash_map(
                "[ぁ-んー0-9]{1,4}",
                prop::collection::hash_set("[a-z漢字かな/;\\\\\"() #0-9\u{3000}]{1,6}|\\(concat|\\PC{1,4}", 1..4),
                0..5,
            )
        ) {
            let dict: HashMap<String, Vec<String>> =
                dict.into_iter().map(|(yomi, it)| (yomi, it.into_iter().collect())).collect();
            let file = tempfile::NamedTempFile::new().unwrap();
            write_skk_dict(file.path().to_str().unwrap(), vec![dict.clone()]).unwrap();
            prop_assert_eq!(read_skkdict(file.path(), UTF_8).unwrap(), dict);
        }
    }
}
