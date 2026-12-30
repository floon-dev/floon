#!/usr/bin/env python3
"""How fast floon is, measured as the user sees it: from a key or click to
the bytes that show it, in a pseudo-terminal of its own.

    speed.py [--save NAME] [--against NAME]    keeps or compares results

Run it alone: other work on the computer shows in the numbers.
"""

import argparse
import fcntl
import json
import os
import re
import select
import statistics
import struct
import subprocess
import sys
import termios
import time
from pathlib import Path

from floon import REPO, Floon

COLS, ROWS = 150, 42
RESULTS = REPO / "target/e2e/speed"
TOKEN = re.compile(rb"\x1b\[([?<>=]?)([\d;:]*)([ -/]*)([@-~])|\x1b[\]P_^X].*?(?:\x07|\x1b\\)|\x1b[ -/]*[0-OQ-WYZ\\`-~]", re.S)

ANSWERS = {
    b"\x1b]10;?\x07": "\x1b]10;rgb:dddd/dddd/dddd\x07",
    b"\x1b]11;?\x07": "\x1b]11;rgb:1111/1111/1111\x07",
    b"\x1b[16t": "\x1b[6;20;10t",
    b"\x1b[c": "\x1b[?62;22c",
    b"\x1b[5n": "\x1b[0n",
}


class Terminal:
    """A program in a pseudo-terminal, and what is on its screen."""

    def __init__(self, command, env, cwd):
        self.cells = [[" "] * COLS for _ in range(ROWS)]
        self.x = self.y = 0
        self.rest = b""
        master, slave = os.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
        self.process = subprocess.Popen(command, stdin=slave, stdout=slave, stderr=slave, env=env, cwd=cwd,
                                        start_new_session=True,
                                        preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0))
        os.close(slave)
        self.fd = master

    def write(self, data):
        os.write(self.fd, data.encode() if isinstance(data, str) else data)

    def pump(self, timeout):
        """Takes what the program wrote within `timeout`; whether it did."""
        if not select.select([self.fd], [], [], timeout)[0]:
            return False
        try:
            data = self.rest + os.read(self.fd, 1 << 20)
        except OSError:
            return False
        # What terminals answer at once; floon would wait for it.
        for question, answer in ANSWERS.items():
            if question in data:
                self.write(answer)
        self.rest = b""
        at = 0
        while at < len(data):
            escape = data.find(b"\x1b", at)
            text = data[at:escape if escape >= 0 else len(data)]
            if escape < 0:
                # A character cut in two waits for its rest.
                for cut in range(1, 4):
                    if len(text) >= cut and text[-cut] >= 0xC0:
                        need = 2 if text[-cut] < 0xE0 else 3 if text[-cut] < 0xF0 else 4
                        if cut < need:
                            self.rest, text = text[-cut:], text[:-cut]
                        break
            self.put(text.decode(errors="replace"))
            if escape < 0:
                break
            token = TOKEN.match(data, escape)
            if not token:
                self.rest = data[escape:]
                break
            if token[4] in (b"H", b"f") and not token[1]:
                place = [int(part or 1) for part in (token[2] or b"1;1").split(b";")] + [1]
                self.y, self.x = min(place[0], ROWS) - 1, min(place[1], COLS) - 1
            elif token[4] == b"J" and not token[1]:
                self.cells = [[" "] * COLS for _ in range(ROWS)]
            at = token.end()
        return True

    def put(self, text):
        for char in text:
            if char == "\r":
                self.x = 0
            elif char == "\n":
                self.y = min(self.y + 1, ROWS - 1)
            elif char >= " " and self.x < COLS:
                self.cells[self.y][self.x] = char
                self.x += 1

    def lines(self):
        return ["".join(line) for line in self.cells]

    def find(self, text):
        return next(((line.index(text), y) for y, line in enumerate(self.lines()) if text in line), None)

    def until(self, holds, what, timeout=30):
        """Waits until `holds`; the milliseconds it took."""
        start = time.perf_counter()
        while not holds():
            left = timeout - (time.perf_counter() - start)
            if left <= 0:
                raise TimeoutError(what + "\n" + "\n".join(self.lines()))
            self.pump(min(left, 0.5))
        return (time.perf_counter() - start) * 1000

    def see(self, text, timeout=30):
        return self.until(lambda: self.find(text), text, timeout)

    def settle(self, quiet=0.3):
        while self.pump(quiet):
            pass

    def read_for(self, seconds):
        end = time.perf_counter() + seconds
        while time.perf_counter() < end:
            self.pump(0.02)

    def click(self, at, times=1):
        x, y = at
        self.write(f"\x1b[<0;{x + 1};{y + 1}M\x1b[<0;{x + 1};{y + 1}m" * times)


def typing(terminal, count):
    """From a key to its character on the screen, each on a clear line."""
    took = []
    for index in range(count):
        char = "&%"[index % 2]
        before = sum(line.count(char) for line in terminal.lines())
        terminal.write(char)
        took.append(terminal.until(lambda: sum(line.count(char) for line in terminal.lines()) > before, "the key"))
        if index % 40 == 39:
            terminal.write("\x15")
            terminal.settle(0.05)
        time.sleep(0.004)
    terminal.write("\x15")
    terminal.settle(0.1)
    return took


def usage(pid):
    """Its own memory in MB, without the program file, of which more or less
    is loaded from run to run; and processor seconds used."""
    status = Path(f"/proc/{pid}/status").read_text()
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    ticks = int(fields[11]) + int(fields[12])
    return int(re.search(r"RssAnon:\s+(\d+)", status)[1]) / 1024, ticks / os.sysconf("SC_CLK_TCK")


def asked_for_service():
    return "--service" in sys.argv


def measure():
    results = {}

    def keep(name, values):
        values = values if isinstance(values, list) else [values]
        results[name] = {"median": statistics.median(values),
                         "p95": sorted(values)[min(len(values) - 1, int(len(values) * 0.95))], "n": len(values)}

    f = Floon("speed")
    f.shell("printf 'DB_CONNECTION=sqlite\\nDB_DATABASE=big.sqlite\\n' > .env; sqlite3 big.sqlite "
            "\"create table big(id integer primary key, name text, note text); with recursive n(i) as "
            "(select 1 union all select i + 1 from n where i < 300000) "
            "insert into big select i, 'name ' || i, hex(randomblob(20)) from n\"")

    def start():
        return Terminal([os.environ.get("FLOON_BIN", str(REPO / "target/release/floon")),
                         *os.environ.get("FLOON_ARGS", "").split()], f.env, f.project)

    def stop(terminal):
        terminal.write("\x11")
        while terminal.process.poll() is None:
            terminal.pump(0.1)
            if terminal.find("Quit floon?"):
                terminal.write("\r")
        os.close(terminal.fd)

    if asked_for_service():
        f.serve()
    starts, prompts = [], []
    for _ in range(8):
        begun = time.perf_counter()
        terminal = start()
        terminal.see("Projects")
        starts.append((time.perf_counter() - begun) * 1000)
        terminal.see("project$")
        prompts.append((time.perf_counter() - begun) * 1000)
        terminal.settle()
        stop(terminal)
    keep("start to first frame, ms", starts)
    keep("start to the shell's prompt, ms", prompts)

    terminal = start()
    terminal.see("project$")
    terminal.settle(1)
    keep("key to screen, ms", typing(terminal, 200))

    memory, before = usage(terminal.process.pid)
    keep("memory, MB", memory)
    begun = time.perf_counter()
    while time.perf_counter() - begun < 5:
        terminal.pump(0.2)
    keep("processor when idle, %", (usage(terminal.process.pid)[1] - before) / 5 * 100)

    bursts = []
    for index in range(3):
        terminal.write(f"seq 1 1500000; echo burst-{index}-$((40+2))\r")
        bursts.append(terminal.see(f"burst-{index}-42"))
        terminal.settle(0.2)
    keep("1.5 million lines printed, ms", bursts)

    # One half prints without end while the other is typed in.
    terminal.write("clear\r")
    terminal.settle(0.2)
    terminal.write("\x1br")
    terminal.until(lambda: sum(line.count("project$") for line in terminal.lines()) >= 2, "a split")
    terminal.write("while :; do seq 1 200000; done\r")
    terminal.read_for(0.5)
    terminal.write("\x1b[1;3D")
    # A key right behind it, within a millisecond, goes to the pane before.
    terminal.read_for(0.5)
    keep("key to screen beside heavy output, ms", typing_busy(terminal, 120))
    terminal.write("\x1b[1;3C")
    terminal.read_for(0.3)
    terminal.write("\x03")
    terminal.settle(0.5)

    terminal.write("\x1bn")
    terminal.see("New terminal")
    terminal.write("\r")
    terminal.see("2 project")
    terminal.settle(0.5)
    terminal.write("clear; echo second-$((40+2))\r")
    terminal.see("second-42")
    terminal.settle(0.3)
    switches = []
    for _ in range(30):
        for tab, mark in (("1 project", False), ("2 project", True)):
            x, y = next((line.index(tab), y) for y, line in enumerate(terminal.lines()) if y > 2 and tab in line)
            terminal.click((x, y))
            switches.append(terminal.until(lambda: bool(terminal.find("second-42")) == mark, tab))
            time.sleep(0.02)
    keep("tab switched, ms", switches)

    lists = []
    for _ in range(10):
        begun = time.perf_counter()
        terminal.click(terminal.find("Files ▾"))
        terminal.see("Search panels")
        lists.append((time.perf_counter() - begun) * 1000)
        terminal.write("\x1b")
        terminal.until(lambda: not terminal.find("Search panels"), "the list closed")
        terminal.settle(0.05)
    keep("list of panels opened, ms", lists)
    terminal.click(terminal.find("Files ▾"))
    terminal.see("Search panels")
    terminal.write("data+")
    terminal.see("big ")
    terminal.settle(0.5)
    # The line below Files follows the pointer.
    x, y = terminal.find("Database ▾")
    x += 18
    terminal.write(f"\x1b[<0;{x + 1};{y + 1}M")
    moves = []
    for step in range(40):
        row = y + 1 + step % 8
        terminal.write(f"\x1b[<32;{x + 1};{row + 1}M")
        moves.append(terminal.until(lambda: (terminal.find("Database ▾") or (0, 0))[1] == row, "the line moved"))
        time.sleep(0.01)
    terminal.write(f"\x1b[<0;{x + 1};{row + 1}m")
    keep("line between two panels dragged, ms", moves)
    terminal.settle(0.5)
    x, y = next((line.index("big"), y) for y, line in enumerate(terminal.lines()) if "▦ big" in line)
    begun = time.perf_counter()
    terminal.click((x, y), 2)
    terminal.see("name 1 ")
    keep("table of 300,000 rows opened, ms", (time.perf_counter() - begun) * 1000)
    terminal.settle(0.5)
    pages = []
    for _ in range(40):
        shown = terminal.lines()[10]
        terminal.write("\x1b[6~")
        pages.append(terminal.until(lambda: re.search(r"name \d+", terminal.lines()[10])
                                    and terminal.lines()[10] != shown, "the next page"))
        time.sleep(0.01)
    keep("a page further in it, ms", pages)
    keep("memory at the end, MB", usage(terminal.process.pid)[0])
    stop(terminal)
    f.stop()
    return results


def typing_busy(terminal, count):
    """As `typing`, in the left half, while the right one changes."""
    took = []

    def shown(char):
        return sum(line[29:70].count(char) for line in terminal.lines())

    for index in range(count):
        char = "&%"[index % 2]
        before = shown(char)
        terminal.write(char)
        took.append(terminal.until(lambda: shown(char) > before, "the key"))
        if index % 15 == 14:
            terminal.write("\x15")
            terminal.until(lambda: not shown("&") and not shown("%"), "the line cleared")
    terminal.write("\x15")
    return took


def main():
    asked = argparse.ArgumentParser()
    asked.add_argument("--save")
    asked.add_argument("--against")
    asked.add_argument("--service", action="store_true", help="the window on a `floon serve`")
    asked = asked.parse_args()
    results = measure()
    other = json.loads((RESULTS / f"{asked.against}.json").read_text()) if asked.against else {}
    for name, now in results.items():
        line = f"{name:40} {now['median']:9.2f}   p95 {now['p95']:9.2f}"
        if name in other:
            line += f"   was {other[name]['median']:9.2f}   p95 {other[name]['p95']:9.2f}"
        print(line)
    if asked.save:
        RESULTS.mkdir(parents=True, exist_ok=True)
        (RESULTS / f"{asked.save}.json").write_text(json.dumps(results, indent=1))


if __name__ == "__main__":
    sys.exit(main())
