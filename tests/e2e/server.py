#!/usr/bin/env python3
"""`floon service` on a server: a container with a systemd of its own, which
one logs in to by SSH, logs out of, and boots again.

    server.py
"""

import json
import subprocess
import time
from pathlib import Path

from floon import BINARY, RUNS, Failed

NAME = "floon-test-server"


def docker(*args, check=True, **more):
    return subprocess.run(["docker", *map(str, args)], check=check, capture_output=True, text=True, **more).stdout.strip()


def main():
    begun = time.monotonic()

    def step(what):
        print(f"ok     {what} ({time.monotonic() - begun:.1f} s)", flush=True)

    docker("build", "-q", "-t", NAME, Path(__file__).parent / "server")
    keys = RUNS / "server"
    subprocess.run(["rm", "-rf", keys], check=True)
    keys.mkdir(parents=True)
    subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", keys / "key"], check=True)
    docker("rm", "-f", NAME, check=False)
    # Not privileged: only its own cgroup may be written.
    docker("run", "-d", "--name", NAME, "--security-opt", "writable-cgroups=true", "--tmpfs", "/run",
           "--tmpfs", "/run/lock", "--cap-add", "SYS_ADMIN", "--security-opt", "apparmor=unconfined",
           "-p", "127.0.0.1::22", NAME)

    def ssh(command, code=0):
        port = docker("port", NAME, "22").rsplit(":", 1)[1]
        done = subprocess.run(
            ["ssh", "-F", "none", "-i", keys / "key", "-p", port, "-o", "StrictHostKeyChecking=no",
             "-o", "UserKnownHostsFile=/dev/null", "-o", "LogLevel=ERROR", "-o", "IdentitiesOnly=yes",
             "me@127.0.0.1", command], capture_output=True, text=True, timeout=60)
        if done.returncode != code:
            raise Failed(f"[server] {command}: {done.returncode} {done.stdout}{done.stderr}")
        return done.stdout + done.stderr

    def up():
        end = time.monotonic() + 40
        while time.monotonic() < end:
            try:
                return ssh("true")
            except (Failed, IndexError, subprocess.TimeoutExpired):
                time.sleep(0.5)
        raise Failed("[server] no login: " + docker("logs", NAME, check=False)[-2000:])

    def main_pid():
        """floon's process, seen from outside any login."""
        return docker("exec", NAME, "pgrep", "-xf", "/usr/local/bin/floon serve", check=False)

    try:
        docker("cp", BINARY, f"{NAME}:/usr/local/bin/floon")
        docker("cp", keys / "key.pub", f"{NAME}:/home/me/.ssh/authorized_keys")
        docker("exec", NAME, "chown", "-R", "me:me", "/home/me")
        up()
        step("logged in")
        said = ssh("floon service install")
        assert "when the computer starts" in said and "Running" in said, said
        ssh("floon project add work --name Work")
        pid = main_pid()
        assert pid
        time.sleep(13)  # systemd ends a user's programs 10 s after the last logout.
        assert main_pid() == pid, "it runs while no one is logged in"
        step("goes on after the logout")
        docker("restart", NAME, timeout=60)
        end = time.monotonic() + 30
        while not main_pid():
            if time.monotonic() > end:
                raise Failed("[server] not started at boot")
            time.sleep(0.3)
        step("started at boot, before any login")
        up()
        status = json.loads(ssh("floon service status --json"))
        assert status["running"] and status["starts"] == "boot", status
        assert "Work" in ssh("floon project list")
        ssh("floon service remove")
        assert not main_pid()
        assert "Linger=no" in ssh("loginctl show-user me -p Linger")
        step("removed, and with it that it runs without a login")
    finally:
        docker("rm", "-f", NAME, check=False)


if __name__ == "__main__":
    main()
