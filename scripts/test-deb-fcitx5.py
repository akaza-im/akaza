#!/usr/bin/python3
"""インストールした fcitx5-akaza で、キー入力から確定文字列までを本物の fcitx5 で確かめる。

使うのは、パッケージが入れたアドオン、モデル、辞書だけ。
scripts/test-deb.sh から、使い捨てのコンテナの中で D-Bus セッションを付けて実行する。
"""

import os
import sys
import tempfile

import dbus
import dbus.mainloop.glib

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "../fcitx5-akaza/tests"))
from client import Client, run_fcitx5, wait_until_ready  # noqa: E402

# (打つローマ字, 確定するはずの文字列, 続けて押すキー)
CASES = [
    ("watasi", "わたし", ["Return"]),
    ("kyouhaiitenkidesune", "今日はいい天気ですね", ["space", "Return"]),
]


def main():
    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    with tempfile.TemporaryDirectory() as workdir:
        # ibus 版の確認で作った辞書キャッシュや学習データを使わない
        env = dict(os.environ)
        for name in ["CONFIG", "CACHE", "DATA"]:
            env[f"XDG_{name}_HOME"] = os.path.join(workdir, name.lower())
        with run_fcitx5(bus, env) as controller:
            client = Client(bus)
            controller.SetCurrentIM("akaza")
            wait_until_ready(client)
            for romaji, expected, keys in CASES:
                client.committed = ""
                client.press(*romaji, *keys)
                client.expect(committed=expected)
                print(f"{romaji} -> {expected}: OK")


main()
