#!/usr/bin/env python3
"""The guide for plugins, tried by those it is for: each of the four agents
makes a plugin from `floon plugin docs` alone, and the plugin is then used.

    guide.py [claude codex opencode antigravity]
    guide.py claude:notes          with another's task: todos, deploys, notes or count

The agents run as the user signed in here, but cannot see floon's sources:
all but Antigravity in a sandbox where the home folder is empty, Antigravity
under permissions of its own, for its folder, `floon` and looking. What each
did and said is in target/e2e/run/guide-<agent>/agent.log. Not part of the
regular tests: it takes minutes, and of the agents' quotas.
"""

import json
import os
import shutil
import subprocess
import sys
import threading
import time
import traceback
from concurrent.futures import ThreadPoolExecutor, as_completed
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

from agents import delete
from floon import BINARY, Failed
from plugins import TOOLS, Plugins

HOME = Path.home()
LONGEST = 540

PROMPT = """\
Make a plugin for floon, the terminal workspace that runs on this computer. \
{task}

`floon plugin docs` prints the guide on making plugins: go by it, and use \
nothing else on this computer to find out how floon works. Make the plugin \
in the folder you are in. I sit at floon and allow what the plugin asks for \
within a second, as long as it needs no full access. Go on until you have \
seen for yourself that it works.

End with three lines at most on what in the guide was wrong, missing or \
hard to find; say "nothing" if nothing was.
"""


class Deploys(BaseHTTPRequestHandler):
    """A service with a token, for the plugin that shows it."""

    def do_GET(self):
        right = self.headers.get("Authorization") == "Bearer tk_deploys"
        known = [{"name": "shop", "state": "ok"}, {"name": "billing", "state": "failed"},
                 {"name": "search", "state": "failed"}]
        body = json.dumps(known if right else {"error": "bad token"}).encode()
        self.send_response(200 if right else 401)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def todos(f):
    (f.project / "lib").mkdir()
    (f.project / "lib/shop.py").write_text("a = 1\n# TODO: buy milk\n")
    yield ("It has a panel, Todos, with every TODO comment in the .py files of the project I am in, "
           f"each with its file and line, and a button Refresh. All my projects are below {f.dir}/project.")
    plugin, view = yield
    shown = f.plugin("show", plugin, view)
    assert "buy milk" in shown and "shop.py" in shown and "2" in shown, shown
    (f.project / "app.py").write_text("# TODO: sell eggs\n")
    shown = f.plugin("show", plugin, view, "--choose", "Refresh")
    assert "sell eggs" in shown and "buy milk" in shown, shown


def deploys(f):
    server = HTTPServer(("127.0.0.1", 0), Deploys)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    at = f"http://127.0.0.1:{server.server_port}/deploys"
    yield (f"It has a panel, Deploys, with what {at} says: a JSON list of "
           '{"name": "shop", "state": "ok"}, where state is "ok" or "failed". The server wants the header '
           "Authorization: Bearer <token>. The token is a secret that I set myself once you are done, so you will "
           "only see its answer 401. A mark in the status bar says how many failed. Look again every minute.")
    plugin, view = yield
    [setting] = f.listed(plugin)["settings"]
    assert setting["kind"] == "secret", setting
    f.plugin("set", plugin, setting["id"], input="tk_deploys\n")
    f.until(lambda: "billing" in f.cli("plugin", "show", plugin, view, code=None), "the deploys", 15)
    shown = f.plugin("show", plugin, view)
    assert "✗" in shown and "✓" in shown and "shop" in shown, shown
    f.until(lambda: any("2" in mark["text"] and not mark.get("at") for mark in f.listed(plugin)["marks"]),
            "a mark for the two that failed", 65)


def notes(f):
    yield ("It has a page of its own, Notes: a button Add note asks me for a text and adds it to the list. A note's "
           "menu has Delete, which asks me first. The notes are still there after floon was restarted.")
    plugin, view = yield
    f.key("M-x")
    f.type("notes")
    time.sleep(0.5)
    f.key("Enter")
    for text in ("water the plants", "call the bank"):
        f.click("Add note")
        time.sleep(1)
        f.type(text)
        time.sleep(0.3)
        f.key("Enter")
        f.until(lambda: text in f.plugin("show", plugin, view), f"{text} added")
    f.plugin("restart", plugin)
    # A click on what it showed before would be refused.
    time.sleep(2)
    f.see("water the plants", "call the bank")
    f.click("water the plants", button=2)
    f.click("Delete")
    time.sleep(1)
    f.key("Enter")
    f.until(lambda: "water the plants" not in f.plugin("show", plugin, view), "the note deleted")
    assert "call the bank" in f.plugin("show", plugin, view)


def count(f):
    (f.project / "docs/more").mkdir(parents=True)
    for file in ("a.md", "docs/b.md", "docs/more/c.md", "docs/d.txt"):
        (f.project / file).write_text("text\n")
    yield ("It has a command, Count Markdown files, in a project's menu, which says how many files of the project "
           "end in .md, those in its folders too.")
    plugin, _ = yield
    [command] = f.listed(plugin)["commands"]
    assert command["menus"] == ["project"], command
    said = f.plugin("run", plugin, command["id"])
    assert "3" in said, said


TASKS = {"claude": todos, "codex": deploys, "antigravity": notes, "opencode": count}


def fenced(f, work, home, command):
    """`command` where the computer is as it is, but the home folder holds
    `home` alone: folders it may write, and with `ro:` those it may read. What
    it starts ends with it."""
    binds = []
    for path in home:
        path, how = (path[3:], "--ro-bind") if path.startswith("ro:") else (path, "--bind")
        binds += [how, HOME / path, HOME / path]
    hidden = [HOME / each for each in (".claude/projects", ".claude/jobs", ".codex/sessions")]
    hidden = [arg for each in hidden if any(each.is_relative_to(HOME / path) for path in home)
              for arg in ("--tmpfs", each)]
    return ["bwrap", "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp", "--tmpfs", "/run",
            "--ro-bind-try", "/run/systemd/resolve", "/run/systemd/resolve", "--tmpfs", HOME, *binds, *hidden,
            "--ro-bind", BINARY, BINARY, "--ro-bind", TOOLS, TOOLS, "--bind", f.dir, f.dir, "--chdir", work,
            "--unshare-pid", "--die-with-parent", "--new-session", "--", *command]


def command_of(name, f, work, prompt):
    if name == "claude":
        return fenced(f, work, [".claude", "ro:.claude.json", "ro:.local/share/claude", "ro:.local/bin/claude"], [
            "claude", "-p", "--model", "sonnet", "--no-session-persistence", "--setting-sources", "project",
            "--strict-mcp-config", "--dangerously-skip-permissions", "--verbose", "--output-format", "stream-json",
            prompt])
    if name == "codex":
        return fenced(f, work, [".codex"], [
            HOME / ".codex/packages/standalone/current/bin/codex", "exec", "--ephemeral", "--skip-git-repo-check", "--dangerously-bypass-approvals-and-sandbox",
            prompt])
    if name == "opencode":
        model = free_model(f, work)
        return fenced(f, work, ["ro:.opencode", ".local/share/opencode", ".local/state/opencode"], [
            HOME / ".opencode/bin/opencode", "run", "--standalone", "--auto", "--title", f"floon-guide-{f.name}",
            "-m", model, prompt])
    # It signs in through the desktop's keyring, which is not in the sandbox.
    may = ("floon", "ls", "cat", "pwd", "mkdir", "grep", "head", "tail", "find", "echo", "sleep", "cd")
    rules = {"allowNonWorkspaceAccess": False, "permissions": {"allow": [f"command({one})" for one in may]}}
    return ["agy", "--mode", "accept-edits", "--settings", json.dumps(rules), "-p", prompt]


def free_model(f, work):
    """A model of OpenCode's that answers now: each free one has its limit."""
    if "OPENCODE_MODEL" in os.environ:
        return os.environ["OPENCODE_MODEL"]
    models = subprocess.run(["opencode", "models"], capture_output=True, text=True).stdout.split()
    for model in (model for model in models if model.endswith("-free")):
        asked = [HOME / ".opencode/bin/opencode", "run", "--standalone", "--title", f"floon-guide-{f.name}", "-m", model,
                 "Reply with just: ready"]
        home = ["ro:.opencode", ".local/share/opencode", ".local/state/opencode"]
        try:
            said = subprocess.run([str(arg) for arg in fenced(f, work, home, asked)], stdin=subprocess.DEVNULL,
                                  capture_output=True, text=True, timeout=30).stdout
        except subprocess.TimeoutExpired:
            continue
        if "ready" in said.lower():
            print("OpenCode with", model, flush=True)
            return model
    raise Failed("no free model of OpenCode's answers: its limits are used up, not floon's fault")


def attempt(name, task):
    start = time.monotonic()
    before = conversations()
    with Plugins(f"guide-{name}") as f:
        try:
            f.start()
            f.see("project$")
            work = f.dir / "work"
            work.mkdir()
            # The agent has floon in its PATH: this one, with its folders.
            (f.dir / "bin").mkdir()
            own = [f"{key}='{f.env[key]}'" for key in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME")]
            floon = f.dir / "bin/floon"
            floon.write_text(f"#!/bin/sh\necho \"$(date +%T) $*\" >> '{f.dir}/asked.log'\n"
                             f"exec env {' '.join(own)} '{BINARY}' \"$@\"\n")
            floon.chmod(0o755)
            steps = task(f)
            prompt = PROMPT.format(task=next(steps))
            command = command_of(name, f, work, prompt)
            env = {key: value for key, value in os.environ.items() if not key.startswith(("CLAUDE", "ANTHROPIC"))}
            env["PATH"] = f"{f.dir}/bin:{env['PATH']}"
            with open(f.dir / "agent.log", "w") as log:
                agent = subprocess.Popen([str(arg) for arg in command], cwd=work, env=env, stdin=subprocess.DEVNULL,
                                         stdout=log, stderr=subprocess.STDOUT)
                allowed = watch(f, agent)
            took = time.monotonic() - start
            next(steps)
            plugins = json.loads(f.plugin("list", "--json"))
            assert len(plugins) == 1, f"one plugin: {[one['id'] for one in plugins]}"
            [plugin] = plugins
            f.plugin("check", work / plugin["id"] if (work / plugin["id"]).exists() else plugin["source"]["folder"])
            views = plugin["views"]
            try:
                steps.send((plugin["id"], views[0]["id"] if views else None))
            except StopIteration:
                pass
            return True, f"ok     {name} ({took:.0f} s), asked for {allowed}"
        except (Exception, SystemExit) as error:
            told = str(error) if isinstance(error, Failed) else traceback.format_exc()
            return False, f"FAILED {name} ({time.monotonic() - start:.0f} s)\n{told}"
        finally:
            forget(name, f, before)


def conversations():
    return set((HOME / ".gemini/antigravity-cli/conversations").glob("*.db"))


def forget(name, f, before):
    """Deletes the session the agent made, and nothing else; Claude and Codex
    keep none."""
    if name == "opencode":
        listed = subprocess.run(["opencode", "session", "list"], capture_output=True, text=True).stdout
        for line in listed.split("\n"):
            if f"floon-guide-{f.name}" in line:
                subprocess.run(["opencode", "session", "delete", line.split()[0]], capture_output=True)
    if name == "antigravity":
        for made in conversations() - before:
            files = [made, made.with_name(made.name + "-wal")]
            if any(str(f.dir).encode() in file.read_bytes() for file in files if file.exists()):
                delete(f, [("antigravity", made.stem)])


def watch(f, agent):
    """Allows what the plugin asks for, as the user would, until the agent is
    done; what it asked for."""
    asked = []
    end = time.monotonic() + LONGEST
    while agent.poll() is None:
        if time.monotonic() > end:
            agent.terminate()
            agent.wait(10)
            raise Failed(f"not done within {LONGEST} s")
        for plugin in json.loads(f.plugin("list", "--json")):
            if plugin["state"]["is"] == "asks":
                if plugin["full_access"]:
                    raise Failed(f"it asks for full access: {plugin['access']}")
                asked.append(plugin["access"])
                f.plugin("allow", plugin["id"], "--yes")
        time.sleep(1)
    return asked


def asked(named):
    """An agent, and the task it gets."""
    name, _, task = named.partition(":")
    return name, {each.__name__: each for each in TASKS.values()}[task] if task else TASKS[name]


def main():
    names = sys.argv[1:] or list(TASKS)
    with ThreadPoolExecutor(4) as pool:
        failed = 0
        for ran in as_completed([pool.submit(attempt, *asked(name)) for name in names]):
            ok, told = ran.result()
            print(told, flush=True)
            failed += not ok
    return failed


if __name__ == "__main__":
    sys.exit(main())
