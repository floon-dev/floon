"""A real floon in a real terminal, apart from the one you work in.

Each `Floon` has a folder of its own under `target/e2e/run`, with floon's
configuration, data and state, and runs in a tmux server of its own. By
default `HOME` is in that folder too. With `real_home`, for tests with real
agents, `HOME` stays, as the agents are signed in there; floon's own folders
are still apart.
"""

import os
import re
import shlex
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
MAC = sys.platform == "darwin"
# macOS takes no longer path of a socket than 103 characters, and floon's own
# folder there is long already: another place for the tests may be needed.
RUNS = Path(os.environ.get("FLOON_TEST_DIR", REPO / "target/e2e/run"))
BINARY = Path(os.environ.get("FLOON_BIN", REPO / "target/release/floon")).resolve()

TMUX = shutil.which("tmux") or "tmux"
# How much longer to wait than usual, on a slow computer.
PATIENCE = float(os.environ.get("FLOON_TEST_PATIENCE", 1))

CONFIG = """\
[ui]
animations = false
icons = "unicode"
notifications = false

[updates]
check = false
auto_install = false

[remote]
relay = "{relay}"
"""


def _stop(*_):
    raise SystemExit("stopped")


# Stopped from outside, a test still cleans up after itself.
signal.signal(signal.SIGTERM, _stop)


class Failed(AssertionError):
    """What was expected did not come; carries the screen."""


def doing(pids):
    """What the processes are doing, by their threads: for one that hangs."""
    if not MAC:
        return ""
    told = ""
    for pid in pids:
        sample = subprocess.run(["sample", str(pid), "1", "-mayDie"], capture_output=True, text=True).stdout
        calls = sample.partition("Call graph:")[2].partition("Total number in stack")[0]
        # Without the many steps of the runtime in between.
        lines = [line[:200] for line in calls.splitlines()
                 if "Thread_" in line or re.search(r"\(in floon|\(in over_socket|\(in libsystem_kernel", line)]
        told += f"\n--- process {pid}\n" + "\n".join(lines[:160])
    return told


def runs(pid):
    """Whether the process is there."""
    try:
        os.kill(int(pid), 0)
    except ProcessLookupError:
        return False
    return True


class Floon:
    def __init__(self, name, *, real_home=False, relay="ws://127.0.0.1:9", size=(150, 42), env=None):
        self.name = name
        self.size = size
        self.dir = RUNS / name
        if self.dir.exists():
            shutil.rmtree(self.dir)
        self.home = Path.home() if real_home else self.dir / "home"
        self.project = self.dir / "project"
        self.socket = f"floon-e2e-{name}"
        self.service = None
        self.binary = BINARY
        folders = {
            "XDG_CONFIG_HOME": self.dir / "config",
            "XDG_DATA_HOME": self.dir / "data",
            "XDG_STATE_HOME": self.dir / "state",
        }
        for folder in (*folders.values(), self.home, self.project):
            folder.mkdir(parents=True, exist_ok=True)
        if real_home:
            # OpenCode finds itself through these too: it stays the real one.
            for folder, real in zip(folders.values(), (".config", ".local/share", ".local/state")):
                if (Path.home() / real / "opencode").exists():
                    (folder / "opencode").symlink_to(Path.home() / real / "opencode")
        else:
            # Floon's shells are login shells, which read this one. Short: the
            # prompts of systems name the computer and the folder, however long.
            (self.home / ".bash_profile").write_text("PS1='\\W\\$ '\n")
        if MAC:
            # One folder for all three, in the home folder.
            own = self.home / "Library/Application Support/floon"
            settings, self.state, self.data = own, own, own
        else:
            settings = folders["XDG_CONFIG_HOME"] / "floon"
            self.state = folders["XDG_STATE_HOME"] / "floon"
            self.data = folders["XDG_DATA_HOME"] / "floon"
        settings.mkdir(parents=True, exist_ok=True)
        self.config = settings / "config.toml"
        self.config.write_text(CONFIG.format(relay=relay))
        # Without the desktop, what floon copies goes to tmux, not to your
        # clipboard, and nothing opens or notifies there.
        gone = ("TMUX", "TMUX_PANE", "SSH_CONNECTION", "SSH_TTY", "DISPLAY", "WAYLAND_DISPLAY",
                "DBUS_SESSION_BUS_ADDRESS")
        self.env = {k: v for k, v in os.environ.items() if k not in gone}
        self.env = {k: v for k, v in self.env.items() if not k.startswith(("CLAUDE", "ANTHROPIC"))}
        self.env.update({k: str(v) for k, v in folders.items()})
        self.env.update(HOME=str(self.home), SHELL="/bin/bash", TERM="xterm-256color")
        # Apple's bash says at each start that zsh is there.
        self.env["BASH_SILENCE_DEPRECATION_WARNING"] = "1"
        # Tests are nobody's installs.
        self.env["FLOON_NO_STATS"] = "1"
        if MAC:
            # There the desktop is always there. From afar it is left alone.
            self.env["SSH_TTY"] = "/dev/ttys000"
        self.env.update(env or {})

    # ---- running ---------------------------------------------------------

    def tmux(self, *args, check=True):
        command = [TMUX, "-L", self.socket, "-f", "/dev/null", *map(str, args)]
        return subprocess.run(command, env=self.env, check=check, capture_output=True, text=True).stdout

    def start(self, *args, window=None, colors=None):
        """Starts floon; `window` names a further one beside the first, and
        `colors` are those of the terminal, as `turn` takes them."""
        first = ("set", "-g", "window-style", colors, ";") if colors else ()
        run = shlex.join([str(BINARY), *args])
        cols, rows = self.size
        target = window or "main"
        self.tmux("start-server", ";", *first, "new-session", "-d", "-s", target, "-x", cols, "-y", rows, "-c", self.project, run,
                  ";", "set", "-g", "mouse", "on", ";", "set", "-g", "extended-keys", "on",
                  ";", "set", "-g", "status", "off", ";", "set", "-s", "escape-time", "0",
                  ";", "set", "-s", "set-clipboard", "on")
        return self

    def turn(self, colors):
        """Gives the terminal other colors, e.g. `fg=#dddddd,bg=#111111`, as
        in its menu: the keys go there, and stay until `back`."""
        self.type("\x1b[O")
        self.tmux("set", "-g", "window-style", colors)

    def back(self):
        """The keys come back to floon from the terminal's menu."""
        self.type("\x1b[I")

    def serve(self):
        """Starts `floon serve`, apart from any window; ended with the test.
        What it printed as it started is in `said`."""
        self.said = ""
        self.service = subprocess.Popen([BINARY, "serve"], env=self.env, cwd=self.project, text=True,
                                        stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                        stderr=subprocess.STDOUT, start_new_session=True)
        for line in self.service.stdout:
            self.said += line
            if "Ctrl+C" in line:
                return self.service
        raise Failed(f"[{self.name}] floon serve ended: {self.service.wait()}")

    def cli(self, *args, code=0, input=None):
        """What `floon args…` prints; it has to end with `code`, unless that is
        None. Errors, which are wrapped to the terminal, come as one line."""
        done = subprocess.run([BINARY, *map(str, args)], env=self.env, cwd=self.project, text=True,
                              input=input or "", capture_output=True, timeout=60)
        if code is not None and done.returncode != code:
            raise Failed(f"[{self.name}] floon {args} ended with {done.returncode}: {done.stdout}{done.stderr}")
        said = done.stdout + done.stderr
        return " ".join(said.split()) if code else said

    def copied(self):
        """What floon copied last."""
        return self.tmux("show-buffer", check=False).strip()

    def running(self, window="main"):
        found = subprocess.run([TMUX, "-L", self.socket, "has-session", "-t", window],
                               env=self.env, capture_output=True)
        return found.returncode == 0

    def quit(self, window="main"):
        self.key("C-q", window=window)
        self.until(lambda: not self.running(window) or "Quit floon?" in self.screen(window), "quit asked")
        if self.running(window):
            self.key("Enter", window=window)
        self.until(lambda: not self.running(window), "floon ended")

    def shell(self, script, cwd=None):
        """Runs `script` beside floon, in the project's folder."""
        return subprocess.run(script, shell=True, cwd=cwd or self.project, env=self.env, check=True,
                              capture_output=True, text=True).stdout

    def kill(self):
        """Closes the terminal windows, only this test's own, and waits until
        each floon in them saved and ended."""
        pids = self.tmux("list-panes", "-a", "-F", "#{pane_pid}", check=False).split()
        self.tmux("kill-server", check=False)
        end = time.monotonic() + 10 * PATIENCE
        while any(runs(pid) for pid in pids):
            if time.monotonic() > end:
                raise Failed(f"[{self.name}] floon still runs after its window closed: {pids}{doing(pids)}")
            time.sleep(0.02)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.stop()

    def stop(self):
        """Closes the windows, and ends the service, if one runs."""
        self.kill()
        if self.service and self.service.poll() is None:
            self.service.terminate()
            self.service.wait(10)

    # ---- seeing and doing ------------------------------------------------

    def screen(self, window="main"):
        return self.tmux("capture-pane", "-p", "-t", window, check=False)

    def backgrounds(self, window="main"):
        """The background colors on screen, as (red, green, blue)."""
        painted = self.tmux("capture-pane", "-e", "-p", "-t", window, check=False)
        return {tuple(map(int, color)) for color in re.findall(r"48;2;(\d+);(\d+);(\d+)", painted)}

    def key(self, *keys, window="main"):
        self.tmux("send-keys", "-t", window, *keys)

    def type(self, text, window="main"):
        self.tmux("send-keys", "-t", window, "-l", text)

    def paste(self, text, window="main"):
        """Pastes `text` as a terminal does."""
        self.type(f"\x1b[200~{text}\x1b[201~", window)

    def run(self, command):
        """Types `command` into the focused terminal, then Enter."""
        self.type(command)
        self.key("Enter")

    def mouse(self, code, x, y, end="M", window="main"):
        self.type(f"\x1b[<{code};{x + 1};{y + 1}{end}", window)

    def click(self, text, *, nth=0, dx=0, button=0, double=False, within=None, window="main"):
        """Clicks `text` where it shows; `within` is a range of columns."""
        x, y = self.wait_at(text, nth, within, window=window)
        for _ in range(2 if double else 1):
            self.mouse(button, x + dx, y, window=window)
            self.mouse(button, x + dx, y, "m", window=window)
        return x, y

    def panel(self, name, at="Files", area=False, window="main"):
        """Opens a panel from the list of the area that has `at`: as a tab
        there, or in a new area below it."""
        self.list_panels(at, window=window)
        self.type(name, window=window)
        self.type("+", window=window) if area else self.key("Enter", window=window)
        self.gone("Search panels", window=window)
        self.name_of(name, window=window)

    def list_panels(self, at, window="main"):
        """Opens the list of all panels in the area that has `at`."""
        x, y = self.name_of(at, window=window)
        sign = next(at for at in self.find("▾", window=window) if at[1] == y and at[0] > x)
        self.mouse(0, *sign, window=window)
        self.mouse(0, *sign, "m", window=window)
        self.see("Search panels", window=window)

    def names_of(self, name, window="main"):
        """Where the tabs called `name` are, on the top line of a frame."""
        lines = self.screen(window).split("\n")
        tops = [(x, y) for x, y in self.find(f" {name} ", window=window) if y and "╭" in lines[y][:x + 1]]
        return [(x + 1, y) for x, y in tops]

    def name_of(self, name, window="main"):
        self.until(lambda: self.names_of(name, window), f"a tab called {name}", window=window)
        return self.names_of(name, window)[0]

    def close_panel(self, name, window="main"):
        """Closes the panel `name`, which shows, with the cross in its frame."""
        x, y = self.name_of(name, window=window)
        # Its own, not that of the sidebar on the other side.
        cross = next(at for at in self.find("×", window=window) if at[1] == y and at[0] > x)
        self.mouse(0, *cross, window=window)
        self.mouse(0, *cross, "m", window=window)
        self.until(lambda: not self.names_of(name, window), f"{name} closed", window=window)

    def find(self, text, within=None, window="main"):
        found = []
        for y, line in enumerate(self.screen(window).split("\n")):
            for match in re.finditer(re.escape(text), line):
                if within is None or within[0] <= match.start() < within[1]:
                    found.append((match.start(), y))
        return found

    def wait_at(self, text, nth=0, within=None, timeout=10, window="main"):
        self.until(lambda: len(self.find(text, within, window)) > nth, f"{text!r} on screen", timeout, window)
        return self.find(text, within, window)[nth]

    def see(self, *texts, timeout=10, window="main"):
        for text in texts:
            self.until(lambda: text in self.screen(window), f"{text!r} on screen", timeout, window)

    def gone(self, text, timeout=10, window="main"):
        self.until(lambda: text not in self.screen(window), f"{text!r} gone", timeout, window)

    def until(self, holds, what, timeout=10, window="main"):
        timeout *= PATIENCE
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if holds():
                return
            time.sleep(0.05)
        pids = self.tmux("list-panes", "-a", "-F", "#{pane_pid}", check=False).split()
        shown, busy = self.screen(window), doing(pids)
        raise Failed(f"[{self.name}] not within {timeout} s: {what}\n{shown}{busy}{self.log()}{self.held_up(holds, window)}")

    def log(self):
        """The end of what floon noted itself."""
        logs = [path for path in self.dir.rglob("logs/*") if path.is_file()]
        return "".join(f"\n--- {path.name}\n" + "\n".join(path.read_text(errors="replace").splitlines()[-25:])
                       for path in sorted(logs))

    def held_up(self, holds, window):
        """Whether it came after all once something else was typed: then the
        input before was there, and floon had not read it."""
        self.tmux("send-keys", "-t", window, "-l", "\x1b[I", check=False)
        time.sleep(PATIENCE)
        return "\n--- input was held up: it came with the next" if holds() else ""
