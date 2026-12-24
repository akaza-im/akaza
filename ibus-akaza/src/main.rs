#![allow(non_upper_case_globals)]

use std::ffi::{CStr, c_char, c_void};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::{Arc, Mutex};
use std::{fs::OpenOptions, thread, time};

use anyhow::Result;
use clap::Parser;
use log::{error, info, warn};

use ibus_sys::core::{ibus_main, ibus_quit, to_gboolean};
use ibus_sys::engine::IBusEngine;
use ibus_sys::glib::{g_timeout_add, gboolean, gchar, gpointer, guint};
use libakaza::config::Config;
use libakaza::dict::cache_process;
use libakaza::user_side_data::encryption_key::load_or_create_default_encryption_key;
use libakaza::user_side_data::user_data::UserData;

use akaza_session::user_dict::add_default_user_dict;
use ibus_akaza_lib::data_dir;
use ibus_akaza_lib::engine_host::{EngineHost, Progress};
use ibus_akaza_lib::wrapper_bindings::{ibus_akaza_init, ibus_akaza_set_callback};

unsafe extern "C" fn process_key_event(
    context: *mut c_void,
    engine: *mut IBusEngine,
    keyval: guint,
    keycode: guint,
    modifiers: guint,
) -> bool {
    unsafe {
        if context.is_null() {
            error!("process_key_event: context is null");
            return false;
        }
        let context_ref = &mut *(context as *mut EngineHost);
        context_ref.process_key_event(engine, keyval, keycode, modifiers)
    }
}

unsafe extern "C" fn candidate_clicked(
    context: *mut c_void,
    engine: *mut IBusEngine,
    index: guint,
    button: guint,
    state: guint,
) {
    unsafe {
        if context.is_null() {
            error!("candidate_clicked: context is null");
            return;
        }
        let context_ref = &mut *(context as *mut EngineHost);
        if let Some(context) = context_ref.context() {
            context.do_candidate_clicked(engine, index, button, state);
        }
    }
}

unsafe extern "C" fn focus_in(context: *mut c_void, engine: *mut IBusEngine) {
    unsafe {
        if context.is_null() {
            error!("focus_in: context is null");
            return;
        }
        let context_ref = &mut *(context as *mut EngineHost);
        context_ref.focus_in(engine);
    }
}

unsafe extern "C" fn reset(context: *mut c_void, _engine: *mut IBusEngine) {
    unsafe {
        if context.is_null() {
            error!("reset: context is null");
            return;
        }
        let context_ref = &mut *(context as *mut EngineHost);
        context_ref.reset();
    }
}

unsafe extern "C" fn property_activate(
    context: *mut c_void,
    engine: *mut IBusEngine,
    prop_name: *mut gchar,
    prop_state: guint,
) {
    unsafe {
        if context.is_null() {
            error!("property_activate: context is null");
            return;
        }
        if prop_name.is_null() {
            error!("property_activate: prop_name is null");
            return;
        }
        let prop_name_str = CStr::from_ptr(prop_name as *mut c_char)
            .to_string_lossy()
            .to_string();
        info!(
            "property_activate callback fired: prop_name={:?}, prop_state={}",
            prop_name_str, prop_state
        );
        let context_ref = &mut *(context as *mut EngineHost);
        if let Some(context) = context_ref.context() {
            context.do_property_activate(engine, prop_name_str, prop_state);
        }
    }
}

/// 辞書キャッシュを作っている間、定期的に呼ばれる
unsafe extern "C" fn poll_engine(context: gpointer) -> gboolean {
    let host = unsafe { &mut *(context as *mut EngineHost) };
    let progress = host.poll();
    if progress == Progress::Failed {
        // メインループを抜けて、run() からエラーを返す
        unsafe { ibus_quit() };
    }
    to_gboolean(progress == Progress::Loading)
}

fn load_user_data(key: Option<&[u8]>) -> Arc<Mutex<UserData>> {
    match UserData::load_from_default_path(key) {
        Ok(user_data) => Arc::new(Mutex::new(user_data)),
        Err(err) => {
            error!("Cannot load user data: {}", err);
            Arc::new(Mutex::new(UserData::default()))
        }
    }
}

#[derive(Debug, clap::Parser)]
#[command(author, version, about, long_about = None)]
struct IBusAkazaArgs {
    #[clap(long)]
    ibus: bool,

    #[clap(flatten)]
    verbose: clap_verbosity_flag::Verbosity,
}

fn main() -> Result<()> {
    let arg: IBusAkazaArgs = IBusAkazaArgs::parse();

    let logpath = xdg::BaseDirectories::with_prefix("akaza")
        .create_cache_directory("logs")?
        .join("ibus-akaza.log");
    println!("log file path: {}", logpath.to_string_lossy());

    // log file をファイルに書いていく。
    // ~/.cache/akaza/logs/ibus-akaza.log に書く。
    // https://superuser.com/questions/1293842/where-should-userspecific-application-log-files-be-stored-in-gnu-linux
    fern::Dispatch::new()
        .format(|out, message, record| {
            out.finish(format_args!(
                "{}[{}][{}] {}",
                jiff::ZonedDateTime::now().strftime("[%Y-%m-%d][%H:%M:%S]"),
                record.target(),
                record.level(),
                message
            ))
        })
        .level(arg.verbose.log_level_filter())
        .chain(std::io::stdout())
        .chain(fern::Output::writer(
            Box::new(FlushFile::new(logpath)?),
            "\n",
        ))
        .apply()?;

    // 辞書キャッシュ作成用の子プロセスとして起動されたときは、ここで処理して終了する
    cache_process::init();

    // ibus-daemon から起動されると標準エラー出力は見えないので、
    // 起動に失敗した理由をログファイルにも残す
    run(arg.ibus).inspect_err(|err| error!("Cannot start ibus-akaza: {err:#}"))
}

fn run(ibus: bool) -> Result<()> {
    info!("Starting ibus-akaza(rust version)");

    let encryption_key = match load_or_create_default_encryption_key() {
        Ok(key) => Some(key),
        Err(err) => {
            warn!(
                "Cannot load/create encryption key, user data will not be encrypted: {}",
                err
            );
            None
        }
    };

    let mut config = Config::load()?;
    add_default_user_dict(&mut config, &data_dir()?);

    unsafe {
        let user_data = load_user_data(encryption_key.as_deref());
        // コールバックと run() の両方から触るので、参照ではなくポインタで持つ
        let host = Box::into_raw(Box::new(EngineHost::start(config, user_data.clone())?));

        // ユーザー辞書をバックグラウンドで保存するスレッド。
        thread::Builder::new()
            .name("user-data-save-thread".to_string())
            .spawn(move || {
                let interval = time::Duration::from_secs(3);

                // スレッド内で雑に例外投げるとスレッドとまっちゃうので丁寧めに処理する。
                loop {
                    match user_data.lock() {
                        Ok(mut data) => {
                            if let Err(e) = data.write_user_files() {
                                warn!("Cannot save user stats file: {}", e);
                            }
                        }
                        _ => {
                            warn!("Cannot get mutex for saving user data")
                        }
                    };
                    thread::sleep(interval);
                }
            })?;

        ibus_akaza_set_callback(
            host as *mut c_void,
            process_key_event,
            candidate_clicked,
            focus_in,
            reset,
            property_activate,
        );

        ibus_akaza_init(ibus);

        if (*host).is_loading() {
            g_timeout_add(100, poll_engine, host as gpointer);
        }

        info!("Enter the ibus_main()");

        // run main loop
        ibus_main();

        // IBus との接続が切れたか、エンジンを読み込めなかったとき
        // このあとコールバックが呼ばれることはない
        Box::from_raw(host).into_result()
    }
}

struct FlushFile {
    file: std::fs::File,
}

impl FlushFile {
    fn new(path: std::path::PathBuf) -> std::io::Result<Self> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)?;
        Ok(Self { file })
    }
}

impl Write for FlushFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let size = self.file.write(buf)?;
        self.file.flush()?;
        Ok(size)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}
