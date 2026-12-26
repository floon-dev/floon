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

    def plugin(self, *args, **options):
        return self.cli("plugin", *args, **options)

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
        for plugin in ("notifier", "notifier-php", "test-runner", "troublemaker"):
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


def commands():
    """A plugin's commands run from menus, the list, a key and the command
    line, for the project, terminal or file they are chosen for."""
    with Plugins("plugin-commands") as f:
        config = f.config.read_text()
        f.config.write_text(config + '\n[keys.plugins]\n"test-runner.run" = "alt+t"\n')
        f.start()
        f.see("project$")
        f.plugin("add", f.copy("test-runner"), "--yes")
        f.is_("test-runner", "running")
        assert "Run the tests" in f.plugin("run", "test-runner")
        f.plugin("set", "test-runner", "tests", "echo ran >> ran.txt")
        ran = lambda: (f.project / "ran.txt").read_text().count("ran") if (f.project / "ran.txt").exists() else 0
        passed = "Test runner: The tests of project pass"
        # Its own key.
        f.key("M-t")
        f.see(passed)
        assert ran() == 1
        f.gone(passed, 15)
        # The menu of a terminal.
        f.click("project$", button=2)
        f.see("Run the tests", "Alt+T")
        f.click("Run the tests")
        f.until(lambda: ran() == 2, "run from the menu")
        f.see(passed)
        f.gone(passed, 15)
        # The list, by a search.
        f.key("M-x")
        f.see("Plugin commands", "Test runner")
        f.type("tests runner")
        f.see("Run the tests")
        f.key("Enter")
        f.until(lambda: ran() == 3, "run from the list")
        # The command line, in a project's folder and by its name.
        assert "The tests of project pass" in f.plugin("run", "test-runner", "run")
        assert "The tests of project pass" in f.plugin("run", "Test runner", "run", "--project", "project")
        assert ran() == 5
        # What goes wrong is said, wherever it was run.
        f.plugin("set", "test-runner", "tests", "echo two broke; exit 1")
        assert "The tests of project fail: two broke" in f.plugin("run", "test-runner", "run", code=1)
        f.key("M-t")
        f.see("The tests of project fail: two broke")
        assert "no command" in f.plugin("run", "test-runner", "nothing", code=1)
        # A menu has room for some, and leads to the rest.
        many = f.dir / "plugins/many"
        many.mkdir(parents=True)
        (many / "plugin.toml").write_text(
            'id = "many"\nname = "Many"\ndescription = "Has many commands"\nversion = "1.0.0"\nprotocol = 3\n'
            'main = "main.ts"\nstart = "when_used"\n'
            + "".join(f'[[commands]]\nid = "c{n}0"\ntitle = "Command {n}"\nmenus = ["terminal"]\n' for n in range(9)))
        (many / "main.ts").write_text(
            'import { floon } from "floon";\nfloon.command("c80", ({ pane }) => pane ? "here" : "nowhere");\n')
        f.plugin("add", many, "--yes")
        f.click("project$", button=2)
        f.click("More commands…")
        f.see("Plugin commands")
        f.type("command 8")
        f.gone("Command 7")
        f.key("Enter")
        f.see("Many: here")
        # Without its plugin, a key is the terminal's again.
        f.plugin("disable", "test-runner")
        f.run("cat -v")
        f.key("M-t")
        f.see("^[t")
        f.quit()


def settings():
    """What the user sets reaches the plugin, and a secret shows nowhere."""
    with Plugins("plugin-settings") as f:
        f.serve()
        f.plugin("add", f.copy("test-runner"), "--yes")
        said = f.plugin("set", "test-runner")
        assert "npm test" in said and "After each turn" in said, said
        assert "whole number" in f.plugin("set", "test-runner", "tries", "many", code=1)
        assert "on or off" in f.plugin("set", "test-runner", "after-turns", "maybe", code=1)
        assert "no setting" in f.plugin("set", "test-runner", "try", "1", code=1)
        f.plugin("set", "test-runner", "tries", "5")
        f.plugin("set", "test-runner", "after-turns", "on")
        kept = {one["id"]: one.get("value") for one in f.listed("test-runner")["settings"]}
        assert kept == {"tests": "npm test", "after-turns": True, "tries": 5}, kept
        f.plugin("set", "test-runner", "tries", "--unset")
        assert "3" in f.plugin("set", "test-runner")
        # A secret is asked for, kept for the user alone and never told.
        f.plugin("add", f.copy("notifier"), "--yes")
        f.plugin("set", "notifier", "token", input="tk_hidden\n")
        file = f.data / "plugins/settings.json"
        assert "tk_hidden" in file.read_text() and file.stat().st_mode & 0o777 == 0o600
        assert "tk_hidden" not in f.plugin("list", "--json") + f.plugin("set", "notifier")
        assert f.listed("notifier")["settings"][0]["is_set"]
        f.plugin("remove", "notifier")
        assert "tk_hidden" not in file.read_text()


USED = {
    "plugin.toml": """id = "helper"
name = "Helper"
description = "Only runs when it is used"
version = "1.0.0"
protocol = 3
main = "main.ts"
start = "when_used"
rights = ["workspace.read"]

[[commands]]
id = "say"
title = "Say the file"
menus = ["file"]

[[commands]]
id = "crash"
title = "Crash"
""",
    "main.ts": """import { floon } from "floon";

console.log("started");
floon.command("say", async ({ file }) => {
  const { workspace } = await floon.now("workspace.changed");
  return `${workspace.projects.length} project, for ${file ?? "nothing"}`;
});
floon.command("crash", () => process.exit(7));
""",
}


def used():
    """One that only has commands starts when it is used, and rests after."""
    with Plugins("plugin-used") as f:
        folder = f.dir / "plugins/helper"
        folder.mkdir(parents=True)
        for name, text in USED.items():
            (folder / name).write_text(text)
        f.serve()
        f.plugin("add", folder, "--yes")
        f.is_("helper", "waiting")
        assert not ours(folder) and "starts when used" in f.plugin("list")
        (f.project / "a.txt").write_text("a")
        assert "1 project, for nothing" in f.plugin("run", "helper", "say")
        assert str(f.project / "a.txt") in f.plugin("run", "helper", "say", "--file", "a.txt")
        f.is_("helper", "running")
        assert f.log("helper").count("started") == 1
        # What it was asked fails with it, and it can be used again.
        assert f.plugin("run", "helper", "crash", code=1)
        assert "for nothing" in f.plugin("run", "helper", "say")
        assert f.log("helper").count("started") == 2
        f.is_("helper", "waiting", timeout=45)
        f.until(lambda: not ours(folder), "its programs ended", 5)
        assert "for nothing" in f.plugin("run", "helper", "say")


class Ntfy(HTTPServer):
    """Takes what the notifiers post."""

    class Takes(BaseHTTPRequestHandler):
        def do_POST(self):
            body = self.rfile.read(int(self.headers["Content-Length"])).decode()
            self.server.tokens.add(self.headers["Authorization"])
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
        self.tokens = set()
        threading.Thread(target=self.serve_forever, daemon=True).start()


def notifiers(f, ntfy):
    """Both notifiers running, posting to `ntfy`."""
    for plugin, main in (("notifier", "main.ts"), ("notifier-php", "main.php")):
        folder = f.copy(plugin)
        for file in (folder / "plugin.toml", folder / main):
            file.write_text(file.read_text().replace("18080", str(ntfy.server_port)))
        assert "Runs" in f.plugin("add", folder, "--yes")
    f.plugin("set", "notifier", "token", input="tk_test\n")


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
            assert ntfy.tokens == {"Bearer tk_test", None}, ntfy.tokens
            # Tests that always fail are sent to it twice, and not again.
            f.plugin("add", f.copy("test-runner"), "--yes")
            f.plugin("set", "test-runner", "tests",
                     "echo There is nothing to fix. Use no tools, just reply with the word ok.; exit 1")
            f.plugin("set", "test-runner", "tries", "2")
            f.plugin("set", "test-runner", "after-turns", "on")
            prompt(f, "Reply with just the word pong, no tools.")
            f.logs("test-runner", "Not sent again: sent 2 times in a row", timeout=240)
            time.sleep(10)
            log = f.log("test-runner")
            assert log.count("Sent to the agent") == 2 and log.count("Not sent again") == 1, log
        finally:
            made = sessions(f)
            f.kill()
            delete(f, made)


SCENARIOS = [life, limits, trouble, crashes, ends, commands, settings, used]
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
    with ThreadPoolExecutor(8) as beside:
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
