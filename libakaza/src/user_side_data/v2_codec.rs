//! v2 ユーザーデータファイル (AKZ\x01) の平文部分のエンコーダ/デコーダ。
//!
//! 以前は bincode 1.x の `bincode::serialize` / `bincode::deserialize` を使っていたが、
//! bincode は開発終了 (RUSTSEC-2025-0141) したため、同じバイト列を出力・解釈する
//! 実装をここに持つ。経緯は docs/adr/0003-replace-bincode-with-hand-written-codec.md を参照。
//!
//! フォーマット (bincode 1.x の既定設定と同一):
//! - 整数はリトルエンディアン固定長 (u32 は 4 バイト)
//! - `Vec` と `String` の長さは u64 (8 バイト) で前置
//! - `String` は UTF-8 バイト列
//! - タプルは各要素をそのまま並べる
//!
//! bincode 1.x と同じく、末尾に余ったバイトは無視する。

use anyhow::{Result, bail};

fn put_len(out: &mut Vec<u8>, len: usize) {
    out.extend_from_slice(&(len as u64).to_le_bytes());
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_len(out, s.len());
    out.extend_from_slice(s.as_bytes());
}

/// `Vec<(String, u32)>` をエンコードする。
pub(crate) fn encode_stats(entries: &[(String, u32)]) -> Vec<u8> {
    let mut out = Vec::new();
    put_len(&mut out, entries.len());
    for (key, count) in entries {
        put_str(&mut out, key);
        out.extend_from_slice(&count.to_le_bytes());
    }
    out
}

/// `Vec<(String, Vec<String>)>` をエンコードする。
pub(crate) fn encode_dict(entries: &[(String, Vec<String>)]) -> Vec<u8> {
    let mut out = Vec::new();
    put_len(&mut out, entries.len());
    for (key, values) in entries {
        put_str(&mut out, key);
        put_len(&mut out, values.len());
        for value in values {
            put_str(&mut out, value);
        }
    }
    out
}

struct Reader<'a> {
    buf: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.buf.len() < n {
            bail!(
                "unexpected end of data: need {} bytes, {} left",
                n,
                self.buf.len()
            );
        }
        let (head, rest) = self.buf.split_at(n);
        self.buf = rest;
        Ok(head)
    }

    fn read_u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn read_len(&mut self) -> Result<usize> {
        let len = u64::from_le_bytes(self.take(8)?.try_into()?);
        Ok(usize::try_from(len)?)
    }

    fn read_string(&mut self) -> Result<String> {
        let len = self.read_len()?;
        Ok(String::from_utf8(self.take(len)?.to_vec())?)
    }

    /// 長さ前置の値から確保する容量。壊れたファイルで巨大な確保をしないよう、
    /// 残りバイト数で読める要素数を上限にする。
    fn capacity_for(&self, len: usize, min_elem_size: usize) -> usize {
        len.min(self.buf.len() / min_elem_size)
    }
}

/// `Vec<(String, u32)>` をデコードする。
pub(crate) fn decode_stats(data: &[u8]) -> Result<Vec<(String, u32)>> {
    let mut r = Reader { buf: data };
    let len = r.read_len()?;
    // 1 要素は最低 12 バイト (文字列長 8 + u32 4)
    let mut entries = Vec::with_capacity(r.capacity_for(len, 12));
    for _ in 0..len {
        let key = r.read_string()?;
        let count = r.read_u32()?;
        entries.push((key, count));
    }
    Ok(entries)
}

/// `Vec<(String, Vec<String>)>` をデコードする。
pub(crate) fn decode_dict(data: &[u8]) -> Result<Vec<(String, Vec<String>)>> {
    let mut r = Reader { buf: data };
    let len = r.read_len()?;
    // 1 要素は最低 16 バイト (文字列長 8 + Vec 長 8)
    let mut entries = Vec::with_capacity(r.capacity_for(len, 16));
    for _ in 0..len {
        let key = r.read_string()?;
        let n = r.read_len()?;
        let mut values = Vec::with_capacity(r.capacity_for(n, 8));
        for _ in 0..n {
            values.push(r.read_string()?);
        }
        entries.push((key, values));
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_decode(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    // 以下の期待値は bincode 1.3.3 の `bincode::serialize` で生成したもの。

    #[test]
    fn test_stats_matches_bincode1() {
        let entries = vec![
            ("渡し".to_string(), 3_u32),
            ("".to_string(), 0),
            ("きょう/今日 は/は".to_string(), u32::MAX),
        ];
        let expected = hex_decode(
            "03000000000000000600000000000000e6b8a1e38197030000000000000000000000000000001800000000000000e3818de38287e381862fe4bb8ae697a520e381af2fe381afffffffff",
        );
        assert_eq!(encode_stats(&entries), expected);
        assert_eq!(decode_stats(&expected).unwrap(), entries);
    }

    #[test]
    fn test_dict_matches_bincode1() {
        let entries = vec![
            (
                "あかざ".to_string(),
                vec!["赤座".to_string(), "アカザ".to_string()],
            ),
            ("から".to_string(), vec![]),
        ];
        let expected = hex_decode(
            "02000000000000000900000000000000e38182e3818be3819602000000000000000600000000000000e8b5a4e5baa70900000000000000e382a2e382abe382b60600000000000000e3818be382890000000000000000",
        );
        assert_eq!(encode_dict(&entries), expected);
        assert_eq!(decode_dict(&expected).unwrap(), entries);
    }

    #[test]
    fn test_empty_matches_bincode1() {
        let expected = hex_decode("0000000000000000");
        assert_eq!(encode_stats(&[]), expected);
        assert_eq!(encode_dict(&[]), expected);
        assert!(decode_stats(&expected).unwrap().is_empty());
        assert!(decode_dict(&expected).unwrap().is_empty());
    }

    #[test]
    fn test_decode_rejects_truncated() {
        let data = encode_stats(&[("渡し".to_string(), 3)]);
        for end in 0..data.len() {
            assert!(decode_stats(&data[..end]).is_err(), "end={end}");
        }
        let data = encode_dict(&[("あ".to_string(), vec!["亜".to_string()])]);
        for end in 0..data.len() {
            assert!(decode_dict(&data[..end]).is_err(), "end={end}");
        }
    }

    #[test]
    fn test_decode_rejects_huge_length() {
        let data = u64::MAX.to_le_bytes();
        assert!(decode_stats(&data).is_err());
        assert!(decode_dict(&data).is_err());
    }

    #[test]
    fn test_decode_rejects_invalid_utf8() {
        let mut data = Vec::new();
        data.extend_from_slice(&1u64.to_le_bytes());
        data.extend_from_slice(&1u64.to_le_bytes());
        data.push(0xff);
        data.extend_from_slice(&0u32.to_le_bytes());
        assert!(decode_stats(&data).is_err());
    }
}
