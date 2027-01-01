#!/usr/bin/env python3
"""Types into floon on the hidden display, through the relay's FIFO.

    keys.py text 'npm test'         types the text
    keys.py key enter alt+r esc     presses keys, one after the other
    keys.py click 12 5              clicks the cell in column 12, row 5
    keys.py click 12 5 right        ... with the right button
    keys.py click 12 5 double       ... twice
    keys.py drag 30 10 40 10        presses at the first cell, lets go at the second
    keys.py press 30 10 , pull 40 12 , release 40 12
                                    a drag in steps, to be looked at between
    keys.py move 12 5               moves the pointer there
    keys.py wheel 12 5 down 3       turns the wheel over a cell
    keys.py wait 1.5                waits

Columns and rows count from 1, as shot.py's ruler shows them. Several
commands can follow each other, separated by a comma:

    keys.py click 12 5 , wait 0.5 , text hello , key enter
"""
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
STAGE = os.environ["SHOTS_STAGE"]
FIFO = os.path.join(STAGE, "run", "keys")

KEYS = {
    "enter": "\r", "esc": "\x1b", "tab": "\t", "shift+tab": "\x1b[Z", "backspace": "\x7f",
    "space": " ", "up": "\x1b[A", "down": "\x1b[B", "right": "\x1b[C", "left": "\x1b[D",
    "home": "\x1b[H", "end": "\x1b[F", "pageup": "\x1b[5~", "pagedown": "\x1b[6~",
    "del": "\x1b[3~", "f2": "\x1bOQ", "f4": "\x1bOS", "f7": "\x1b[18~",
    "alt+enter": "\x1b\r", "ctrl+space": "\x00",
    "alt+up": "\x1b[1;3A", "alt+down": "\x1b[1;3B", "alt+right": "\x1b[1;3C", "alt+left": "\x1b[1;3D",
    "ctrl+shift+up": "\x1b[1;6A", "ctrl+shift+right": "\x1b[1;6C", "ctrl+shift+left": "\x1b[1;6D", "ctrl+shift+down": "\x1b[1;6B",
    "ctrl+up": "\x1b[1;5A", "ctrl+down": "\x1b[1;5B",
}


def key(name):
    if name in KEYS:
        return KEYS[name]
    if name.startswith("alt+") and len(name) == 5:
        return "\x1b" + name[4]
    if name.startswith("ctrl+") and len(name) == 6:
        return chr(ord(name[5].upper()) - 64)
    raise SystemExit(f"unknown key: {name}")


def send(text):
    with open(FIFO, "w") as fifo:
        fifo.write(text)
    # The program reads what was sent as one piece: a pause keeps a lone
    # Esc from being read as the start of the next key.
    time.sleep(0.12)


def mouse(button, column, row, press=True):
    send(f"\x1b[<{button};{column};{row}{'M' if press else 'm'}")


def run(command):
    verb, *rest = command
    if verb == "text":
        # A few letters at a time, as typing does: a long text at once is
        # taken as a paste, and may lose a letter.
        text = " ".join(rest)
        with open(FIFO, "w") as fifo:
            for start in range(0, len(text), 3):
                fifo.write(text[start:start + 3])
                fifo.flush()
                time.sleep(0.012)
        time.sleep(0.12)
    elif verb == "key":
        for name in rest:
            send(key(name))
    elif verb == "click":
        column, row = int(rest[0]), int(rest[1])
        how = rest[2] if len(rest) > 2 else "left"
        button = 2 if how == "right" else 0
        for _ in range(2 if how == "double" else 1):
            mouse(button, column, row)
            mouse(button, column, row, press=False)
    elif verb == "drag":
        c1, r1, c2, r2 = map(int, rest)
        mouse(0, c1, r1)
        steps = max(abs(c2 - c1), abs(r2 - r1), 1)
        for step in range(1, steps + 1):
            mouse(32, c1 + (c2 - c1) * step // steps, r1 + (r2 - r1) * step // steps)
        mouse(0, c2, r2, press=False)
    elif verb == "press":
        mouse(0, int(rest[0]), int(rest[1]))
    elif verb == "pull":
        mouse(32, int(rest[0]), int(rest[1]))
    elif verb == "release":
        mouse(0, int(rest[0]), int(rest[1]), press=False)
    elif verb == "move":
        mouse(35, int(rest[0]), int(rest[1]))
    elif verb == "wheel":
        column, row, way = int(rest[0]), int(rest[1]), rest[2]
        for _ in range(int(rest[3]) if len(rest) > 3 else 1):
            mouse(65 if way == "down" else 64, column, row)
    elif verb == "wait":
        time.sleep(float(rest[0]))
    else:
        raise SystemExit(f"unknown command: {verb}")


def main():
    command = []
    for word in sys.argv[1:] + [","]:
        if word == ",":
            if command:
                run(command)
            command = []
        else:
            command.append(word)


main()
