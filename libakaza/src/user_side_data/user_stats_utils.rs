use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
use anyhow::{Context, Result, bail};
use rustc_hash::FxHashMap;
use std::fs;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use super::v2_codec;

type Aes256CbcEnc = cbc::Encryptor<aes::Aes256>;
type Aes256CbcDec = cbc::Decryptor<aes::Aes256>;

/// Magic bytes for v2 encrypted format: "AKZ\x01"
const V2_MAGIC: &[u8; 4] = b"AKZ\x01";
const IV_LEN: usize = 16;

pub(crate) fn read_user_stats_file(path: &String) -> Result<Vec<(String, u32)>> {
    let file = File::open(path)?;

    let mut result: Vec<(String, u32)> = Vec::new();

    for line in BufReader::new(file).lines() {
        let line = line.context("Cannot read user language model file")?;
        // 「New York」のように、語にも空白が入ることがある
        let Some((key, count)) = line.rsplit_once(' ') else {
            continue;
        };

        let count = count
            .to_string()
            .parse::<u32>()
            .with_context(|| format!("Invalid line in user language model: {count}"))?;

        result.push((key.to_string(), count));
    }

    Ok(result)
}

pub(crate) fn write_user_stats_file(path: &str, word_count: &FxHashMap<String, u32>) -> Result<()> {
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut tmpfile = opts.open(path.to_string() + ".tmp")?;

    for (key, cnt) in word_count {
        tmpfile.write_all(key.as_bytes())?;
        tmpfile.write_all(" ".as_bytes())?;
        tmpfile.write_all(cnt.to_string().as_bytes())?;
        tmpfile.write_all("\n".as_bytes())?;
    }
    fs::rename(path.to_owned() + ".tmp", path)?;

    Ok(())
}

/// Read v2 encrypted binary file.
/// Format: [magic 4B: "AKZ\x01"][IV 16B][encrypted v2_codec(Vec<(String, u32)>)]
pub fn read_user_stats_file_v2(path: &str, key: &[u8]) -> Result<Vec<(String, u32)>> {
    let decrypted = read_v2_decrypted(path, key)?;
    let result =
        v2_codec::decode_stats(&decrypted).context("Failed to deserialize v2 user stats")?;
    Ok(result)
}

/// Common v2 encrypted read logic. Returns decrypted plaintext bytes.
fn read_v2_decrypted(path: &str, key: &[u8]) -> Result<Vec<u8>> {
    decrypt_v2(&fs::read(path)?, key).with_context(|| format!("Cannot decrypt {path}"))
}

/// v2 形式のファイルの内容を復号する。
///
/// 鍵が違っていても、たまたま復号に成功することがある。正しく読めたかは、復号した内容を解釈して確かめること。
pub(crate) fn decrypt_v2(data: &[u8], key: &[u8]) -> Result<Vec<u8>> {
    if key.len() != 32 {
        bail!("encryption key must be 32 bytes, got {} bytes", key.len());
    }
    if data.len() < V2_MAGIC.len() + IV_LEN {
        bail!("v2 file too short");
    }
    if &data[..4] != V2_MAGIC {
        bail!("Invalid v2 magic");
    }
    let iv = &data[4..4 + IV_LEN];
    let ciphertext = &data[4 + IV_LEN..];

    let decrypted = Aes256CbcDec::new_from_slices(key, iv)
        .map_err(|e| anyhow::anyhow!("AES init error: {}", e))?
        .decrypt_padded_vec::<Pkcs7>(ciphertext)
        .map_err(|e| anyhow::anyhow!("AES decrypt error: {}", e))?;

    Ok(decrypted)
}

/// Write v2 encrypted binary file.
/// Format: [magic 4B: "AKZ\x01"][IV 16B][encrypted v2_codec(Vec<(String, u32)>)]
pub(crate) fn write_user_stats_file_v2(
    path: &str,
    key: &[u8],
    word_count: &FxHashMap<String, u32>,
) -> Result<()> {
    let entries: Vec<(String, u32)> = word_count.iter().map(|(k, v)| (k.clone(), *v)).collect();
    write_user_entries_v2(path, key, &entries)
}

/// [`write_user_stats_file_v2`] と同じ形式で、並び順を保って書く。
pub fn write_user_entries_v2(path: &str, key: &[u8], entries: &[(String, u32)]) -> Result<()> {
    if key.len() != 32 {
        bail!("encryption key must be 32 bytes, got {} bytes", key.len());
    }
    let plaintext = v2_codec::encode_stats(entries);

    write_v2_encrypted(path, key, &plaintext)
}

/// Write v2 encrypted binary file for dict data.
/// Format: [magic 4B: "AKZ\x01"][IV 16B][encrypted v2_codec(Vec<(String, Vec<String>)>)]
pub(crate) fn write_user_dict_v2(
    path: &str,
    key: &[u8],
    dict: &FxHashMap<String, Vec<String>>,
) -> Result<()> {
    if key.len() != 32 {
        bail!("encryption key must be 32 bytes, got {} bytes", key.len());
    }
    let entries: Vec<(String, Vec<String>)> =
        dict.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let plaintext = v2_codec::encode_dict(&entries);

    write_v2_encrypted(path, key, &plaintext)
}

/// Read v2 encrypted binary file for dict data.
/// Format: [magic 4B: "AKZ\x01"][IV 16B][encrypted v2_codec(Vec<(String, Vec<String>)>)]
pub(crate) fn read_user_dict_v2(path: &str, key: &[u8]) -> Result<FxHashMap<String, Vec<String>>> {
    let decrypted = read_v2_decrypted(path, key)?;
    let entries =
        v2_codec::decode_dict(&decrypted).context("Failed to deserialize v2 user dict")?;
    Ok(entries.into_iter().collect())
}

/// Common v2 encrypted write logic.
pub(crate) fn write_v2_encrypted(path: &str, key: &[u8], plaintext: &[u8]) -> Result<()> {
    let mut iv = [0u8; IV_LEN];
    rand::fill(&mut iv);

    let ciphertext = Aes256CbcEnc::new_from_slices(key, &iv)
        .map_err(|e| anyhow::anyhow!("AES init error: {}", e))?
        .encrypt_padded_vec::<Pkcs7>(plaintext);

    let tmp_path = path.to_owned() + ".tmp";
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut tmpfile = opts.open(&tmp_path)?;

    tmpfile.write_all(V2_MAGIC)?;
    tmpfile.write_all(&iv)?;
    tmpfile.write_all(&ciphertext)?;
    fs::rename(&tmp_path, path)?;

    Ok(())
}

/// 読み込めなかったファイルを、同じディレクトリに別名で残す。残した先のパスを返す。
///
/// 名前は `<元の名前>.unreadable`。すでにあれば `.unreadable.1`, `.unreadable.2`, ... とする。
pub(crate) fn set_aside(path: &Path) -> Result<PathBuf> {
    let mut base = path.as_os_str().to_owned();
    base.push(".unreadable");
    let mut dest = PathBuf::from(&base);
    let mut n = 0;
    while dest.try_exists()? {
        n += 1;
        let mut name = base.clone();
        name.push(format!(".{n}"));
        dest = PathBuf::from(name);
    }
    fs::rename(path, &dest)?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use tempfile::NamedTempFile;

    /// 暗号化ファイル形式の互換性テスト。
    /// ciphertext は openssl で独立に生成したもの:
    ///   openssl enc -aes-256-cbc -K 000102..1f -iv 101112..1f -in plaintext.bin
    /// (plaintext は bincode 1.x で vec![("渡し", 3u32)] をシリアライズしたもの)
    /// aes / cbc / v2_codec を変更しても既存ユーザーのファイルが読めることを保証する。
    #[test]
    fn test_read_v2_golden_file() {
        let key: Vec<u8> = (0u8..32).collect();
        let iv: Vec<u8> = (16u8..32).collect();
        let ciphertext =
            hex_decode("530d5dd2edab269f0ec23ce97d082377055519b5e024b294e7d9e13881d1703e");
        let mut data = Vec::new();
        data.extend_from_slice(V2_MAGIC);
        data.extend_from_slice(&iv);
        data.extend_from_slice(&ciphertext);

        let tmpfile = NamedTempFile::new().unwrap();
        fs::write(tmpfile.path(), &data).unwrap();
        let got = read_user_stats_file_v2(tmpfile.path().to_str().unwrap(), &key).unwrap();
        assert_eq!(got, vec![("渡し".to_string(), 3_u32)]);

        // 同じ key/iv で暗号化すると同じ ciphertext になること
        let enc = Aes256CbcEnc::new_from_slices(&key, &iv)
            .unwrap()
            .encrypt_padded_vec::<Pkcs7>(&v2_codec::encode_stats(&got));
        assert_eq!(enc, ciphertext);
    }

    fn hex_decode(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn test_write() {
        let tmpfile = NamedTempFile::new().unwrap();
        let path = tmpfile.path().to_str().unwrap().to_string();
        let wc: FxHashMap<String, u32> = [("渡し".to_string(), 3_u32)].into_iter().collect();
        write_user_stats_file(&path, &wc).unwrap();
        let mut buf = String::new();
        File::open(path).unwrap().read_to_string(&mut buf).unwrap();
        assert_eq!(buf, "渡し 3\n");
    }

    #[test]
    fn test_v2_roundtrip() {
        let tmpfile = NamedTempFile::new().unwrap();
        let path = tmpfile.path().to_str().unwrap().to_string();

        let key = [0x42u8; 32]; // 256-bit key
        let mut wc: FxHashMap<String, u32> = FxHashMap::default();
        wc.insert("渡し/わたし".to_string(), 3);
        wc.insert("互換/ごかん".to_string(), 5);

        write_user_stats_file_v2(&path, &key, &wc).unwrap();
        let result = read_user_stats_file_v2(&path, &key).unwrap();

        let result_map: FxHashMap<String, u32> = result.into_iter().collect();
        assert_eq!(result_map, wc);
    }

    #[test]
    fn test_v2_not_readable_as_text() {
        let tmpfile = NamedTempFile::new().unwrap();
        let path = tmpfile.path().to_str().unwrap().to_string();

        let key = [0x42u8; 32];
        let mut wc: FxHashMap<String, u32> = FxHashMap::default();
        wc.insert("渡し/わたし".to_string(), 3);

        write_user_stats_file_v2(&path, &key, &wc).unwrap();

        // v2 ファイルがテキストとして読めないことを確認
        let data = fs::read(&path).unwrap();
        assert_eq!(&data[..4], V2_MAGIC);
        // テキスト形式の v1 ではないことを確認
        let text_result = String::from_utf8(data);
        assert!(
            text_result.is_err() || !text_result.unwrap().contains("渡し"),
            "Encrypted file should not contain plaintext"
        );
    }

    #[test]
    fn test_v2_wrong_key_fails() {
        let tmpfile = NamedTempFile::new().unwrap();
        let path = tmpfile.path().to_str().unwrap().to_string();

        let key = [0x42u8; 32];
        let wrong_key = [0x43u8; 32];
        let mut wc: FxHashMap<String, u32> = FxHashMap::default();
        wc.insert("渡し/わたし".to_string(), 3);

        write_user_stats_file_v2(&path, &key, &wc).unwrap();
        let result = read_user_stats_file_v2(&path, &wrong_key);
        assert!(result.is_err(), "Wrong key should fail");
    }

    #[test]
    fn test_v2_empty_hashmap() {
        let tmpfile = NamedTempFile::new().unwrap();
        let path = tmpfile.path().to_str().unwrap().to_string();

        let key = [0x42u8; 32];
        let wc: FxHashMap<String, u32> = FxHashMap::default();

        write_user_stats_file_v2(&path, &key, &wc).unwrap();
        let result = read_user_stats_file_v2(&path, &key).unwrap();
        assert!(result.is_empty(), "Empty hashmap should roundtrip as empty");
    }

    #[test]
    fn test_v2_large_dataset() {
        let tmpfile = NamedTempFile::new().unwrap();
        let path = tmpfile.path().to_str().unwrap().to_string();

        let key = [0x42u8; 32];
        let mut wc: FxHashMap<String, u32> = FxHashMap::default();
        for i in 0..10_000 {
            wc.insert(format!("単語{}/たんご{}", i, i), i as u32);
        }

        write_user_stats_file_v2(&path, &key, &wc).unwrap();
        let result = read_user_stats_file_v2(&path, &key).unwrap();

        let result_map: FxHashMap<String, u32> = result.into_iter().collect();
        assert_eq!(result_map.len(), 10_000);
        assert_eq!(result_map, wc);
    }

    #[test]
    fn test_dict_v2_roundtrip() {
        let tmpfile = NamedTempFile::new().unwrap();
        let path = tmpfile.path().to_str().unwrap().to_string();

        let key = [0x42u8; 32];
        let mut dict: FxHashMap<String, Vec<String>> = FxHashMap::default();
        dict.insert(
            "ごかん".to_string(),
            vec!["互換".to_string(), "五感".to_string()],
        );
        dict.insert("わたし".to_string(), vec!["渡し".to_string()]);

        write_user_dict_v2(&path, &key, &dict).unwrap();
        let result = read_user_dict_v2(&path, &key).unwrap();

        assert_eq!(result, dict);
    }

    #[test]
    fn test_dict_v2_empty() {
        let tmpfile = NamedTempFile::new().unwrap();
        let path = tmpfile.path().to_str().unwrap().to_string();

        let key = [0x42u8; 32];
        let dict: FxHashMap<String, Vec<String>> = FxHashMap::default();

        write_user_dict_v2(&path, &key, &dict).unwrap();
        let result = read_user_dict_v2(&path, &key).unwrap();

        assert!(result.is_empty());
    }

    #[test]
    fn test_v2_invalid_key_length() {
        let tmpfile = NamedTempFile::new().unwrap();
        let path = tmpfile.path().to_str().unwrap().to_string();

        let short_key = [0x42u8; 16];
        let wc: FxHashMap<String, u32> = FxHashMap::default();

        let result = write_user_stats_file_v2(&path, &short_key, &wc);
        assert!(result.is_err(), "Short key should be rejected");
    }
}
