#!/usr/bin/env python3
"""The service and the terminal interface as two processes, each killed.

    FLOON_BIN=target/release/examples/over_socket reconnect.py
"""

import os
import signal
import subprocess
from pathlib import Path

from floon import BINARY, Floon


def serve(f):
    """Starts a service without a window; returns it and its socket."""
    service = subprocess.Popen([BINARY, "serve"], env=f.env, cwd=f.project, text=True,
                               stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                               start_new_session=True)
    return service, service.stdout.readline().strip()


def main():
    with Floon("reconnect") as f:
        service, socket = serve(f)
        try:
            f.start("connect", socket)
            f.see("NEEDS YOU", "project$")
            # The interface dies: what runs goes on, and shows again.
            f.run("sleep 1; echo out-$((40+2))")
            f.see("sleep 1")
            os.kill(int(f.tmux("display-message", "-p", "-t", "main", "#{pane_pid}")), signal.SIGKILL)
            f.until(lambda: not f.running(), "the window is gone")
            f.start("connect", socket)
            f.see("NEEDS YOU", "out-42")
            f.run("echo on-$((50+5))")
            f.see("on-55")
            # The service dies: the interface ends.
            service.kill()
            service.wait()
            f.until(lambda: not f.running(), "the interface ended")
            # Its socket is still there; the next one takes over, and ends
            # as the user quits.
            assert Path(socket).exists()
            service, socket = serve(f)
            f.start("connect", socket)
            f.see("NEEDS YOU", "project$")
            f.quit()
            assert service.wait(10) == 0
            assert not Path(socket).exists()
        finally:
            service.kill()
            service.wait()
    print("ok     reconnect")


if __name__ == "__main__":
    main()
