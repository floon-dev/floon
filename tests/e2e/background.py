#!/usr/bin/env python3
"""`floon service` with the real systemd of this user: installed under a name
and with folders of its own, beside the floon you work in, and removed again.

    background.py
"""

import json
import subprocess
import time
from contextlib import contextmanager
from pathlib import Path

from floon import Floon

NAME = "floon-e2e"
UNIT = Path.home() / f".config/systemd/user/{NAME}.service"


def systemctl(*args):
    return subprocess.run(["systemctl", "--user", *args], capture_output=True, text=True).stdout.strip()


def show(what):
    return systemctl("show", NAME, "-P", what)


@contextmanager
def installed(name, **options):
    """A floon that systemd runs under `name`, removed with the block."""
    unit = UNIT.with_name(f"{name}.service")
    with Floon(name, real_home=True, env={"FLOON_SERVICE_NAME": name}, **options) as f:
        try:
            # Its first project is the test's folder, not the home folder, where
            # the system starts it.
            f.start()
            f.see("No agent needs you")
            f.quit()
            f.cli("service", "install")
            yield f
        finally:
            f.kill()
            if unit.exists():
                f.cli("service", "remove", "--force")


def main():
    begun = time.monotonic()

    def step(what):
        print(f"ok     {what} ({time.monotonic() - begun:.1f} s)", flush=True)

    with Floon("background", real_home=True, env={"FLOON_SERVICE_NAME": NAME}) as f:
        def status():
            return json.loads(f.cli("service", "status", "--json"))

        def prompt():
            f.see("No agent needs you")

        try:
            # Not while a window has the workspace, and nothing is left then.
            f.start()
            prompt()
            assert "open in a window" in f.cli("service", "install", code=1)
            assert not UNIT.exists()
            f.quit()
            assert "not installed" in f.cli("service", "start", code=1)
            assert "service install" in f.cli("project", "list", code=1)
            step("refused where it cannot be")

            said = f.cli("service", "install")
            assert "when you log in" in said and "Running" in said, said
            now = status()
            assert now["installed"] and now["running"] and now["starts"] == "login", now
            assert show("ActiveState") == "active" and show("UnitFileState") == "enabled"
            assert (show("OOMPolicy"), show("KillMode")) == ("continue", "mixed")
            step("installed")

            f.start()
            prompt()
            # Its terminals are as in a window: folders, programs, desktop.
            f.run("echo path-$(echo $PATH | grep -c \"$HOME/.local/bin\") lang-${LANG#*.} way-${WAYLAND_DISPLAY:-none}")
            f.see("path-1", "lang-UTF-8")
            print("       display:", "way-none" not in f.screen())
            f.run("sleep 300")
            f.until(lambda: status()["busy"] == 1, "it runs")
            f.quit()
            assert status()["busy"] == 1, "left running"
            for asked in ("stop", "restart", "remove"):
                assert "--force" in f.cli("service", asked, code=1)
            step("its window closed, what runs is not stopped unasked")

            # Killed, systemd starts it again, on the same workspace.
            pid = show("MainPID")
            subprocess.run(["kill", "-9", pid], check=True)
            f.until(lambda: show("MainPID") not in ("0", pid) and status()["running"], "started again", 15)
            assert status()["projects"] == 1
            step("killed, and started again by systemd")

            # From one of its own terminals, which ends with it.
            f.start()
            prompt()
            pid = show("MainPID")
            f.run(f"{f.binary} service restart --force")
            f.until(lambda: not f.running(), "the window ended", 20)
            f.until(lambda: show("MainPID") not in ("0", pid) and status()["running"], "restarted", 20)
            step("restarted from its own terminal")

            assert "Stopped" in f.cli("service", "stop")
            assert not status()["running"] and show("Result") == "success", show("Result")
            assert "service start" in f.cli("project", "list", code=1)
            assert "Running" in f.cli("service", "start")
            assert "already" in f.cli("service", "start")
            assert "runs already" in f.cli("service", "install")
            f.cli("service", "logs", "-n", "5")
            step("stopped, started, installed again")

            assert "Removed" in f.cli("service", "remove")
            assert not UNIT.exists() and not status()["installed"]
            f.until(lambda: not status()["running"], "stopped")
            assert show("LoadState") == "not-found", show("LoadState")
            step("removed")
        finally:
            if UNIT.exists():
                systemctl("disable", "--now", NAME)
                UNIT.unlink(missing_ok=True)
                systemctl("daemon-reload")
            systemctl("reset-failed", NAME)


if __name__ == "__main__":
    main()
