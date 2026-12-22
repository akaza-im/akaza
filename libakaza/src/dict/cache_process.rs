//! 辞書キャッシュを子プロセスで作る。
//!
//! 辞書の読み込みとキャッシュの構築は、一時的に数百 MB のヒープを使う。IME のような常駐プロセスの
//! 中で行うと、解放した領域がアロケータに残り、プロセスが終わるまで OS に返らない。子プロセスで
//! 作れば、終了と同時にすべて返る。
//!
//! 子プロセスは、自分自身の実行ファイルを同じ引数で起動し直したもの。環境変数で子であることを伝え、
//! [`init`] が子としての処理を引き受ける。設計の経緯は `docs/adr/0006-build-dict-cache-in-child-process.md`。

use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use log::{error, info};
use serde::{Deserialize, Serialize};

use crate::config::DictConfig;
use crate::dict::system_dicts::SystemDicts;

const CHILD_ENV: &str = "AKAZA_DICT_CACHE_PROCESS";

/// [`init`] が呼ばれたか。呼ばれていない実行ファイルを起動し直しても、キャッシュは作られず、
/// アプリケーションがもう 1 つ動き出してしまう。
static INITIALIZED: AtomicBool = AtomicBool::new(false);

/// 子プロセスに標準入力で渡す内容
#[derive(Serialize, Deserialize)]
struct Request {
    normal: Vec<DictConfig>,
    single_term: Vec<DictConfig>,
}

/// 辞書キャッシュを子プロセスで作れるようにする。
///
/// `main` の先頭、ロガーを設定した直後に呼ぶ。通常の起動ではすぐに戻る。キャッシュ作成用の
/// 子プロセスとして起動されていた場合は、キャッシュを作って**プロセスを終了する**。
///
/// 呼ばなかった場合、キャッシュは呼び出し元のプロセス内で作られる。
pub fn init() {
    if std::env::var_os(CHILD_ENV).is_none() {
        INITIALIZED.store(true, Ordering::Relaxed);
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

fn run_child() -> Result<()> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let request: Request = serde_saphyr::from_str(&input)?;
    SystemDicts::load_or_build_cache(&request.normal, &request.single_term)?;
    Ok(())
}

/// 子プロセスでキャッシュを作り、終了を待つ。
///
/// [`init`] が呼ばれていないときは何もせず `Ok(false)` を返す。
pub(crate) fn build_cache(normal: &[DictConfig], single_term: &[DictConfig]) -> Result<bool> {
    if !INITIALIZED.load(Ordering::Relaxed) {
        return Ok(false);
    }

    let request = serde_saphyr::to_string(&Request {
        normal: normal.to_vec(),
        single_term: single_term.to_vec(),
    })?;

    // 標準出力は引き継がない。akaza-server のように、プロトコルの通信に使うプロセスがあるため。
    let mut child = Command::new(std::env::current_exe()?)
        .args(std::env::args_os().skip(1))
        .env(CHILD_ENV, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .context("Cannot spawn dictionary cache process")?;
    info!("Building dictionary cache in process {}", child.id());

    // stdin はここで drop して閉じる。書き込みに失敗しても、子プロセスの終了は必ず待つ。
    let written = child
        .stdin
        .take()
        .context("Cannot open stdin of dictionary cache process")
        .and_then(|mut stdin| Ok(stdin.write_all(request.as_bytes())?));
    let status = child.wait()?;
    if !status.success() {
        bail!("Dictionary cache process failed: {status}");
    }
    written?;
    Ok(true)
}
