//! 辞書キャッシュを子プロセスで作る。
//!
//! 辞書の読み込みとキャッシュの構築は、一時的に数百 MB のヒープを使う。IME のような常駐プロセスの
//! 中で行うと、解放した領域がアロケータに残り、プロセスが終わるまで OS に返らない。子プロセスで
//! 作れば、終了と同時にすべて返る。
//!
//! 子プロセスは、自分自身の実行ファイルを同じ引数で起動し直したもの。環境変数で子であることを伝え、
//! [`init`] が子としての処理を引き受ける。設計の経緯は `docs/adr/0006-build-dict-cache-in-child-process.md`。

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use log::{error, info};

use crate::dict::system_dicts::{DictSources, SystemDicts};

const CHILD_ENV: &str = "AKAZA_DICT_CACHE_PROCESS";

/// 子プロセスの起動のしかた。設定されていないときは、子プロセスを使わない。
///
/// [`init`] を呼んでいない実行ファイルを起動し直しても、キャッシュは作られず、アプリケーションが
/// もう 1 つ動き出してしまう。
static LAUNCHER: OnceLock<Launcher> = OnceLock::new();

enum Launcher {
    /// 自分自身を同じ引数で起動し直す
    CurrentExe,
    /// 専用の実行ファイルを引数なしで起動する
    Helper(PathBuf),
}

/// 辞書キャッシュを子プロセスで作れるようにする。
///
/// `main` の先頭、ロガーを設定した直後に呼ぶ。通常の起動ではすぐに戻る。キャッシュ作成用の
/// 子プロセスとして起動されていた場合は、キャッシュを作って**プロセスを終了する**。
///
/// 呼ばなかった場合、キャッシュは呼び出し元のプロセス内で作られる。
pub fn init() {
    if std::env::var_os(CHILD_ENV).is_none() {
        let _ = LAUNCHER.set(Launcher::CurrentExe);
        return;
    }
    match run_child() {
        Ok(()) => std::process::exit(0),
        Err(err) => {
            error!("Cannot build dictionary cache: {err:?}");
            std::process::exit(1);
        }
    }
}

/// 辞書キャッシュを、専用の実行ファイルで作れるようにする。
///
/// ほかのアプリケーションに読み込まれるライブラリのように、`main` で [`init`] を呼べないときに使う。
/// `path` の実行ファイルは、`main` の先頭で [`init`] を呼ぶこと。
pub fn init_with_helper(path: PathBuf) {
    let _ = LAUNCHER.set(Launcher::Helper(path));
}

fn run_child() -> Result<()> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let sources: DictSources = serde_saphyr::from_str(&input)?;
    SystemDicts::build_cache(&sources)
}

/// キャッシュを作っている子プロセス
///
/// drop しても子プロセスは止まらず、キャッシュを作り終えるまで動き続ける。
pub struct CacheProcess {
    child: Child,
}

impl CacheProcess {
    /// 終わっていれば `Some` を返す。終わるのを待たない。失敗していたらエラーを返す。
    pub fn try_wait(&mut self) -> Result<Option<()>> {
        self.child.try_wait()?.map(check_status).transpose()
    }

    /// 終わるまで待つ
    pub(crate) fn wait(mut self) -> Result<()> {
        check_status(self.child.wait()?)
    }
}

fn check_status(status: ExitStatus) -> Result<()> {
    if !status.success() {
        bail!("Dictionary cache process failed: {status}");
    }
    Ok(())
}

/// 子プロセスでキャッシュを作り始める。
///
/// [`init`] も [`init_with_helper`] も呼ばれていないときは何もせず `Ok(None)` を返す。
pub(crate) fn spawn(sources: &DictSources) -> Result<Option<CacheProcess>> {
    let Some(launcher) = LAUNCHER.get() else {
        return Ok(None);
    };

    let request = serde_saphyr::to_string(sources)?;

    // 標準出力は引き継がない。akaza-server のように、プロトコルの通信に使うプロセスがあるため。
    let mut command = match launcher {
        Launcher::CurrentExe => {
            let mut command = Command::new(std::env::current_exe()?);
            command.args(std::env::args_os().skip(1));
            command
        }
        Launcher::Helper(path) => Command::new(path),
    };
    let mut child = command
        .env(CHILD_ENV, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .context("Cannot spawn dictionary cache process")?;
    info!("Building dictionary cache in process {}", child.id());

    // stdin はここで drop して閉じる。書き込みに失敗したら、子プロセスも入力を読めずに失敗する。
    // そのときも終了は必ず待つ。
    let written = child
        .stdin
        .take()
        .context("Cannot open stdin of dictionary cache process")
        .and_then(|mut stdin| Ok(stdin.write_all(request.as_bytes())?));
    if let Err(err) = written {
        child.wait()?;
        return Err(err);
    }
    Ok(Some(CacheProcess { child }))
}
