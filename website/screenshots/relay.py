#!/usr/bin/env python3
"""Runs a program in a terminal of its own and passes everything through
unchanged, so the program talks to the real terminal. What is written to
the FIFO is typed into the program as well: keys, and mouse clicks as the
escape sequences a terminal would send.

    relay.py <fifo> <command> [arguments...]
"""
import fcntl
import os
import select
import signal
import sys
import termios
import tty

fifo_path, *command = sys.argv[1:]


def size_of(fd):
    return fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0" * 8)


master, slave = os.openpty()
fcntl.ioctl(master, termios.TIOCSWINSZ, size_of(0))
child = os.fork()
if child == 0:
    os.setsid()
    fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
    for fd in (0, 1, 2):
        os.dup2(slave, fd)
    os.close(master)
    os.close(slave)
    os.execvp(command[0], command)
os.close(slave)



def note_size():
    """Writes the terminal's rows and columns beside the FIFO, for the
    tools that need to know where a cell is."""
    import struct
    rows, columns, _, _ = struct.unpack("HHHH", size_of(0))
    with open(fifo_path + ".size", "w") as file:
        file.write(f"{rows} {columns}\n")


def resized(*_):
    fcntl.ioctl(master, termios.TIOCSWINSZ, size_of(0))
    note_size()


signal.signal(signal.SIGWINCH, resized)
note_size()
before = termios.tcgetattr(0)
tty.setraw(0)
if not os.path.exists(fifo_path):
    os.mkfifo(fifo_path)
# Read and write, so the FIFO never reports its end when a writer leaves.
fifo = os.open(fifo_path, os.O_RDWR | os.O_NONBLOCK)

try:
    while True:
        try:
            ready, _, _ = select.select([0, master, fifo], [], [])
        except InterruptedError:
            continue
        if master in ready:
            try:
                data = os.read(master, 65536)
            except OSError:
                break
            if not data:
                break
            os.write(1, data)
        for source in (0, fifo):
            if source in ready:
                data = os.read(source, 65536)
                while data:
                    data = data[os.write(master, data):]
finally:
    termios.tcsetattr(0, termios.TCSADRAIN, before)
