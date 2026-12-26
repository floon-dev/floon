#!/usr/bin/env python3
"""Plugins in a real floon: made, allowed, limited, changed, gone wrong and
removed, from the command line.

    plugins.py [name…]             FLOON_BIN=… for another floon than target/release/floon
    plugins.py --agents [name…]    the notifier told what real agents do

What runs and checks plugins is fetched once for all, to target/e2e/tools.
"""

import json
import re
import shutil
import subprocess
import sys
import threading
import time
import traceback
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

from floon import REPO, Floon
from services import free_port

PLUGINS = REPO / "tests/plugins"
TOOLS = REPO / "target/e2e/tools"


class Plugins(Floon):
    """A floon with the tools that are fetched already."""

    def __init__(self, name, **options):
        super().__init__(name, **options)
        TOOLS.mkdir(parents=True, exist_ok=True)
        (self.data / "plugins").mkdir(parents=True)
        (self.data / "plugins/tools").symlink_to(TOOLS)

    def plugin(self, *args, code=0):
        return self.cli("plugin", *args, code=code)

    def copy(self, plugin, **does):
        """One of the test plugins, in a folder of its own."""
        folder = self.dir / "plugins" / plugin
        if not folder.exists():
            shutil.copytree(PLUGINS / plugin, folder)
        if does:
            secret = self.dir / "secret"
            secret.write_text("not for plugins")
            told = {"project": str(self.project), "secret": str(secret), "state": str(self.state), "port": 1, **does}
            (folder / "does.json").write_text(json.dumps(told))
        return folder

    def listed(self, plugin):
        for one in json.loads(self.plugin("list", "--json")):
            if one["id"] == plugin:
                return one
        return None

    def is_(self, plugin, state, timeout=15):
        self.until(lambda: self.listed(plugin)["state"]["is"] == state, f"{plugin} {state}", timeout)
        return self.listed(plugin)

    def log(self, plugin):
        return self.plugin("log", plugin)

    def logs(self, plugin, text, times=1, timeout=15):
        self.until(lambda: self.log(plugin).count(text) >= times, f"{text!r} in the log", timeout)


def life():
    """Made, changed, checked, turned off and on, kept over a restart,
    removed: with floon in a window."""
    with Plugins("plugin-life") as f:
        # Without a floon that runs, it is made all the same.
        assert "does not run" in f.plugin("new", "early", code=1)
        assert (f.project / "early/main.ts").exists()
        f.start()
        f.see("project$")
        said = f.plugin("new", "ci-status")
        assert "Runs" in said and "Read your agents' conversations" in said, said
        f.logs("ci-status", "Projects: project")
        folder = f.project / "ci-status"
        assert "Right" in f.plugin("check", "ci-status")
        # A change starts it again, soon.
        main = folder / "main.ts"
        began = time.monotonic()
        main.write_text(main.read_text() + '\nconsole.log("changed", 1);\n')
        f.logs("ci-status", "changed 1")
        assert time.monotonic() - began < 3
        # What does not fit is found before it runs, and what goes wrong
        # says where.
        main.write_text('import { floon } from "floon";\nfloon.call("agent.prompt", { text: 1 });\n')
        said = f.plugin("check", "ci-status", code=1)
        assert "main.ts(2," in said and "not assignable" in said, said
        f.logs("ci-status", "do not fit `agent.prompt`")
        f.logs("ci-status", "main.ts:2")
        main.write_text('import { floon } from "floon";\n\nawait floon.call("agent.interrupt", { pane: "01MAQ3SHTDK9TKBQMNVRVW5CSD" });\n')
        f.logs("ci-status", "This needs the right `agents`")
        f.logs("ci-status", "main.ts:3")
        main.write_text((REPO / "crates/plugins/template/main.ts").read_text())
        f.is_("ci-status", "running")
        # A library from npm is fetched by itself, and its types are known.
        (folder / "package.json").write_text('{ "dependencies": { "ms": "2.1.3", "@types/ms": "2.1.0" } }')
        main.write_text('import ms from "ms";\nimport "floon";\nconst long: string = ms(60000);\nconsole.log("lasts", long);\n')
        f.logs("ci-status", "lasts 1m", timeout=30)
        assert "Right" in f.plugin("check", "ci-status")
        main.write_text((REPO / "crates/plugins/template/main.ts").read_text())
        # A manifest that is wrong stops it, and says so.
        manifest = folder / "plugin.toml"
        right = manifest.read_text()
        manifest.write_text(right.replace("rights", "right"))
        assert "unknown field" in f.is_("ci-status", "failed")["state"]["message"]
        # Asking for more waits for the user.
        manifest.write_text(right.replace("net = []", 'net = ["example.com"]'))
        assert f.is_("ci-status", "asks")["access"]["net"] == ["example.com"]
        assert "Not allowed" in f.plugin("allow", "ci-status")
        f.is_("ci-status", "asks")
        assert "Reach example.com" in f.plugin("allow", "ci-status", "--yes")
        f.is_("ci-status", "running")
        f.plugin("disable", "ci-status")
        f.is_("ci-status", "off")
        f.plugin("add", "early", "--yes")
        f.quit()
        f.start()
        f.see("project$")
        f.is_("early", "running")
        f.is_("ci-status", "off")
        f.plugin("enable", "Ci Status")
        f.is_("ci-status", "running")
        f.plugin("remove", "ci-status")
        assert f.listed("ci-status") is None and main.exists()
        f.until(lambda: not (f.data / "plugins/data/ci-status").exists(), "what it kept is gone")
        # A second window has no plugins, and the first keeps them.
        f.start(window="second")
        f.see("project$", window="second")
        f.quit("second")
        f.is_("early", "running")
        # The guide's own example is right.
        guide = f.plugin("docs")
        assert "](../" not in guide and "agent.prompt" in f.plugin("docs", "--reference")
        (f.project / "early/main.ts").write_text(re.search("```ts\n(.*?)```", guide, re.S)[1])
        assert "Right" in f.plugin("check", "early")
        for plugin in ("notifier", "notifier-php", "troublemaker"):
            assert "Right" in f.plugin("check", f.copy(plugin))


def limits():
    """A plugin reaches what it was allowed, and nothing else."""
    with Plugins("plugin-limits") as f, HTTPServer(("127.0.0.1", 0), BaseHTTPRequestHandler) as here:
        f.serve()
        folder = f.copy("troublemaker", does="try", port=here.server_port)
        f.plugin("add", folder, "--yes")
        f.logs("troublemaker", "tried everything", timeout=30)
        came = json.loads((f.data / "plugins/data/troublemaker/came.json").read_text())
        assert not (f.data / "plugins/data/troublemaker/escaped").exists()
        for allowed in ("data", "web", "own"):
            assert came.pop(allowed) == "ok", (allowed, came, f.log("troublemaker"))
        assert came.pop("told") == ["workspace.changed"] and came.pop("rights") == ["workspace.read", "files.read", "git.read"]
        for name in ("prompt", "rename", "plugins", "stop", "screens",
                     "folder_outside", "find_outside", "file_outside", "own_repository"):
            assert came.pop(name) == "not_allowed", (name, came)
        assert "ok" not in came.values(), came
        assert "Not allowed to reach example.org" in f.log("troublemaker")
        assert not f.listed("troublemaker")["full_access"]


def trouble():
    """Whatever goes wrong with a plugin stays with it."""
    with Plugins("plugin-trouble") as f:
        f.start()
        f.see("project$")
        folder = f.copy("troublemaker", does="end")
        f.plugin("add", folder, "--yes")
        f.is_("troublemaker", "ended")

        def goes(does):
            f.copy("troublemaker", does=does)

        def quick(what):
            """floon answers as ever meanwhile."""
            worst = 0
            for n in range(12):
                began = time.monotonic()
                f.run(f"clear; echo {what}-$(({n}+100))")
                f.see(f"{what}-{n + 100}")
                worst = max(worst, time.monotonic() - began)
            assert worst < 1, worst

        goes("crash")
        f.logs("troublemaker", "It starts again in 2 s")
        assert "on purpose" in f.log("troublemaker")
        goes("long_line")
        f.logs("troublemaker", "a line longer than 4 MB")
        goes("flood")
        f.is_("troublemaker", "running")
        quick("flood")
        logs = f.state / "logs/plugins"
        assert sum(log.stat().st_size for log in logs.iterdir()) < 3 << 20
        goes("hang")
        f.is_("troublemaker", "running")
        quick("hang")
        # One that hangs still ends when floon wants it to.
        f.plugin("disable", "troublemaker")
        f.until(lambda: not ours(folder), "its programs ended", 5)
        f.quit()


def crashes():
    """One that keeps crashing stays off, until its files change."""
    with Plugins("plugin-crashes") as f:
        f.serve()
        folder = f.copy("troublemaker", does="crash")
        f.plugin("add", folder, "--yes")
        # 1 + 2 + 4 + 8 seconds between five crashes.
        state = f.is_("troublemaker", "failed", timeout=40)["state"]
        assert "5 times in a row" in state["message"], state
        f.copy("troublemaker", does="end")
        f.is_("troublemaker", "ended")
        # It never says who it is.
        (folder / "main.ts").write_text("setInterval(() => {}, 1000);\n")
        f.logs("troublemaker", "did not initialize within 15 seconds", timeout=25)


def ours(folder):
    """The processes that run in `folder`."""
    found = []
    for process in Path("/proc").glob("[0-9]*"):
        try:
            if str(folder) in (process / "cmdline").read_text():
                found.append(process.name)
        except OSError:
            pass
    return found


def ends():
    """No plugin outlives its floon, however that ends."""
    with Plugins("plugin-ends") as f:
        folder = f.copy("troublemaker", does="hang")
        service = f.serve()
        f.plugin("add", folder, "--yes")
        f.is_("troublemaker", "running")
        assert ours(folder)
        service.kill()
        service.wait()
        f.until(lambda: not ours(folder), "its programs ended", 5)
        service = f.serve()
        f.is_("troublemaker", "running")
        service.terminate()
        service.wait(10)
        f.until(lambda: not ours(folder), "its programs ended", 5)


class Ntfy(HTTPServer):
    """Takes what the notifiers post."""

    class Takes(BaseHTTPRequestHandler):
        def do_POST(self):
            body = self.rfile.read(int(self.headers["Content-Length"])).decode()
            self.server.taken.append(body)
            self.send_response(200)
            self.send_header("Content-Length", "2")
            self.end_headers()
            self.wfile.write(b"ok")

        def log_message(self, *_):
            pass

    def __init__(self):
        super().__init__(("127.0.0.1", 0), self.Takes)
        self.taken = []
        threading.Thread(target=self.serve_forever, daemon=True).start()


def notifiers(f, ntfy):
    """Both notifiers running, posting to `ntfy`."""
    for plugin, main in (("notifier", "main.ts"), ("notifier-php", "main.php")):
        folder = f.copy(plugin)
        for file in (folder / "plugin.toml", folder / main):
            file.write_text(file.read_text().replace("18080", str(ntfy.server_port)))
        assert "Runs" in f.plugin("add", folder, "--yes")


def agent(name):
    from agents import delete, prompt, sessions, start_agent
    ntfy = Ntfy()
    with Plugins(f"plugin-{name}", real_home=True) as f:
        f.start()
        f.see("NEEDS YOU")
        notifiers(f, ntfy)
        try:
            start_agent(f, name)
            # Only a turn of 10 s and more is worth a notification.
            prompt(f, "Count from 1 to 1000, one number per line, no tools, nothing left out.")
            for said in ("project is done", "php: done"):
                f.until(lambda: said in ntfy.taken, f"{said!r} posted: {ntfy.taken}", 120)
        finally:
            made = sessions(f)
            f.kill()
            delete(f, made)


SCENARIOS = [life, limits, trouble, crashes, ends]
AGENTS = ["claude", "codex", "opencode", "antigravity"]


def main():
    names = [name for name in sys.argv[1:] if name != "--agents"]
    if "--agents" in sys.argv:
        run = {name: (lambda name=name: agent(name)) for name in names or AGENTS}
    else:
        run = {one.__name__: one for one in SCENARIOS if not names or one.__name__ in names}
        # Fetched before the scenarios share it.
        with Plugins("plugin-tools") as f:
            f.plugin("new", "tools", code=1)
            f.cli("plugin", "check", "tools")
    failed = 0
    with ThreadPoolExecutor(5) as beside:
        for name, done in [(name, beside.submit(one)) for name, one in run.items()]:
            try:
                done.result()
                print(f"  ✓ {name}")
            except (Exception, SystemExit) as err:
                failed += 1
                where = traceback.extract_tb(err.__traceback__)[-1]
                print(f"  ✗ {name}, line {where.lineno}: {str(err)[:3000]}")
    raise SystemExit(failed)


if __name__ == "__main__":
    main()
