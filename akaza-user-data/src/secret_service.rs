//! Secret Service (`org.freedesktop.secrets`) の必要な部分だけを使うクライアント。
//!
//! パスワードを尋ねる画面を出さないために、`Prompt` は呼ばない。
//! 仕様: <https://specifications.freedesktop.org/secret-service/latest/>

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use dbus::Path;
use dbus::arg::{PropMap, RefArg, Variant};
use dbus::blocking::stdintf::org_freedesktop_dbus::Properties;
use dbus::blocking::{Connection, Proxy};

use crate::key::{KeyLookup, KeyStore};

const SERVICE: &str = "org.freedesktop.secrets";
const SERVICE_PATH: &str = "/org/freedesktop/secrets";
const SERVICE_INTERFACE: &str = "org.freedesktop.Secret.Service";
const COLLECTION_INTERFACE: &str = "org.freedesktop.Secret.Collection";
const ITEM_INTERFACE: &str = "org.freedesktop.Secret.Item";

/// 応答しない保管庫を待ち続けないための上限
const TIMEOUT: Duration = Duration::from_secs(2);

const LABEL: &str = "Akaza の学習データの暗号鍵";
const ATTRIBUTES: [(&str, &str); 2] = [
    ("application", "akaza"),
    ("purpose", "user-data-encryption"),
];

/// (セッション, パラメータ, 値, 値の種類)
type Secret = (Path<'static>, Vec<u8>, Vec<u8>, String);

pub(crate) struct SecretService;

impl KeyStore for SecretService {
    fn get(&self) -> Result<KeyLookup> {
        Client::connect()?.get()
    }

    fn set(&self, key: &[u8]) -> Result<()> {
        Client::connect()?.set(key)
    }
}

struct Client {
    connection: Connection,
    session: Path<'static>,
}

impl Client {
    fn connect() -> Result<Self> {
        let connection = Connection::new_session().context("Cannot connect to D-Bus")?;
        // 値は D-Bus の中を平文で流れる。セッションバスには同じユーザーしかつなげず、
        // そこから読めるプログラムは、保管庫から直接読むこともできる
        let (_, session): (Variant<Box<dyn RefArg>>, Path<'static>) =
            proxy(&connection, SERVICE_PATH.into())
                .method_call(SERVICE_INTERFACE, "OpenSession", ("plain", Variant("")))
                .context("Secret Service is not available")?;
        Ok(Self {
            connection,
            session,
        })
    }

    fn get(&self) -> Result<KeyLookup> {
        let (unlocked, locked): (Vec<Path<'static>>, Vec<Path<'static>>) =
            self.service().method_call(
                SERVICE_INTERFACE,
                "SearchItems",
                (HashMap::from(ATTRIBUTES),),
            )?;
        let item = match (unlocked.into_iter().next(), locked.into_iter().next()) {
            (Some(item), _) => item,
            (None, Some(item)) => {
                if !self.unlock_silently(&item)? {
                    return Ok(KeyLookup::Locked);
                }
                item
            }
            (None, None) => return Ok(KeyLookup::Missing),
        };
        let (secret,): (Secret,) = proxy(&self.connection, item).method_call(
            ITEM_INTERFACE,
            "GetSecret",
            (&self.session,),
        )?;
        Ok(KeyLookup::Found(decode_hex(&secret.2)?))
    }

    fn set(&self, key: &[u8]) -> Result<()> {
        let (collection,): (Path<'static>,) =
            self.service()
                .method_call(SERVICE_INTERFACE, "ReadAlias", ("default",))?;
        if is_none(&collection) {
            bail!("There is no default keyring");
        }
        let locked: bool =
            proxy(&self.connection, collection.clone()).get(COLLECTION_INTERFACE, "Locked")?;
        if locked && !self.unlock_silently(&collection)? {
            bail!("The default keyring is locked");
        }

        let attributes: HashMap<String, String> = ATTRIBUTES
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        let mut properties = PropMap::new();
        properties.insert(
            format!("{ITEM_INTERFACE}.Label"),
            Variant(Box::new(LABEL.to_string())),
        );
        properties.insert(
            format!("{ITEM_INTERFACE}.Attributes"),
            Variant(Box::new(attributes)),
        );
        let secret: Secret = (
            self.session.clone(),
            Vec::new(),
            encode_hex(key).into_bytes(),
            "text/plain".to_string(),
        );
        let replace = true;
        let (item, _prompt): (Path<'static>, Path<'static>) = proxy(&self.connection, collection)
            .method_call(
            COLLECTION_INTERFACE,
            "CreateItem",
            (properties, secret, replace),
        )?;
        if is_none(&item) {
            bail!("The keyring requires a confirmation to store the key");
        }
        Ok(())
    }

    /// 画面を出さずに開ければ `true` を返す。
    ///
    /// 保管庫のパスワードが空なら、ここで開く。そうでなければ `Prompt` のパスが返るが、使わない。
    fn unlock_silently(&self, path: &Path<'static>) -> Result<bool> {
        let (unlocked, _prompt): (Vec<Path<'static>>, Path<'static>) =
            self.service()
                .method_call(SERVICE_INTERFACE, "Unlock", (vec![path],))?;
        Ok(unlocked.contains(path))
    }

    fn service(&self) -> Proxy<'static, &Connection> {
        proxy(&self.connection, SERVICE_PATH.into())
    }
}

fn proxy<'a>(connection: &'a Connection, path: Path<'static>) -> Proxy<'static, &'a Connection> {
    connection.with_proxy(SERVICE, path, TIMEOUT)
}

/// Secret Service は、値がないことを `/` で表す
fn is_none(path: &Path) -> bool {
    &**path == "/"
}

fn encode_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|it| format!("{it:02x}")).collect()
}

fn decode_hex(hex: &[u8]) -> Result<Vec<u8>> {
    // 値そのものは秘密なので、エラーに含めない
    hex.chunks(2)
        .map(|it| {
            let digits = str::from_utf8(it).ok().filter(|_| it.len() == 2);
            digits
                .filter(|it| it.bytes().all(|b| b.is_ascii_hexdigit()))
                .and_then(|it| u8::from_str_radix(it, 16).ok())
                .context("The key in the keyring is not a hex string")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hex() {
        let bytes: Vec<u8> = (0..=255).collect();
        assert_eq!(decode_hex(encode_hex(&bytes).as_bytes()).unwrap(), bytes);
        for invalid in ["0", "0g", "+1", "あ"] {
            assert!(decode_hex(invalid.as_bytes()).is_err(), "{invalid}");
        }
    }
}
