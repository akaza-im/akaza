//! 本物の GNOME Keyring に鍵を預けて、学習データを読み書きできることを確かめる。
//!
//! 専用の D-Bus と一時ディレクトリを使うので、普段使っている保管庫には触らない。

use std::fs;
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use dbus::Path as DBusPath;
use dbus::arg::{RefArg, Variant};
use dbus::blocking::Connection;
use tempfile::TempDir;

use akaza_user_data::{UserDataStore, find_key};
use libakaza::config::EncryptionKeyStorage::{File, SecretService};
use libakaza::graph::candidate::Candidate;
use libakaza::user_side_data::encryption_key::KEY_FILE;
use libakaza::user_side_data::user_stats_utils::{read_user_stats_file_v2, write_user_entries_v2};

const PASSWORD: &str = "password";

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// ログインしたときと同じように、パスワードを渡して起動する。保管庫がなければ作られる
fn start_keyring() -> Daemon {
    let mut child = Command::new("gnome-keyring-daemon")
        .args(["--foreground", "--unlock", "--components=secrets"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(PASSWORD.as_bytes()).unwrap();
    Daemon(child)
}

/// 既定の保管庫をロックするか、パスワードを渡して開く
fn set_locked(locked: bool) {
    let connection = Connection::new_session().unwrap();
    let service = connection.with_proxy(
        "org.freedesktop.secrets",
        "/org/freedesktop/secrets",
        Duration::from_secs(5),
    );
    let interface = "org.freedesktop.Secret.Service";
    let (collection,): (DBusPath,) = service
        .method_call(interface, "ReadAlias", ("default",))
        .unwrap();
    if locked {
        let (locked, _): (Vec<DBusPath>, DBusPath) = service
            .method_call(interface, "Lock", (vec![collection],))
            .unwrap();
        assert_eq!(locked.len(), 1);
    } else {
        let (_, session): (Variant<Box<dyn RefArg>>, DBusPath) = service
            .method_call(interface, "OpenSession", ("plain", Variant("")))
            .unwrap();
        let password = (session, Vec::<u8>::new(), PASSWORD.as_bytes(), "text/plain");
        let () = service
            .method_call(
                "org.gnome.keyring.InternalUnsupportedGuiltRiddenInterface",
                "UnlockWithMasterPassword",
                (collection, password),
            )
            .unwrap();
    }
}

/// 保管庫ができて、使えるようになったか
fn is_keyring_ready() -> bool {
    let connection = Connection::new_session().unwrap();
    let service = connection.with_proxy(
        "org.freedesktop.secrets",
        "/org/freedesktop/secrets",
        Duration::from_secs(5),
    );
    let result: Result<(DBusPath,), dbus::Error> =
        service.method_call("org.freedesktop.Secret.Service", "ReadAlias", ("default",));
    result.is_ok_and(|(collection,)| &*collection != "/")
}

fn wait_until(condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out");
        thread::sleep(Duration::from_millis(50));
    }
}

fn learned_words(store: &UserDataStore) -> usize {
    store.user_data().lock().unwrap().unigram_len()
}

#[test]
#[ignore = "gnome-keyring と dbus-daemon が必要。--ignored で実行"]
fn test_gnome_keyring() {
    let home = TempDir::new().unwrap();
    let home = home.path();
    let bus = format!("unix:path={}", home.join("bus").display());
    // SAFETY: このファイルのテストは 1 つだけで、ほかのスレッドはまだない
    unsafe {
        for (name, dir) in [
            ("HOME", ""),
            ("XDG_DATA_HOME", "data"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_CACHE_HOME", "cache"),
            ("XDG_RUNTIME_DIR", "runtime"),
        ] {
            fs::create_dir_all(home.join(dir)).unwrap();
            std::env::set_var(name, home.join(dir));
        }
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &bus);
        // パスワードを尋ねる画面を出そうとしても、出せないようにする
        std::env::remove_var("DISPLAY");
        std::env::remove_var("WAYLAND_DISPLAY");
    }
    let _bus = Daemon(
        Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--nopidfile"])
            .arg(format!("--address={bus}"))
            .spawn()
            .unwrap(),
    );
    wait_until(|| home.join("bus").exists());

    // 鍵ファイルを使っていた環境
    let dir = home.join("data/akaza");
    let old_key = [1; 32];
    let stats = dir.join("unigram.v2.bin");
    let stats = stats.to_str().unwrap();
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join(KEY_FILE), old_key).unwrap();
    write_user_entries_v2(stats, &old_key, &[("私/わたし".to_string(), 3)]).unwrap();

    let _keyring = start_keyring();
    // 先に問い合わせると、D-Bus が別の gnome-keyring-daemon を起動してしまう
    wait_until(|| home.join("runtime/keyring/control").exists());
    wait_until(is_keyring_ready);
    set_locked(true);

    // ロックされている間は、学習データに触らない
    let store = UserDataStore::start(SecretService).unwrap();
    thread::sleep(Duration::from_secs(1));
    assert_eq!(learned_words(&store), 0);
    assert!(read_user_stats_file_v2(stats, &old_key).is_ok());

    // 開いたら、鍵を作って学習データを移し、学習を始める
    set_locked(false);
    wait_until(|| learned_words(&store) == 1);
    let key = find_key(SecretService).unwrap().unwrap();
    assert_ne!(key, old_key);
    store
        .user_data()
        .lock()
        .unwrap()
        .record_entries(&[Candidate::new("なまえ", "名前", 0.0)]);
    drop(store);
    assert_eq!(read_user_stats_file_v2(stats, &key).unwrap().len(), 2);

    // 次の起動で鍵ファイルを消す
    let store = UserDataStore::start(SecretService).unwrap();
    wait_until(|| learned_words(&store) == 2);
    assert!(!dir.join(KEY_FILE).exists());
    drop(store);

    // 設定を戻すと、鍵ファイルに戻る
    let store = UserDataStore::start(File).unwrap();
    wait_until(|| learned_words(&store) == 2);
    assert_eq!(fs::read(dir.join(KEY_FILE)).unwrap(), key);
}
