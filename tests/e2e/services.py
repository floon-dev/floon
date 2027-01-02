"""What the tests need beside floon: a relay and an SSH server of their own,
and the databases of `crates/database/tests/seed/seed.sh`, in Docker."""

import base64
import functools
import getpass
import http.server
import json
import os
import shutil
import socket
import subprocess
import threading
import time
import urllib.request
from pathlib import Path

from floon import REPO, RUNS

STATS = Path(os.environ.get("FLOON_STATS_BIN", REPO / "target/release/floon-stats"))
RELAY = Path(os.environ.get("FLOON_RELAY_BIN", REPO / "target/release/floon-relay"))
MYSQL = "mysql://root:pw@127.0.0.1:53307/shop"
MARIADB = "mysql://root:pw@127.0.0.1:53306/shop"
POSTGRES = "postgres://postgres:pw@127.0.0.1:55432/shop"


def free_port():
    with socket.socket() as found:
        found.bind(("127.0.0.1", 0))
        return found.getsockname()[1]


def wait_for(port, timeout=10):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        with socket.socket() as tried:
            if tried.connect_ex(("127.0.0.1", port)) == 0:
                return
        time.sleep(0.05)
    raise TimeoutError(f"nothing answers on port {port}")


class Server:
    def __init__(self, *command, port, log):
        self.port = port
        self.log = open(log, "w")
        self.process = subprocess.Popen(command, stdout=self.log, stderr=self.log)
        wait_for(port)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.process.terminate()
        self.process.wait(5)
        self.log.close()


class Relay(Server):
    def __init__(self, name):
        RUNS.mkdir(parents=True, exist_ok=True)
        port = free_port()
        super().__init__(RELAY, "--listen", f"127.0.0.1:{port}", port=port, log=RUNS / f"{name}-relay.log")
        self.url = f"ws://127.0.0.1:{port}"


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass


class Stats(Server):
    """Takes what floon counts; `plugins` are those of the public list."""

    PASSWORD = "only for the test"

    def __init__(self, name, plugins):
        folder = RUNS / f"{name}-stats"
        shutil.rmtree(folder, ignore_errors=True)
        folder.mkdir(parents=True)
        (folder / "password").write_text(self.PASSWORD)
        (folder / "plugins").write_text(json.dumps([{"name": f"{plugin}.json"} for plugin in plugins]))
        files = functools.partial(Quiet, directory=folder)
        self.list = http.server.ThreadingHTTPServer(("127.0.0.1", 0), files)
        threading.Thread(target=self.list.serve_forever, daemon=True).start()
        port = free_port()
        super().__init__(STATS, "--listen", f"127.0.0.1:{port}", "--data", folder / "numbers.sqlite",
                         "--password-file", folder / "password",
                         "--plugins", f"http://127.0.0.1:{self.list.server_port}/plugins",
                         port=port, log=folder / "log")
        self.url = f"http://127.0.0.1:{port}"

    def __exit__(self, *of):
        super().__exit__(*of)
        self.list.shutdown()

    def installs(self):
        """How often each app and each plugin was installed."""
        numbers = self.numbers()
        plugins = {name.split("/")[1]: sum(days) for name, days in numbers["plugins"].items()}
        return {"apps": {app: sum(days) for app, days in numbers["installs"].items()}, "plugins": plugins}

    def numbers(self):
        """What the dashboard shows, for each day."""
        known = base64.b64encode(f":{self.PASSWORD}".encode()).decode()
        asked = urllib.request.Request(f"{self.url}/dashboard", headers={"Authorization": f"Basic {known}"})
        with urllib.request.urlopen(asked) as answer:
            page = answer.read().decode()
        return json.loads(page.split('id="numbers">')[1].split("</script>")[0])


class Ssh(Server):
    """An SSH server of this user on this computer, on a port of its own,
    that takes only keys made for the test."""

    def __init__(self, name):
        folder = RUNS / f"{name}-ssh"
        subprocess.run(["rm", "-rf", folder], check=True)
        folder.mkdir(parents=True)
        folder.chmod(0o700)
        for key, kind, phrase in (("host", "ed25519", ""), ("client_plain", "ed25519", ""),
                                  ("client_pass", "ed25519", "open sesame"), ("client_rsa", "rsa", "")):
            subprocess.run(["ssh-keygen", "-q", "-t", kind, "-N", phrase, "-f", folder / key], check=True)
        keys = "".join(path.read_text() for path in folder.glob("client_*.pub"))
        (folder / "authorized_keys").write_text(keys)
        port = free_port()
        (folder / "config").write_text(
            f"Port {port}\nListenAddress 127.0.0.1\nHostKey {folder}/host\nPidFile none\n"
            f"AuthorizedKeysFile {folder}/authorized_keys\nStrictModes no\nUsePAM no\n"
            "PasswordAuthentication no\nKbdInteractiveAuthentication no\n")
        self.keys = folder
        self.at = f"{getpass.getuser()}@127.0.0.1:{port}"
        super().__init__("/usr/sbin/sshd", "-D", "-e", "-f", folder / "config",
                         port=port, log=RUNS / f"{name}-sshd.log")
