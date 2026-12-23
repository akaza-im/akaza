#!/usr/bin/python3
"""fcitx5 を起動し、D-Bus の入力コンテキストからキーを送って akaza の動きを確かめる。

使い方: client.py PREFIX
PREFIX は `cmake --install` した先。辞書やモデルの場所は環境変数で決まる (tests/e2e.rs を参照)。
D-Bus セッションの中で実行すること。
"""

import glob
import os
import subprocess
import sys
import time

import dbus
import dbus.mainloop.glib
from gi.repository import GLib

STARTUP_TIMEOUT = 60
RECEIVE_TIMEOUT = 5

PREEDIT = 1 << 1
FORMATTED_PREEDIT = 1 << 4
CLIENT_SIDE_PANEL = 1 << 39

KEYSYMS = {
    "space": 0x20,
    "BackSpace": 0xFF08,
    "Return": 0xFF0D,
    "Escape": 0xFF1B,
    "Muhenkan": 0xFF22,
    "Henkan": 0xFF23,
}
CONTROL = 1 << 2
NUM_LOCK = 1 << 4

PROFILE = """[Groups/0]
Name=Default
Default Layout=us
DefaultIM=akaza

[Groups/0/Items/0]
Name=keyboard-us
Layout=

[Groups/0/Items/1]
Name=akaza
Layout=

[GroupOrder]
0=Default
"""


def wait_until(condition, timeout, message):
    deadline = time.monotonic() + timeout
    while not condition():
        if time.monotonic() >= deadline:
            raise AssertionError(message() if callable(message) else message)
        GLib.MainContext.default().iteration(False)
        time.sleep(0.005)


class Client:
    """1 つの入力欄。受け取った表示と確定文字列を記録する"""

    def __init__(self, bus):
        path = "/org/freedesktop/portal/inputmethod"
        im = dbus.Interface(
            bus.get_object("org.fcitx.Fcitx5", path), "org.fcitx.Fcitx.InputMethod1"
        )
        ic_path, _ = im.CreateInputContext([("program", "akaza-e2e")])
        self.ic = dbus.Interface(
            bus.get_object("org.fcitx.Fcitx5", ic_path), "org.fcitx.Fcitx.InputContext1"
        )
        self.bus = bus
        self.committed = ""
        self.preedit = ""
        self.aux = ""
        self.candidates = []
        self.cursor = -1
        self.ic.connect_to_signal("CommitString", self.on_commit)
        self.ic.connect_to_signal("UpdateFormattedPreedit", self.on_preedit)
        self.ic.connect_to_signal("UpdateClientSideUI", self.on_ui)
        self.ic.SetCapability(dbus.UInt64(PREEDIT | FORMATTED_PREEDIT | CLIENT_SIDE_PANEL))
        self.ic.FocusIn()

    def on_commit(self, text):
        self.committed += text

    def on_preedit(self, preedit, _cursor):
        self.preedit = "".join(text for text, _ in preedit)

    def on_ui(self, _preedit, _cursor, aux_up, _aux_down, candidates, cursor, *_):
        self.aux = "".join(text for text, _ in aux_up)
        self.candidates = [str(text) for _, text in candidates]
        self.cursor = int(cursor)

    def send(self, name, state=0):
        keysym = KEYSYMS.get(name) or ord(name)
        return bool(self.ic.ProcessKeyEvent(keysym, 0, state, False, 0))

    def press(self, *names):
        for name in names:
            assert self.send(name), f"キーを受け取りませんでした: {name}"

    def expect(self, **expected):
        def actual():
            return {name: getattr(self, name) for name in expected}

        wait_until(
            lambda: actual() == expected,
            RECEIVE_TIMEOUT,
            lambda: f"期待 {expected}, 実際 {actual()}",
        )


def check_commit_hiragana(client):
    client.press(*"kisya")
    client.expect(preedit="きしゃ", candidates=["記者"], committed="")
    client.press("Return")
    client.expect(preedit="", candidates=[], aux="", committed="きしゃ")


def check_left_context(client):
    client.press("n", "o", "Return", *"kisya", "space")
    client.expect(preedit="汽車", committed="の")
    # アプリケーションがカーソルを動かしたときなど
    client.ic.Reset()
    client.expect(preedit="")
    client.press("n", "o", "Return")
    client.ic.Reset()
    client.press(*"kisya", "space")
    client.expect(preedit="記者", committed="のの")


def check_convert(client):
    client.press(*"kisya", "space")
    client.expect(preedit="記者", candidates=["記者", "汽車", "きしゃ", "キシャ", "ｷｼｬ"], cursor=0, aux="きしゃ")
    client.press("space")
    client.expect(preedit="汽車", cursor=1)
    client.press("Return")
    client.expect(preedit="", committed="汽車")


def check_keys_passed_to_application(client):
    for name in ["Return", "BackSpace", "space"]:
        assert not client.send(name), name
    assert not client.send("a", CONTROL)
    client.expect(preedit="", committed="")


def check_shortcut_with_num_lock(client):
    client.press(*"ka")
    assert client.send("Return", NUM_LOCK)
    client.expect(committed="か")


def check_input_mode(client):
    client.press("Muhenkan")
    assert not client.send("a")
    client.press("Henkan", "a")
    client.expect(preedit="あ")


def check_closed_while_typing(client):
    client.press(*"kisya")
    client.ic.DestroyIC()
    controller = client.controller
    client = Client(client.bus)
    controller.SetCurrentIM("akaza")
    client.press("a")
    client.expect(preedit="あ")
    client.ic.DestroyIC()


def check_switch_input_method_commits(client):
    client.press(*"kisya")
    client.controller.SetCurrentIM("keyboard-us")
    client.expect(preedit="", committed="きしゃ")


def check_focus_out_clears(client):
    client.press(*"kisya")
    client.ic.FocusOut()
    client.ic.FocusIn()
    client.press("a")
    client.expect(preedit="あ")


def check_select_candidate(client):
    client.press(*"kisya", "space")
    client.expect(aux="きしゃ")
    # 前の確認で学習しているので、候補の順は決まっていない
    client.ic.SelectCandidate(client.candidates.index("汽車"))
    client.expect(preedit="", committed="汽車")


CHECKS = [value for name, value in list(globals().items()) if name.startswith("check_")]


def main():
    prefix = sys.argv[1]
    [addon] = glob.glob(f"{prefix}/lib*/**/fcitx5/akaza.so", recursive=True)
    system_addons = subprocess.check_output(
        ["pkg-config", "--variable=libdir", "Fcitx5Core"], text=True
    ).strip()
    env = dict(
        os.environ,
        FCITX_ADDON_DIRS=f"{os.path.dirname(addon)}:{system_addons}/fcitx5",
        XDG_DATA_DIRS=f"{prefix}/share:/usr/share",
    )
    config = os.path.join(os.environ["XDG_CONFIG_HOME"], "fcitx5")
    os.makedirs(config)
    with open(os.path.join(config, "profile"), "w") as f:
        f.write(PROFILE)

    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    disabled = "wayland,waylandim,xcb,xim,classicui,kimpanel,notificationitem,ibusfrontend"
    daemon = subprocess.Popen(["fcitx5", f"--disable={disabled}"], env=env)
    try:
        wait_until(
            lambda: bus.name_has_owner("org.fcitx.Fcitx5"),
            STARTUP_TIMEOUT,
            "fcitx5 が起動しません",
        )
        controller = dbus.Interface(
            bus.get_object("org.fcitx.Fcitx5", "/controller"), "org.fcitx.Fcitx.Controller1"
        )
        client = Client(bus)
        controller.SetCurrentIM("akaza")
        # 初回は辞書キャッシュを作るので、その間のキーはアプリケーションに渡る
        if not client.send("Henkan"):
            client.expect(aux="Akaza: 辞書を準備中…")
        wait_until(lambda: client.send("Henkan"), STARTUP_TIMEOUT, "akaza の準備ができません")
        client.expect(aux="")
        client.ic.FocusOut()

        for check in CHECKS:
            client = Client(bus)
            client.controller = controller
            controller.SetCurrentIM("akaza")
            check(client)
            if check is not check_closed_while_typing:
                client.ic.DestroyIC()
            print(f"{check.__name__}: OK", flush=True)
    finally:
        daemon.terminate()
        code = daemon.wait(10)
    assert code == 0, f"fcitx5 が異常終了しました: {code}"


main()
