#!/usr/bin/python3
"""ローカルに展開した Akaza を、専用の fcitx5 と GTK 入力欄で試す。"""

import argparse
import contextlib
import fcntl
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import sys
import tempfile
import time


PROFILE = """[Groups/0]
Name=Default
Default Layout=us
DefaultIM=akaza

[Groups/0/Items/0]
Name=keyboard-us

[Groups/0/Items/1]
Name=akaza

[GroupOrder]
0=Default
"""


@contextlib.contextmanager
def daemon(command, log_dir, name, *, password=None):
    with (log_dir / f"{name}.log").open("w") as log:
        with subprocess.Popen(
            command, stdin=subprocess.PIPE if password else subprocess.DEVNULL,
            stdout=log, stderr=subprocess.STDOUT,
        ) as process:
            try:
                if password:
                    with process.stdin:
                        process.stdin.write(password)
                yield process
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=10)
                    except subprocess.TimeoutExpired:
                        process.kill()


def wait_for_service(process, command, *, accept=lambda output: True):
    deadline = time.monotonic() + 10
    while process.poll() is None and time.monotonic() < deadline:
        result = subprocess.run(command, capture_output=True, text=True, timeout=5)
        if result.returncode == 0 and accept(result.stdout):
            return
        time.sleep(0.1)
    raise RuntimeError(f"起動を確認できませんでした ({command[0]})")


def open_window():
    import gi

    gi.require_version("Gtk", "3.0")
    from gi.repository import GLib, Gtk

    window = Gtk.Window(title="Akaza · fcitx5 動作確認")
    window.set_default_size(600, 260)
    window.set_border_width(12)
    window.connect("destroy", Gtk.main_quit)

    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
    status = Gtk.Label(label="Akaza を起動中…")
    box.pack_start(status, False, False, 0)
    entry = Gtk.TextView()
    box.pack_start(entry, True, True, 0)
    window.add(box)
    window.show_all()
    entry.grab_focus()

    deadline = time.monotonic() + 10

    def activate():
        subprocess.run(["fcitx5-remote", "-s", "akaza"], capture_output=True)
        subprocess.run(["fcitx5-remote", "-o"], capture_output=True)
        result = subprocess.run(["fcitx5-remote", "-n"], capture_output=True, text=True)
        if result.stdout.strip() == "akaza":
            status.set_text("Akaza で入力できます。候補や確定文字列を確認してください。")
            return False
        if time.monotonic() >= deadline:
            status.set_text("Akaza を有効にできませんでした。端末のログの場所を確認してください。")
            return False
        return True

    GLib.timeout_add(100, activate)
    Gtk.main()


def run(args):
    os.umask(0o077)
    prefix = args.prefix.resolve()
    addons = [path for path in prefix.glob("lib*/**/fcitx5/akaza.so") if path.is_file()]
    if len(addons) != 1:
        raise RuntimeError(f"{prefix} 以下で fcitx5/akaza.so を1個見つける必要があります")
    system_lib = subprocess.check_output(
        ["pkg-config", "--variable=libdir", "Fcitx5Core"], text=True,
    ).strip()

    state = args.state.resolve()
    state.mkdir(parents=True, exist_ok=True)
    with (state / ".manual.lock").open("a") as lock, contextlib.ExitStack() as stack:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        fcitx_config = state / "config/fcitx5"
        fcitx_config.mkdir(exist_ok=True)
        (fcitx_config / "profile").write_text(PROFILE, encoding="utf-8")
        if args.config:
            config = state / "config/akaza"
            config.mkdir(exist_ok=True)
            shutil.copyfile(args.config, config / "config.yml")

        os.environ.update(
            FCITX_ADDON_DIRS=f"{addons[0].parent}:{system_lib}/fcitx5",
            XDG_DATA_DIRS=f"{prefix / 'share'}:/usr/local/share:/usr/share",
            GTK_IM_MODULE="fcitx",
            GIO_USE_VFS="local",
            GSETTINGS_BACKEND="memory",
        )
        logs = Path(tempfile.mkdtemp(prefix="run-", dir=state))
        print(f"試験データ: {state / 'data'}\nログ: {logs}", flush=True)

        if args.keyring:
            password_path = state / ".keyring-password"
            if not password_path.exists():
                password_path.write_text(secrets.token_hex(24), encoding="ascii")
            control = stack.enter_context(tempfile.TemporaryDirectory(prefix="akaza-keyring-"))
            keyring = stack.enter_context(daemon(
                ["gnome-keyring-daemon", "--foreground", "--unlock", "--components=secrets",
                 f"--control-directory={control}"],
                logs, "keyring", password=password_path.read_bytes(),
            ))
            wait_for_service(
                keyring,
                ["gdbus", "call", "--session", "--dest", "org.freedesktop.DBus",
                 "--object-path", "/org/freedesktop/DBus",
                 "--method", "org.freedesktop.DBus.NameHasOwner", "org.freedesktop.secrets"],
                accept=lambda output: output.strip() == "(true,)",
            )
            wait_for_service(
                keyring,
                ["gdbus", "call", "--session", "--dest", "org.freedesktop.secrets",
                 "--object-path", "/org/freedesktop/secrets",
                 "--method", "org.freedesktop.Secret.Service.ReadAlias", "default"],
                accept=lambda output: output.strip() != "(objectpath '/',)",
            )

        disabled = "wayland,waylandim,xcb,xim,classicui,notificationitem,ibusfrontend"
        fcitx = stack.enter_context(daemon(["fcitx5", f"--disable={disabled}"], logs, "fcitx5"))
        wait_for_service(fcitx, ["fcitx5-remote", "--check"])
        open_window()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("prefix", type=Path, help="Akaza のアドオンを展開したプレフィックス")
    parser.add_argument("state", type=Path, help="試験専用の状態を保存するディレクトリ")
    parser.add_argument("--config", type=Path, help="試験用 config.yml にコピーするファイル")
    parser.add_argument("--keyring", action="store_true", help="試験専用の GNOME Keyring を起動する")
    args = parser.parse_args()

    try:
        if "AKAZA_MANUAL_PRIVATE_BUS" in os.environ:
            run(args)
            return

        os.umask(0o077)
        env = dict(os.environ, AKAZA_MANUAL_PRIVATE_BUS="1", GSETTINGS_BACKEND="memory")
        for variable, directory in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_CACHE_HOME", "cache"),
        ]:
            path = args.state.resolve() / directory
            path.mkdir(parents=True, exist_ok=True)
            env[variable] = str(path)

        # GTK の画面接続は現在のセッションを使い、D-Bus が起動するサービスは試験用に分ける。
        wayland = Path(env.get("WAYLAND_DISPLAY", "wayland-0"))
        if not wayland.is_absolute() and env.get("XDG_RUNTIME_DIR"):
            env["WAYLAND_DISPLAY"] = str(Path(env["XDG_RUNTIME_DIR"]) / wayland)
        with tempfile.TemporaryDirectory(prefix="akaza-manual-") as runtime:
            env["XDG_RUNTIME_DIR"] = runtime
            result = subprocess.run([
                "dbus-run-session", "--", sys.executable, str(Path(__file__).resolve()),
                *sys.argv[1:],
            ], env=env)
        sys.exit(result.returncode)
    except BlockingIOError:
        parser.exit(1, f"同じ試験ディレクトリで起動中です: {args.state}\n")
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
