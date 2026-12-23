use log::{LevelFilter, Log, Metadata, Record};

/// 警告とエラーを fcitx5 の標準エラー出力に出す。
///
/// それより細かいログには入力した文字列が含まれるので、出さない。
struct StderrLogger;

impl Log for StderrLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= LevelFilter::Warn
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            eprintln!("[akaza][{}] {}", record.level(), record.args());
        }
    }

    fn flush(&self) {}
}

pub(crate) fn init() {
    // アドオンが読み込み直されたときは設定済みなので、失敗してもよい
    if log::set_logger(&StderrLogger).is_ok() {
        log::set_max_level(LevelFilter::Warn);
    }
}
