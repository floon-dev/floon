#!/usr/bin/env python3
"""Runs `crates/database`'s live tests against real databases, all at once:
MySQL (first through SSH), MariaDB and PostgreSQL in Docker, and SQLite.
Start the databases once with `crates/database/tests/seed/seed.sh up`."""

import json
import os
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

from floon import REPO, RUNS
from services import MARIADB, MYSQL, POSTGRES, Ssh

SQLITE = REPO / "target/floon-test.sqlite"


def built():
    """The compiled tests, by name."""
    told = subprocess.run(["cargo", "test", "-p", "database", "--no-run", "--message-format=json"],
                          cwd=REPO, check=True, capture_output=True, text=True).stdout
    found = (json.loads(line) for line in told.splitlines())
    return {it["target"]["name"]: it["executable"] for it in found if it.get("executable")}


def chain(name, steps):
    """Runs `steps` one after another; returns what failed."""
    start, failed = time.monotonic(), []
    for command, env in steps:
        done = subprocess.run(command, cwd=REPO / "crates/database", env=os.environ | env,
                              capture_output=True, text=True)
        if done.returncode:
            failed.append(done.stdout + done.stderr)
    return name, time.monotonic() - start, failed


def main():
    tests = built()
    subprocess.run([REPO / "crates/database/tests/seed/seed.sh", "seed"], check=True, capture_output=True)

    def live(test, **env):
        return [tests["live"], "--ignored", "--exact", test], env

    def changes(url):
        return [tests["changes"], "--ignored"], {"FLOON_TEST_DATABASE": url}

    def empty(url):
        return url.removesuffix("/shop") + "/changes"

    with Ssh("databases") as ssh, ThreadPoolExecutor(8) as pool:
        # The test trusts the server in `~/.ssh`: in a home of its own.
        home = RUNS / "databases-home"
        subprocess.run(["rm", "-rf", home], check=True)
        (home / ".ssh").mkdir(parents=True)
        through = {"FLOON_TEST_SSH": ssh.at, "FLOON_TEST_SSH_KEYS": str(ssh.keys), "HOME": str(home)}
        chains = {
            "ssh, mysql": [live("through_ssh", FLOON_TEST_MYSQL=MYSQL, **through),
                           live("mysql", FLOON_TEST_MYSQL=MYSQL)],
            "mariadb": [live("mysql", FLOON_TEST_MYSQL=MARIADB, FLOON_TEST_MYSQL_IS_MARIADB="1")],
            "postgres": [live("postgres", FLOON_TEST_POSTGRES=POSTGRES)],
            "sqlite": [live("sqlite", FLOON_TEST_SQLITE=str(SQLITE))],
            "changes: mysql": [changes(empty(MYSQL))],
            "changes: mariadb": [changes(empty(MARIADB))],
            "changes: postgres": [changes(empty(POSTGRES))],
            "changes: sqlite": [changes("sqlite")],
        }
        bad = 0
        for done in [pool.submit(chain, name, steps) for name, steps in chains.items()]:
            name, took, failed = done.result()
            print(f"{'FAILED' if failed else 'ok    '} {name} ({took:.1f} s)")
            bad += len(failed)
            print("\n".join(failed), end="")
    return bad


if __name__ == "__main__":
    sys.exit(main())
