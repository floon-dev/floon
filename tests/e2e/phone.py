#!/usr/bin/env python3
"""floon's app in the Android emulator with a real floon and real agents:
paired by its link, it reads, prompts, answers, interrupts, and is removed.

Needs the emulator with a development build of the app, and Metro serving
the app's code: see `emulator.sh`.

    phone.py [claude codex opencode antigravity]
    phone.py --service [claude opencode antigravity]

With `--service` floon runs without a window: the phone is paired and
removed from the command line.
"""

import json
import re
import socket
import subprocess
import sys
import time
from pathlib import Path

import agents
from floon import REPO, RUNS, Failed, Floon
from services import Relay

ADB = Path.home() / "Android/Sdk/platform-tools/adb"
APP = "dev.floon.app"


class Phone:
    def __init__(self):
        self.reader = None

    def adb(self, *args, timeout=20):
        return subprocess.run([ADB, *map(str, args)], capture_output=True, text=True, timeout=timeout).stdout

    def read_with(self, jar):
        """Starts `ReadScreen.java` in the emulator."""
        self.adb("push", jar, "/data/local/tmp/read.jar")
        self.reader = subprocess.Popen(
            [ADB, "shell", "CLASSPATH=/data/local/tmp/read.jar:/system/framework/uiautomator.jar "
                           "app_process /system/bin ReadScreen"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)
        if self.reader.stdout.readline().strip() != "ready":
            raise Failed("[phone] its screen cannot be read")

    def nodes(self):
        """What shows: each element's words and the middle of its place."""
        self.reader.stdin.write("\n")
        found = []
        while (line := self.reader.stdout.readline().rstrip("\n")) != "end":
            if not line:
                raise Failed("[phone] the screen's reader stopped")
            place, *words = line.split("\t")
            left, top, right, bottom = map(int, place.split())
            words = set(words) - {""}
            if words and right > left and bottom > top:
                found.append((words, ((left + right) // 2, (top + bottom) // 2)))
        return found

    def find(self, pattern):
        """The last element whose words match `pattern`."""
        hits = [at for words, at in self.nodes() if any(re.search(pattern, word, re.I) for word in words)]
        return hits[-1] if hits else None

    def see(self, pattern, timeout=30):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if at := self.find(pattern):
                return at
            time.sleep(0.1)
        with open(RUNS / "phone.png", "wb") as picture:
            subprocess.run([ADB, "exec-out", "screencap", "-p"], stdout=picture, timeout=20)
        raise Failed(f"[phone] not within {timeout} s: {pattern!r}; it shows {[w for w, _ in self.nodes()]}")

    def gone(self, pattern, timeout=30):
        end = time.monotonic() + timeout
        while self.find(pattern):
            if time.monotonic() > end:
                raise Failed(f"[phone] still there after {timeout} s: {pattern!r}")
            time.sleep(0.1)

    def rests(self):
        """With nothing moving, the app draws nothing: it would cost battery."""
        self.gone("^Working")
        time.sleep(1.5)
        self.adb("shell", "dumpsys", "gfxinfo", APP, "reset")
        time.sleep(2)
        frames = int(re.search(r"Total frames rendered: (\d+)", self.adb("shell", "dumpsys", "gfxinfo", APP))[1])
        if frames > 20:
            raise Failed(f"[phone] at rest, it drew {frames} frames in 2 s")

    def tap(self, pattern, timeout=30):
        at, before = self.see(pattern, timeout), None
        while at != before:  # Until it no longer moves.
            time.sleep(0.2)
            at, before = self.see(pattern, timeout), at
        x, y = at
        self.adb("shell", "input", "tap", x, y)

    def type(self, text):
        quoted = "'" + text.replace("'", "'\\''") + "'"
        self.adb("shell", f"input text {quoted.replace(' ', '%s')}")

    def back(self):
        self.adb("shell", "input", "keyevent", "KEYCODE_BACK")

    def close_warnings(self):
        """The development build's banner of warnings covers the composer."""
        if at := self.find("Open debugger to view warnings"):
            self.adb("shell", "input", "tap", 1000, at[1])

    def write(self, field, text):
        """Types `text` in `field`, once the keyboard is up."""
        for _ in range(5):
            self.tap(field)
            end = time.monotonic() + 3
            while time.monotonic() < end:
                if "mInputShown=true" in self.adb("shell", "dumpsys", "input_method"):
                    time.sleep(0.5)  # It slides in, and moves what is above it.
                    # In pieces: the app falls behind such fast typing, and
                    # loses the end of a long text.
                    for at in range(0, len(text), 30):
                        self.type(text[at:at + 30])
                        self.see(re.escape(text[:at + 30].strip()[-25:]) + r"\s*$")
                    return
        raise Failed("[phone] the keyboard does not open")

    def prompt(self, text):
        self.close_warnings()
        self.write("^Prompt$", text)
        self.tap("^Send$")


def fresh_app(phone, relay):
    """The app as just installed, taking its code from Metro on port 8082.
    Only ever in the throwaway emulator: it forgets every pairing."""
    if phone.reader is None:
        phone.read_with(REPO / "target/e2e/read.jar")
    kept = phone.adb("shell", "getprop", "ro.boot.qemu.avd_name").strip()
    read_only = subprocess.run(["pgrep", "-f", "qemu.*-avd floon_pixel.*-read-only"], capture_output=True)
    if kept != "floon_pixel" or read_only.returncode:
        raise Failed("[phone] start the emulator with emulator.sh: read only, so that its pairings stay")
    settings = RUNS / "phone-settings.xml"
    settings.write_text('<?xml version="1.0" encoding="utf-8" standalone="yes" ?>'
                        '<map><string name="debug_http_host">localhost:8082</string></map>')
    phone.adb("shell", "pm", "clear", APP)
    phone.adb("reverse", "tcp:8082", "tcp:8082")
    phone.adb("push", settings, "/data/local/tmp/settings.xml")
    phone.adb("shell", "chmod", "644", "/data/local/tmp/settings.xml")
    phone.adb("shell", "run-as", APP, "mkdir", "-p", "shared_prefs")
    phone.adb("shell", "run-as", APP, "cp", "/data/local/tmp/settings.xml",
              f"shared_prefs/{APP}_preferences.xml")
    phone.adb("shell", "pm", "grant", APP, "android.permission.POST_NOTIFICATIONS")
    phone.adb("reverse", f"tcp:{relay.port}", f"tcp:{relay.port}")
    phone.adb("shell", "am", "start", "-n", f"{APP}/.MainActivity")


def pair_by_command(phone, floon):
    floon.start("device", "add", window="add")
    floon.see("Scan it", "://", timeout=15, window="add")
    link = "".join(re.search(r"https://\S+(?:\n\S+)*", floon.screen("add"))[0].split())
    paste_link(phone, link)
    floon.see("[y/N]", timeout=15, window="add")
    floon.type("y", window="add")
    floon.key("Enter", window="add")
    phone.see("Paired with")
    phone.tap("^Done$")


def pair(phone, floon):
    floon.key("M-p")
    floon.see("Got a link?")
    floon.key("Enter")
    floon.see("Copy link", timeout=15)
    floon.key("c")
    floon.until(lambda: "://" in floon.copied(), "the link copied")
    paste_link(phone, floon.copied())
    floon.see("Allow", timeout=15)
    floon.key("y")
    phone.see("Paired with")
    phone.tap("^Done$")
    floon.see("Phone · ")
    floon.gone("Connecting to")
    floon.key("Escape")
    floon.gone("PHONES")


def paste_link(phone, link):
    phone.tap("Pair with your computer|Add machine|Add a machine", 60)
    # Google's scanner opens by itself, sometimes a while after the page.
    while not phone.find("^Pairing link$"):
        phone.tap("Close code scanner|Paste a pairing link")
        time.sleep(1)
    phone.write("^Pairing link$", link)
    phone.tap("^Pair$")
    phone.see("Check the code")


def main():
    service = "--service" in sys.argv
    # Codex asks only in its plan mode, chosen in floon's window.
    every = [name for name in agents.NAMES if not service or name != "codex"]
    names = [name for name in sys.argv[1:] if name != "--service"] or every
    phone, start = Phone(), time.monotonic()

    def step(what):
        print(f"ok     {what} ({time.monotonic() - start:.0f} s)", flush=True)

    with Relay("phone") as relay, Floon("phone", real_home=True, relay=relay.url) as f:
        made = []
        try:
            if service:
                f.serve()
            f.start()
            f.see("No agent needs you")
            fresh_app(phone, relay)
            for name in names:
                agents.start_agent(f, name)
            step(f"agents started: {', '.join(names)}")
            if service:
                f.key("C-q")
                f.until(lambda: not f.running(), "the window closed")
                pair_by_command(phone, f)
            else:
                pair(phone, f)
            step("paired")
            failed = []
            for name in names:
                try:
                    talk(phone, f, name, names.index(name) + 2, step)
                except Failed as error:
                    failed.append(name)
                    shown = "\n".join(line[29:116] for line in f.screen().split("\n"))
                    print(f"FAILED {name}: {error}\n{shown}", flush=True)
            if not service:
                web_app(phone, f)
                step("the project's web app opened")
            made = agents.sessions(f)
            if service:
                [device] = json.loads(f.cli("device", "list", "--json"))
                f.cli("device", "remove", device["id"])
            else:
                f.key("M-p")
                f.see("Phone · ")
                f.key("Up")
                f.see("Remove")
                f.key("Delete")
                f.gone("Remove")
            phone.see("^Offline · ")
            phone.tap("^Agents$")
            phone.see("^Offline$")
            step("the phone removed")
            phone.adb("shell", "am", "force-stop", APP)
            phone.adb("shell", "am", "start", "-n", f"{APP}/.MainActivity")
            phone.see("Offline", 60)
            step("opened again, it says so still")
            if failed:
                raise Failed(f"[phone] not all agents: {', '.join(failed)}")
        finally:
            made = list({*made, *agents.sessions(f)})
            f.stop()
            agents.delete(f, made)


def talk(phone, floon, name, tab, step):
    """Prompts the agent from the phone, answers it, and stops it."""
    open_agent(phone, agents.NAMES[name])
    phone.prompt("Reply with just the word pong, no tools.")
    phone.see("^pong\\.?$", 60)
    phone.rests()
    step(f"{name}: prompted, its answer read, and nothing drawn since")
    if name == "codex":
        agents.plan_mode(floon, tab)
    phone.prompt(agents.ASK)
    phone.see("^Coffee", 60)
    phone.tap("^Tea")
    phone.gone("^Coffee$|^Coffee ")
    phone.see("^(noted|tea)\\.?$", 60)
    step(f"{name}: its question answered")
    phone.prompt(agents.COUNT)
    phone.tap("Stop the agent", 30)
    phone.gone("Stop the agent")
    step(f"{name}: interrupted")


def web_app(phone, floon):
    """Opens a web app of this computer through floon, and goes back."""
    (floon.project / "index.html").write_text("<h1>Hello from the web app</h1>")
    with socket.create_server(("127.0.0.1", 0)) as free:
        port = free.getsockname()[1]
    server = subprocess.Popen([sys.executable, "-m", "http.server", str(port), "--bind", "127.0.0.1"],
                              cwd=floon.project, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        floon.click("P  pro", button=2, dx=4)
        floon.click("Settings…")
        floon.click("Open it on your phones")
        floon.click("Address", dx=12)
        floon.type(f"http://localhost:{port}")
        floon.click("Save")
        floon.gone("Open it on your phones")
        phone.tap("^Web app$")
        phone.see("Hello from the web app")
        phone.tap("^Conversation$")
        phone.see("^Prompt$")
    finally:
        server.kill()


def open_agent(phone, label):
    if not phone.find(f"^{label}, "):
        phone.tap("^Agents")
    phone.tap(f"^{label}, ")
    phone.see("^Prompt$")


if __name__ == "__main__":
    try:
        main()
    except Failed as failed:
        sys.exit(f"FAILED {failed}")
