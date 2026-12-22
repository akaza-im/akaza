#!/usr/bin/python3
"""インストールした ibus-akaza で、キー入力から確定文字列までを ibus-daemon 経由で確かめる。

使うのは、パッケージが入れた component の XML、バイナリ、モデル、辞書だけ。
scripts/test-deb.sh から、使い捨てのコンテナの中で D-Bus セッションを付けて実行する。
IBus の Python バインディングは、ibus パッケージの依存として入る。
"""

import os
import subprocess
import sys
import tempfile
import time

import gi

gi.require_version("IBus", "1.0")
from gi.repository import GLib, IBus  # noqa: E402

# エンジンの起動を待つ上限 (秒)。初回は辞書キャッシュを作るので、10 秒ほどかかる
STARTUP_TIMEOUT = 120
RECEIVE_TIMEOUT = 10

# (打つローマ字, 確定するはずの文字列, 続けて押すキー)
CASES = [
    ("watasi", "わたし", ["Return"]),
    ("kyouhaiitenkidesune", "今日はいい天気ですね", ["space", "Return"]),
]


def wait_until(condition, timeout, message):
    deadline = time.monotonic() + timeout
    while not condition():
        if time.monotonic() >= deadline:
            sys.exit(f"ERROR: {message() if callable(message) else message}")
        GLib.MainContext.default().iteration(False)
        time.sleep(0.01)


def send_key(context, name):
    return context.process_key_event(IBus.keyval_from_name(name), 0, 0)


def press(context, name):
    if not send_key(context, name):
        sys.exit(f"ERROR: IME がキーを受け取りませんでした: {name}")


def check(workdir):
    socket = os.path.join(workdir, "ibus")
    wait_until(lambda: os.path.exists(socket), STARTUP_TIMEOUT, "ibus-daemon が起動しません")

    IBus.init()
    bus = IBus.Bus()
    wait_until(bus.is_connected, STARTUP_TIMEOUT, "ibus-daemon に接続できません")
    context = bus.create_input_context("akaza-deb-test")
    committed = []
    context.connect("commit-text", lambda _, text: committed.append(text.get_text()))
    context.set_capabilities(IBus.Capabilite.PREEDIT_TEXT | IBus.Capabilite.FOCUS)
    context.focus_in()

    # 初回の起動に時間がかかると ibus-daemon が待ちきれずに失敗を返すので、成功するまで試す
    wait_until(
        lambda: bus.set_global_engine("akaza"), STARTUP_TIMEOUT, "akaza に切り替えられません"
    )
    # エンジンの準備ができるまで、キーはアプリケーションに素通しされることがある。
    # ひらがなモードへの切り替えは最初の状態を変えないので、これを消費するまで待つ
    wait_until(
        lambda: send_key(context, "Henkan"), STARTUP_TIMEOUT, "エンジンの準備ができません"
    )

    for romaji, expected, keys in CASES:
        committed.clear()
        for key in [*romaji, *keys]:
            press(context, key)
        wait_until(
            lambda: "".join(committed) == expected,
            RECEIVE_TIMEOUT,
            lambda: f"{romaji}: 期待 {expected}, 実際 {''.join(committed)}",
        )
        print(f"{romaji} -> {expected}: OK")


def main():
    with tempfile.TemporaryDirectory() as workdir:
        address = f"unix:path={workdir}/ibus"
        os.environ["IBUS_ADDRESS"] = address
        daemon = subprocess.Popen(
            [
                "ibus-daemon",
                "--panel=disable",
                "--config=disable",
                "--emoji-extension=disable",
                f"--address={address}",
            ]
        )
        try:
            check(workdir)
        finally:
            daemon.terminate()
            daemon.wait()


main()
