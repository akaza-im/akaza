#!/usr/bin/python3
"""fcitx5 を起動し、D-Bus の入力コンテキストからキーを送って akaza の動きを確かめる。

使い方: client.py PREFIX
PREFIX は `cmake --install` した先。辞書やモデルの場所は環境変数で決まる (tests/e2e.rs を参照)。
D-Bus セッションの中で実行すること。
"""

import contextlib
import glob
import os
import subprocess
import sys
import time

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

STARTUP_TIMEOUT = 60
RECEIVE_TIMEOUT = 5

PREEDIT = 1 << 1
FORMATTED_PREEDIT = 1 << 4
SENSITIVE = 1 << 36
CLIENT_SIDE_PANEL = 1 << 39

KEYSYMS = {
    "space": 0x20,
    "BackSpace": 0xFF08,
    "Return": 0xFF0D,
    "Escape": 0xFF1B,
    "Muhenkan": 0xFF22,
    "Henkan": 0xFF23,
    "Delete": 0xFFFF,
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
        # 届いている通知は、溜まらないようにすべて処理する
        while GLib.MainContext.default().iteration(False):
            pass
        time.sleep(0.005)


LAUNCHED = os.path.join(os.environ["HOME"], "launched")


def read_lines(path):
    if not os.path.exists(path):
        return []
    with open(path) as f:
        return f.read().splitlines()


def install_fake_tools():
    """メニューから起動するコマンドの代わりに、引数を記録するだけのものを置く"""
    directory = os.path.join(os.environ["HOME"], "bin")
    os.mkdir(directory)
    for name in ["akaza-conf", "akaza-dict"]:
        path = os.path.join(directory, name)
        with open(path, "w") as f:
            f.write(f'#!/bin/sh\necho "{name} $*" >> "{LAUNCHED}"\n')
        os.chmod(path, 0o755)
    return directory


class Panel(dbus.service.Object):
    """デスクトップのパネルの代わり。fcitx5 のメニューの項目を選ぶ"""

    def __init__(self, bus):
        self.name = dbus.service.BusName("org.kde.impanel", bus)
        super().__init__(bus, "/org/kde/impanel")

    @dbus.service.signal("org.kde.impanel", signature="s")
    def TriggerProperty(self, name):
        pass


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
        self.aux_history = []
        self.candidates = []
        self.cursor = -1
        self.ic.connect_to_signal("CommitString", self.on_commit)
        self.ic.connect_to_signal("UpdateFormattedPreedit", self.on_preedit)
        self.ic.connect_to_signal("UpdateClientSideUI", self.on_ui)
        self.set_capability()
        self.ic.FocusIn()

    def set_capability(self, extra=0):
        flags = PREEDIT | FORMATTED_PREEDIT | CLIENT_SIDE_PANEL | extra
        self.ic.SetCapability(dbus.UInt64(flags))

    def on_commit(self, text):
        self.committed += text

    def on_preedit(self, preedit, _cursor):
        self.preedit = "".join(text for text, _ in preedit)

    def on_ui(self, _preedit, _cursor, aux_up, _aux_down, candidates, cursor, *_):
        self.aux = "".join(text for text, _ in aux_up)
        self.aux_history.append(self.aux)
        self.candidates = [str(text) for _, text in candidates]
        self.cursor = int(cursor)

    def send(self, name, state=0):
        keysym = KEYSYMS.get(name) or ord(name)
        return bool(self.ic.ProcessKeyEvent(keysym, 0, state, False, 0))

    def trigger(self, action):
        self.panel.TriggerProperty(f"/Fcitx/{action}")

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


def check_private_field_does_not_learn(client):
    client.set_capability(SENSITIVE)
    client.press(*"kisya", "space")
    client.expect(preedit="記者")
    client.press("space", "Return")
    client.expect(preedit="", committed="汽車")
    # 学習していれば「汽車」が先に出る
    client.set_capability()
    client.press(*"kisya", "space")
    client.expect(preedit="記者", committed="汽車")


def check_convert(client):
    client.press(*"kisya", "space")
    client.expect(preedit="記者", candidates=["記者", "汽車", "きしゃ", "キシャ", "ｷｼｬ"], cursor=0, aux="きしゃ")
    client.press("space")
    client.expect(preedit="汽車", cursor=1)
    client.press("Return")
    client.expect(preedit="", committed="汽車")


def check_emoji(client):
    client.press(*":eyes")
    wait_until(
        lambda: client.candidates[:1] == ["👀 :eyes:"],
        RECEIVE_TIMEOUT,
        lambda: f"絵文字が先頭に出ません: {client.candidates}",
    )
    client.press("space")
    client.expect(preedit="👀", aux=":eyes")
    client.press("Return")
    client.expect(preedit="", candidates=[], aux="", committed="👀")


def check_forget_candidate(client):
    # check_convert で「汽車」を学習している
    client.press(*"kisya", "space")
    client.expect(preedit="汽車")
    assert client.send("Delete", CONTROL)
    client.expect(preedit="記者", candidates=["記者", "汽車", "きしゃ", "キシャ", "ｷｼｬ"], cursor=0, committed="")
    assert client.send("Delete", CONTROL)
    client.expect(preedit="記者", aux="「記者」は学習していません")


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


def check_input_mode_menu(client):
    # 入力中に切り替えると、表示しているとおりに確定する
    client.press(*"kisya")
    client.trigger("akaza-input-mode-2")
    client.expect(preedit="", committed="きしゃ")
    client.press("a")
    client.expect(preedit="ア")
    client.trigger("akaza-input-mode-1")
    client.expect(preedit="", committed="きしゃア")
    client.press("a")
    client.expect(preedit="あ")


def check_launch_tools(client):
    data = os.environ["XDG_DATA_HOME"]
    for action, expected in [
        ("akaza-settings", "akaza-conf --fcitx5"),
        ("akaza-user-dict-0", f"akaza-dict {data}/akaza/SKK-JISYO.user"),
    ]:
        client.trigger(action)
        wait_until(
            lambda: expected in read_lines(LAUNCHED),
            RECEIVE_TIMEOUT,
            lambda: f"{action}: 期待 {expected}, 実際 {read_lines(LAUNCHED)}",
        )


def check_reload_config(client):
    client.press("a")
    config = os.path.join(os.environ["XDG_CONFIG_HOME"], "akaza/config.yml")
    with open(config, "a") as f:
        f.write("space_style: Fullwidth\n")
    client.controller.ReloadAddonConfig("akaza")
    client.expect(preedit="")
    client.press("space")
    client.expect(committed="\u3000")


CHECKS = [value for name, value in list(globals().items()) if name.startswith("check_")]


@contextlib.contextmanager
def run_fcitx5(bus, env):
    """akaza を既定の入力メソッドにして fcitx5 を起動し、操作用のオブジェクトを渡す"""
    config = os.path.join(env["XDG_CONFIG_HOME"], "fcitx5")
    os.makedirs(config)
    with open(os.path.join(config, "profile"), "w") as f:
        f.write(PROFILE)
    disabled = "wayland,waylandim,xcb,xim,classicui,notificationitem,ibusfrontend"
    daemon = subprocess.Popen(["fcitx5", f"--disable={disabled}"], env=env)
    try:
        wait_until(
            lambda: bus.name_has_owner("org.fcitx.Fcitx5"),
            STARTUP_TIMEOUT,
            "fcitx5 が起動しません",
        )
        yield dbus.Interface(
            bus.get_object("org.fcitx.Fcitx5", "/controller"), "org.fcitx.Fcitx.Controller1"
        )
    finally:
        daemon.terminate()
        code = daemon.wait(10)
    assert code == 0, f"fcitx5 が異常終了しました: {code}"


def wait_until_ready(client):
    # 初回は辞書キャッシュを作るので、その間のキーはアプリケーションに渡る
    if not client.send("Henkan"):
        # 確かめる前に準備が終わると表示が消えるので、今の表示ではなく、一度でも出たかを見る
        wait_until(
            lambda: "Akaza: 辞書を準備中…" in client.aux_history,
            RECEIVE_TIMEOUT,
            lambda: f"準備中の表示が出ません: {client.aux_history}",
        )
    wait_until(lambda: client.send("Henkan"), STARTUP_TIMEOUT, "akaza の準備ができません")
    client.expect(aux="")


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
        PATH=f"{install_fake_tools()}:{os.environ['PATH']}",
    )

    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    panel = Panel(bus)
    with run_fcitx5(bus, env) as controller:
        client = Client(bus)
        controller.SetCurrentIM("akaza")
        wait_until_ready(client)
        client.ic.FocusOut()

        for check in CHECKS:
            client = Client(bus)
            client.controller = controller
            client.panel = panel
            controller.SetCurrentIM("akaza")
            check(client)
            if check is not check_closed_while_typing:
                client.ic.DestroyIC()
            print(f"{check.__name__}: OK", flush=True)


if __name__ == "__main__":
    main()
