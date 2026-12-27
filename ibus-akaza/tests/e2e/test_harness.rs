use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use libakaza::lm::base::SystemUnigramLM;
use libakaza::lm::system_bigram::MarisaSystemBigramLMBuilder;
use libakaza::lm::system_unigram_lm::MarisaSystemUnigramLMBuilder;
use tempfile::TempDir;

use super::ibus_client::IBusClient;

/// ibus-daemon やエンジンの準備ができるまで待つ上限
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
/// キー入力の結果が届くまで待つ上限
const RECEIVE_TIMEOUT: Duration = Duration::from_secs(5);

/// テスト用の辞書とモデル: (よみ, [(表層, コスト)])
///
/// 配布しているモデルは大きく、更新のたびに変換結果も変わりうる。ここで確かめたいのは
/// IBus とのやりとりなので、結果の決まった小さいモデルを使う。
/// 配布モデルの変換精度は `make evaluate` で確かめる。
const WORDS: &[(&str, &[(&str, f32)])] = &[
    ("わたし", &[("私", 1.0)]),
    ("の", &[("の", 0.5)]),
    ("なまえ", &[("名前", 1.0)]),
    ("は", &[("は", 0.5)]),
    ("なかの", &[("中野", 1.0)]),
    ("です", &[("です", 0.5)]),
    ("きしゃ", &[("記者", 1.0), ("汽車", 1.2)]),
];

/// テスト用の bigram: (前の単語, 次の単語, コスト)。ここにない組は [`DEFAULT_EDGE_COST`] になる
const BIGRAMS: &[(&str, &str, f32)] = &[("の/の", "汽車/きしゃ", 0.1)];
const DEFAULT_EDGE_COST: f32 = 1.0;

/// 専用の ibus-daemon と、そこにつないだクライアント
///
/// ibus-akaza は、実際の利用時と同じく component の XML を見た ibus-daemon が起動する。
pub struct IBusTestHarness {
    // フィールドは宣言順に drop される。daemon を止める前にクライアントを片付ける
    client: Option<IBusClient>,
    daemons: Vec<Daemon>,
    dir: TempDir,
}

/// プロセスグループごと止めるプロセス。ibus-daemon が起動した ibus-akaza も一緒に止まる
struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{}", self.0.id())])
            .status();
        let _ = self.0.wait();
    }
}

impl IBusTestHarness {
    pub fn start() -> Self {
        Self::start_with(|_| Ok(()))
    }

    /// `config` を config.yml に書いてから起動する
    pub fn start_with_config(config: &str) -> Self {
        Self::start_inner(Some(config), |_| Ok(()))
    }

    /// `prepare` でユーザーのデータディレクトリ (`~/.local/share/akaza` にあたる) に
    /// ファイルを置いてから起動する
    pub fn start_with(prepare: impl FnOnce(&Path) -> Result<()>) -> Self {
        Self::start_inner(None, prepare)
    }

    /// [`Self::start_with_config`] と [`Self::start_with`] の両方を行う
    pub fn start_with_config_and(config: &str, prepare: impl FnOnce(&Path) -> Result<()>) -> Self {
        Self::start_inner(Some(config), prepare)
    }

    fn start_inner(config: Option<&str>, prepare: impl FnOnce(&Path) -> Result<()>) -> Self {
        let mut harness = IBusTestHarness {
            client: None,
            daemons: Vec::new(),
            dir: tempfile::tempdir().unwrap(),
        };
        if let Err(err) = harness.setup(config, prepare) {
            panic!("Cannot set up IBus: {err:?}");
        }
        harness
    }

    fn setup(
        &mut self,
        config: Option<&str>,
        prepare: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<()> {
        let dir = self.dir.path().to_path_buf();
        install_data(&self.data_dir())?;
        prepare(&self.data_dir())?;
        install_component(&dir.join("component"))?;
        for name in ["config", "cache", "runtime", "empty"] {
            fs::create_dir(dir.join(name))?;
        }
        if let Some(config) = config {
            fs::create_dir(dir.join("config/akaza"))?;
            fs::write(dir.join("config/akaza/config.yml"), config)?;
        }

        let session_bus = format!("unix:path={}", dir.join("session-bus").display());
        self.spawn(
            Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--nopidfile"])
                .arg(format!("--address={session_bus}")),
        )?;
        wait_for_file(&dir.join("session-bus"))?;

        let ibus_socket = dir.join("ibus");
        let ibus_address = format!("unix:path={}", ibus_socket.display());
        self.spawn(
            Command::new("ibus-daemon")
                .args(["--panel=disable", "--config=disable"])
                .args(["--emoji-extension=disable", "--cache=none"])
                .arg(format!("--address={ibus_address}"))
                .env("DBUS_SESSION_BUS_ADDRESS", session_bus)
                .env("IBUS_COMPONENT_PATH", dir.join("component"))
                .env("GSETTINGS_BACKEND", "memory")
                .env("HOME", &dir)
                .env("XDG_DATA_HOME", dir.join("data"))
                .env("XDG_CONFIG_HOME", dir.join("config"))
                .env("XDG_CACHE_HOME", dir.join("cache"))
                .env("XDG_RUNTIME_DIR", dir.join("runtime"))
                // システムにある SKK 辞書やモデルを読ませない
                .env("XDG_DATA_DIRS", dir.join("empty"))
                .env_remove("DISPLAY")
                .env_remove("WAYLAND_DISPLAY"),
        )?;
        wait_for_file(&ibus_socket)?;

        let client = IBusClient::connect(&ibus_address)?;
        wait_for_engine(&client)?;
        self.client = Some(client);
        Ok(())
    }

    /// 出力をログファイルに向け、新しいプロセスグループで起動する
    fn spawn(&mut self, command: &mut Command) -> Result<()> {
        let name = command.get_program().to_string_lossy().into_owned();
        let log = File::create(self.dir.path().join(format!("{name}.log")))?;
        let child = command
            .stdout(log.try_clone()?)
            .stderr(log)
            .process_group(0)
            .spawn()
            .with_context(|| format!("Cannot start {name}"))?;
        self.daemons.push(Daemon(child));
        Ok(())
    }

    /// ユーザーのデータディレクトリ (`~/.local/share/akaza` にあたる)
    pub fn data_dir(&self) -> PathBuf {
        self.dir.path().join("data/akaza")
    }

    pub fn client(&self) -> &IBusClient {
        self.client.as_ref().unwrap()
    }

    /// キーを 1 つ送る。IME がキーを消費したら true を返す。キー名は `ibus_keyval_from_name` のもの
    pub fn send_key(&self, name: &str) -> bool {
        self.client().send_key(name)
    }

    /// IME が消費するはずのキーを 1 つ送る
    pub fn press(&self, name: &str) {
        assert!(self.send_key(name), "IME did not handle the key: {name}");
    }

    /// Ctrl を押しながら、IME が消費するはずのキーを 1 つ送る
    pub fn press_with_ctrl(&self, name: &str) {
        let handled = self
            .client()
            .send_key_with_modifiers(name, akaza_session::key::CONTROL_MASK);
        assert!(handled, "IME did not handle the key: Ctrl+{name}");
    }

    /// 英字を 1 文字ずつ打つ
    pub fn type_text(&self, text: &str) {
        for ch in text.chars() {
            self.press(&ch.to_string());
        }
    }

    /// これまでに確定した文字列の全体を確かめる
    #[track_caller]
    pub fn assert_committed(&self, expected: &str) {
        let received = self
            .client()
            .wait_until(RECEIVE_TIMEOUT, |it| it.committed == expected);
        assert_eq!(received.committed, expected, "committed text");
    }

    /// 表示中の未確定文字列を確かめる
    #[track_caller]
    pub fn assert_preedit(&self, expected: &str) {
        let received = self
            .client()
            .wait_until(RECEIVE_TIMEOUT, |it| it.preedit == expected);
        assert_eq!(received.preedit, expected, "preedit text");
    }
}

impl Drop for IBusTestHarness {
    fn drop(&mut self) {
        // 失敗したときは、一時ディレクトリが消える前にログを出す
        if thread::panicking() {
            for name in ["dbus-daemon.log", "ibus-daemon.log"] {
                let log = fs::read(self.dir.path().join(name)).unwrap_or_default();
                eprintln!("==== {name}\n{}", String::from_utf8_lossy(&log));
            }
        }
    }
}

pub fn wait_for_file(path: &Path) -> Result<()> {
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    while !path.exists() {
        if Instant::now() >= deadline {
            bail!("Timed out waiting for {}", path.display());
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// エンジンがキーを受け取れるようになるまで待つ
///
/// 辞書キャッシュを作っている間、エンジンがキーをアプリケーションに素通しすることがある。
/// ひらがなモードへの切り替えは最初の状態を変えないので、これを消費するかどうかで見分ける。
fn wait_for_engine(client: &IBusClient) -> Result<()> {
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    while !client.send_key("Henkan") {
        if Instant::now() >= deadline {
            bail!("Timed out waiting for the engine to accept keys");
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// ローマ字表とキーマップはリポジトリのものを使い、辞書とモデルは `WORDS` から作る
fn install_data(akaza_dir: &Path) -> Result<()> {
    let model_dir = akaza_dir.join("model/default");
    fs::create_dir_all(&model_dir)?;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for name in ["romkan", "keymap"] {
        symlink(repo.join(name).canonicalize()?, akaza_dir.join(name))?;
    }

    let path = |name: &str| model_dir.join(name).to_string_lossy().into_owned();
    let mut dict = String::from(";; okuri-ari entries.\n;; okuri-nasi entries.\n");
    let mut unigram = MarisaSystemUnigramLMBuilder::default();
    for (yomi, surfaces) in WORDS {
        dict += &format!("{yomi} /");
        for (surface, cost) in *surfaces {
            dict += &format!("{surface}/");
            unigram.add(&format!("{surface}/{yomi}"), *cost);
        }
        dict += "\n";
    }
    fs::write(path("SKK-JISYO.akaza"), dict)?;
    unigram.set_total_words(1000).set_unique_words(100);
    unigram.save(&path("unigram.model"))?;

    let ids = unigram.build()?.as_hash_map();
    let mut bigram = MarisaSystemBigramLMBuilder::default();
    bigram.set_default_edge_cost(DEFAULT_EDGE_COST);
    for (word1, word2, cost) in BIGRAMS {
        bigram.add(ids[*word1].0, ids[*word2].0, *cost);
    }
    bigram.save(&path("bigram.model"))?;
    Ok(())
}

/// インストール時と同じ akaza.xml.in から、テスト用のバイナリを指す component を作る
fn install_component(component_dir: &Path) -> Result<()> {
    fs::create_dir(component_dir)?;
    let template = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("akaza.xml.in");
    let xml = fs::read_to_string(template)?
        // 失敗したときに調べられるように、ログを詳しくする
        .replace(
            "@BINARY@",
            concat!(env!("CARGO_BIN_EXE_ibus-akaza"), " -vv"),
        )
        .replace("@DATADIR@", "/usr/share");
    fs::write(component_dir.join("akaza.xml"), xml)?;
    Ok(())
}
