//! fcitx5 のアドオンから起動され、辞書キャッシュを作る。
//!
//! アドオンは fcitx5 のプロセスの中で動くので、自分自身を起動し直すことができない。

fn main() {
    // 子プロセスとして起動されていれば、この中で終了する
    libakaza::dict::cache_process::init();
    eprintln!("このコマンドは fcitx5-akaza が内部で使うものです。");
    std::process::exit(2);
}
