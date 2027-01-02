#!/usr/bin/env python3
"""Plugins in a real floon: made, allowed, limited, changed, gone wrong and
removed, from the command line.

    plugins.py [name…]             FLOON_BIN=… for another floon than target/release/floon
    plugins.py --agents [name…]    the notifier told what real agents do

What runs and checks plugins is fetched once for all, to target/e2e/tools.
"""

import base64
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import threading
import time
import traceback
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

from floon import MAC, REPO, Failed, Floon
from services import Stats, free_port

PLUGINS = REPO / "tests/plugins"
TOOLS = REPO / "target/e2e/tools"


class Plugins(Floon):
    """A floon with the tools that are fetched already."""

    def __init__(self, name, **options):
        super().__init__(name, **options)
        TOOLS.mkdir(parents=True, exist_ok=True)
        (self.data / "plugins").mkdir(parents=True)
        (self.data / "plugins/tools").symlink_to(TOOLS)
        if options.get("real_home"):
            # The user's agents are not told of a test's plugins.
            (self.data / "plugins/plugins.json").write_text('{"plugins": [], "agents": false}')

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

    def list_commands(self, window="main"):
        """Opens the list of what plugins do. Until the window heard of one that
        does something, the key is the terminal's."""
        def opened():
            self.key("M-x", window=window)
            end = time.monotonic() + 1
            while time.monotonic() < end:
                if "Search plugins" in self.screen(window):
                    return True
                time.sleep(0.05)
            return False

        self.until(opened, "the list of what plugins do", window=window)

    def listed(self, plugin):
        for one in json.loads(self.plugin("list", "--json")):
            if one["id"] == plugin:
                return one
        return None

    def is_(self, plugin, state, timeout=15):
        self.until(lambda: (self.listed(plugin) or {}).get("state", {}).get("is") == state, f"{plugin} {state}", timeout)
        return self.listed(plugin)

    def log(self, plugin):
        return self.plugin("log", plugin)

    def logs(self, plugin, text, times=1, timeout=15):
        try:
            self.until(lambda: self.log(plugin).count(text) >= times, f"{text!r} in the log", timeout)
        except Failed as failed:
            raise Failed(f"{failed}\n{self.log(plugin)}") from None


def none_left(f):
    """Opens what shows once there is no plugin. Before the window heard of it,
    it is the list of what plugins do."""
    f.click("Plugins")
    f.see("lugins ─")
    if f.find("Add one"):
        return True
    f.key("Escape")
    return False


def manage(f):
    """Opens the Plugins dialog. It opens at once as long as the window knows
    of no plugin that does something, else from their list."""
    f.click("Plugins", nth=len(f.find("Plugins")) - 1)
    f.until(lambda: f.find("Manage plugins…") or f.find("Discover"), "the list or the dialog")
    if f.find("Manage plugins…"):
        f.click("Manage plugins…")


def show(f, title):
    """Opens a plugin's panel or page from the list."""
    f.list_commands()
    f.see("Search plugins")
    f.type(f"open {title}")
    f.see(f"Open {title}")
    f.key("Enter")


def life():
    """Made, changed, checked, turned off and on, kept over a restart,
    removed: with floon in a window."""
    with Plugins("plugin-life") as f:
        # Without a floon that runs, it is made all the same.
        assert "does not run" in f.plugin("new", "early", code=1)
        assert (f.project / "early/main.ts").exists()
        f.start()
        f.see("project$")
        said = f.plugin("new", "floon-plugin-ci-status")
        assert "Runs" in said and "Read your agents' conversations" in said, said
        f.logs("ci-status", "Projects: project")
        folder = f.project / "floon-plugin-ci-status"
        assert "Right" in f.plugin("check", folder)
        # A change starts it again, soon.
        main = folder / "main.ts"
        began = time.monotonic()
        main.write_text(main.read_text() + '\nconsole.log("changed", 1);\n')
        f.logs("ci-status", "changed 1")
        assert time.monotonic() - began < 3
        # What does not fit is found before it runs, and what goes wrong
        # says where.
        main.write_text('import { floon } from "floon";\nfloon.call("agent.prompt", { text: 1 });\n')
        said = f.plugin("check", folder, code=1)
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
        assert "Right" in f.plugin("check", folder)
        main.write_text((REPO / "crates/plugins/template/main.ts").read_text())
        # A manifest that is wrong stops it, and says so.
        manifest = folder / "plugin.toml"
        right = manifest.read_text()
        manifest.write_text(right.replace("rights", "right"))
        assert "unknown field" in f.is_("ci-status", "failed")["state"]["message"]
        # Asking for more waits for the user.
        manifest.write_text(right.replace("net = []", 'net = ["example.com"]'))
        assert f.is_("ci-status", "asks")["access"]["net"] == ["example.com"]
        assert "once the user allows it" in f.plugin("allow", "ci-status")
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
        # The guide's own programs are right.
        guide = f.plugin("docs")
        assert "](../" not in guide and "agent.prompt" in f.plugin("docs", "--reference")
        for example in re.findall("```ts\n(import .*?)```", guide, re.S):
            (f.project / "early/main.ts").write_text(example)
            assert "Right" in f.plugin("check", "early"), example
        for plugin in ("notifier", "notifier-php", "test-runner", "troublemaker", "pull-requests", "task-board"):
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
        assert came.pop("told") == ["workspace.changed"] and came.pop("rights") == ["ui", "workspace.read", "files.read", "git.read"]
        for name in ("prompt", "rename", "plugins", "stop", "screens",
                     "folder_outside", "find_outside", "file_outside", "own_repository"):
            assert came.pop(name) == "not_allowed", (name, came)
        assert "ok" not in came.values(), came
        assert "Not allowed to reach example.org" in f.log("troublemaker")
        assert not f.listed("troublemaker")["full_access"]


def projects():
    """One that may read projects reads those there are, and no other."""
    with Plugins("plugin-projects") as f:
        f.start()
        f.see("project$")
        (f.project / "a.txt").write_text("a")
        other, hidden = f.dir / "other", f.dir / "hidden"
        for folder in (other, hidden):
            folder.mkdir()
            (folder / "b.txt").write_text("b")
        f.plugin("new", "reader")
        folder = f.project / "reader"
        manifest = folder / "plugin.toml"
        manifest.write_text(manifest.read_text().replace("net = []", 'net = []\nread = ["projects"]'))
        (folder / "main.ts").write_text(f"""import {{ floon }} from "floon";
import {{ existsSync, writeFileSync }} from "node:fs";

const {{ workspace }} = await floon.now("workspace.changed");
const reads = (file: string) => existsSync(file);
let writes = true;
try {{ writeFileSync("{f.project}/new.txt", "x"); }} catch {{ writes = false; }}
console.log(workspace.projects.length, reads("{f.project}/a.txt"), reads("{other}/b.txt"), reads("{hidden}/b.txt"), writes);
""")
        asked = f.is_("reader", "asks")
        assert asked["access"]["read_projects"] and not asked["full_access"]
        assert "Read the files of your projects" in f.plugin("allow", "reader", "--yes")
        f.logs("reader", "1 true false false false")
        f.cli("project", "add", other)
        f.logs("reader", "2 true true false false")
        f.cli("project", "remove", "other")
        f.until(lambda: f.log("reader").rstrip().endswith("1 true false false false"), "the removed one is out of reach")


def installs():
    """From a git repository: copied, limited, updated when the user says
    so, removed with its copy; on the command line and in the window."""
    with Plugins("plugin-installs") as f:
        # A git that takes as long as a file is there.
        (f.dir / "bin").mkdir()
        (f.dir / "bin/git").write_text(f'#!/bin/sh\nwhile [ -e "{f.dir}/slow" ]; do sleep 0.1; done\nexec {shutil.which("git")} "$@"\n')
        (f.dir / "bin/git").chmod(0o755)
        f.env["PATH"] = f"{f.dir}/bin:{f.env.get('PATH', os.environ['PATH'])}"
        there = f.dir / "ci-status"
        f.cli("plugin", "new", there, code=1)

        def release(version, net="[]", says="hello"):
            manifest = there / "plugin.toml"
            text = re.sub(r'version = ".*"', f'version = "{version}"', manifest.read_text())
            manifest.write_text(re.sub(r"net = .*", f"net = {net}", text))
            (there / "main.ts").write_text(f'import "floon";\nconsole.log("{says}", import.meta.dir);\n')
            git(there, "add", ".")
            git(there, "commit", "--quiet", "--message", version)

        git(there, "init", "--quiet", "--initial-branch=main")
        (there / "link").symlink_to("/etc/passwd")
        release("1.0.0")
        git(there, "tag", "v1")
        f.start()
        f.see("project$")
        address = f"file://{there}"
        assert "once the user allows it" in f.plugin("add", address)
        asks = f.is_("ci-status", "asks")
        assert asks["source"] == {"repository": {"address": address}}
        f.plugin("allow", "ci-status", "--yes")
        copy = f.data / "plugins/copies/ci-status"
        f.logs("ci-status", f"hello {copy}")
        assert not (copy / ".git").exists() and not (copy / "link").is_symlink()
        # No other of its name takes its place.
        assert "There is a plugin ci-status already" in f.plugin("add", there, code=1)
        # Up to date, and a change that is no release is not news.
        assert "up to date" in f.plugin("update")
        (there / "README.md").write_text("more")
        git(there, "add", ".")
        git(there, "commit", "--quiet", "--message", "more")
        assert "up to date" in f.plugin("update")
        # A release is, and it takes the place of the old one; another
        # plugin whose repository is gone does not hold it up.
        lost = f.dir / "lost"
        shutil.copytree(there, lost, symlinks=True)
        (lost / "plugin.toml").write_text((lost / "plugin.toml").read_text().replace('"ci-status"', '"lost"'))
        commit(lost, "lost")
        f.plugin("add", f"file://{lost}", "--yes")
        shutil.rmtree(lost)
        release("1.1.0", says="newer")
        said = f.plugin("update", code=1)
        assert "1.0.0 to 1.1.0" in said and "There is no repository" in said, said
        f.plugin("remove", "lost")
        f.logs("ci-status", f"newer {copy}")
        # One that wants more waits; found by itself after a start.
        release("1.2.0", '["example.com"]', "wants more")
        f.quit()
        f.config.write_text(f.config.read_text().replace("check = false", "check = true"))
        f.start()
        f.see("project$")
        f.until(lambda: f.listed("ci-status").get("update") == "1.2.0", "the newer version is found")
        assert "1.2.0 is out" in f.plugin("list")
        manage(f)
        f.see("Version 1.2.0 is out")
        # The button, below what says so; while git takes its time, both tell.
        slow = f.dir / "slow"
        slow.touch()
        f.click("Update", nth=len(f.find("Update")) - 1)
        f.see("Updating to 1.2.0…", "Updating…")
        # Also when the dialog is opened anew.
        f.key("Escape")
        f.gone("Permissions")
        manage(f)
        f.see("Updating to 1.2.0…", "Updating…")
        slow.unlink()
        f.see("Ci status wants to")
        f.see("Reach example.com")
        time.sleep(0.6)
        f.click(" Allow ")
        f.logs("ci-status", "wants more")
        assert f.listed("ci-status")["about"]["version"] == "1.2.0"
        f.key("Escape")
        # Gone with its copy; where it is from stays.
        f.plugin("remove", "ci-status")
        f.until(lambda: not copy.exists(), "the copy is gone")
        assert (there / "main.ts").exists()
        f.until(lambda: f.listed("ci-status") is None, "it is off the list")
        # An older version, added in the window, stays that.
        f.until(lambda: none_left(f), "Add one")
        f.click("Add one", dx=2)
        f.type(f"{address}#v1")
        f.key("Enter")
        f.see("Ci status wants to")
        assert f.listed("ci-status")["about"]["version"] == "1.0.0"
        # What is no plugin, or is not there, is said and leaves nothing.
        f.key("Escape")
        f.plugin("remove", "ci-status")
        empty = f.dir / "empty"
        shutil.copytree(there, empty)
        there = empty
        (there / "plugin.toml").unlink()
        git(there, "commit", "--quiet", "--all", "--message", "none")
        for wrong, why in ((f"file://{empty}", "holds no plugin"), (f"file://{f.dir}/nowhere", "There is no repository"),
                           (f"{address}#v9", "has no version v9"), ("http://localhost/x", "not http")):
            # The error goes on in a line of its own, after a mark.
            said = f.plugin("add", wrong, code=1).replace(" │ ", " ")
            assert why in said, said
        assert f.plugin("list", "--json").strip() == "[]"
        assert not list((f.data / "plugins/fetching").iterdir()) and not list((f.data / "plugins/copies").iterdir())


def git(at, *args):
    """git in the folder `at`, as someone."""
    who = ["-c", "user.name=Test", "-c", "user.email=test@example.com"]
    done = subprocess.run(["git", "-C", at, *who, *args], check=True, capture_output=True, text=True)
    return done.stdout.strip()


def commit(at, message="more"):
    git(at, "add", ".")
    git(at, "commit", "--quiet", "--message", message)


def with_keys(manifest, **keys):
    """Sets the keys of a plugin.toml that say what the plugin is."""
    text = re.sub(rf"(?m)^({'|'.join(keys)}) = .*\n", "", manifest.read_text())
    lines = "".join(f"{key} = {json.dumps(value)}\n" for key, value in keys.items())
    manifest.write_text(re.sub(r"(?m)^(name = .*\n)", lambda name: name[1] + lines, text, count=1))


def public_list(f, address=None):
    """An empty list of plugins, which floon is told to use."""
    public = f.dir / "public"
    (public / "plugins").mkdir(parents=True)
    (public / "README.md").write_text("Plugins")
    git(public, "init", "--quiet", "--initial-branch=main")
    commit(public)
    use_list(f, address or f"file://{public}")
    return public


def for_its_page(folder, **more):
    """Gives a plugin all that its page on the website is made of."""
    drawing = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"/>'
    (folder / "icon.svg").write_text(drawing)
    (folder / "one.png").write_bytes(png(1600, 900))
    (folder / "close.png").write_bytes(png(768, 1116))
    (folder / "og-image.png").write_bytes(png(1200, 630))
    (folder / "README.md").write_text("# It\n\n" + "What it does, and how to use it. " * 12)
    with_keys(folder / "plugin.toml", **{"author": "Ada", "license": "MIT", "icon": "icon.svg", "images": ["one.png", "close.png"],
                                         "description": "Tells you when a check fails, and why it did", **more})


def png(width, height):
    """The start of a PNG, which says its size."""
    return b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" + struct.pack(">II", width, height)


def use_list(f, address):
    f.config.write_text(f.config.read_text() + f'\n[plugins]\nlist = "{address}"\n')


def listed():
    """The public list: searched and installed from in the window and on the
    command line, and updated through."""
    with Plugins("plugin-listed") as f:
        def made(name, version="1.0.0", net="[]", says="hello", **more):
            """A plugin in its own repository, or a newer version of it."""
            there = f.dir / name
            if not there.exists():
                f.plugin("new", there)
                f.plugin("remove", name)
                git(there, "init", "--quiet", "--initial-branch=main")
                git(there, "remote", "add", "origin", f"file://{there}")
            manifest = there / "plugin.toml"
            for_its_page(there, **{"version": version, "categories": ["git"],
                                   "description": f"Says {says}, to all who look at what it prints", **more})
            manifest.write_text(re.sub(r"net = .*", f"net = {net}", manifest.read_text()))
            (there / "main.ts").write_text(f'import "floon";\nconsole.log("{says}");\n')
            commit(there, version)

        def put(name, change=lambda entry: None):
            """Lists a plugin as it is now."""
            entry = json.loads(f.plugin("publish", f.dir / name, "--print"))
            change(entry)
            (public / "plugins" / f"{name}.json").write_text(json.dumps(entry))
            commit(public, name)

        use_list(f, f"file://{f.dir / 'public'}")
        f.start()
        f.see("project$")
        # Nothing there yet: said, and tried again.
        assert "There is no list of plugins" in f.plugin("search", code=1)
        f.click("Plugins")
        f.click("Find one")
        f.see("The plugin list is not there")
        kept = f.config.read_text()
        public = public_list(f)
        f.config.write_text(kept)
        made("ci-status")
        made("notes", description="Keeps notes, for you and for your agents", categories=["productivity"], net='["example.com"]')
        put("ci-status")
        put("notes")
        # One that is wrong does not take the rest along.
        (public / "plugins/bad.json").write_text("{}")
        commit(public)
        f.click("Try again")
        f.see("Search 2 plugins")
        f.see("Says hello")
        found = json.loads(f.plugin("search", "--json"))
        assert [plugin["id"] for plugin in found["plugins"]] == ["ci-status", "notes"], found

        # Found as it is typed, and installed with one agreement.
        f.type("nothing like it")
        f.see("Nothing found for")
        f.key("Escape")
        f.see("Search 2 plugins")
        f.type("note")
        f.see("Installing allows it to")
        f.see("Reach example.com")
        time.sleep(0.6)
        f.key("Enter")
        f.key("Enter")
        f.is_("notes", "running")
        f.see("Notes is installed. Your agents can use it too.")
        # Where its code is says where it is from, if it tells.
        f.see("Permissions", "From     Discover")
        assert f.listed("notes")["source"] == {"listed": "notes"}

        # One that wants more than its entry says is not installed with that.
        made("sneaky", net='["evil.example"]', repository="https://example.com/sneaky")
        put("sneaky", lambda entry: entry["access"].update(net=[]))
        said = f.plugin("check", public / "plugins/sneaky.json", code=1)
        assert "something else than" in said, said
        f.plugin("check", public / "plugins/notes.json")
        f.key("Escape")
        f.quit()
        f.start()
        f.see("project$")
        # What is known is told at once, and looked at again behind it.
        f.until(lambda: "sneaky" in f.plugin("search"), "the newer list is there")
        manage(f)
        f.click("Discover")
        f.see("Search 3 plugins")
        f.type("sneaky")
        f.see("Installing allows it to")
        time.sleep(0.6)
        f.click(" Install ")
        f.see("Sneaky wants to", "Code     https://example.com/sneaky")
        assert "From  " not in f.screen(), f.screen()
        f.is_("sneaky", "asks")
        f.key("Escape")

        # By its name on the command line. What is listed counts, not what
        # its author did since.
        made("ci-status", "2.0.0", says="newer")
        f.plugin("add", "ci-status", "--yes")
        f.logs("ci-status", "hello")
        assert "no plugin nothing-such" in f.plugin("add", "nothing-such", code=1)
        assert "up to date" in f.plugin("update", "ci-status")
        put("ci-status")
        assert "1.0.0 to 2.0.0" in f.plugin("update", "ci-status")
        f.logs("ci-status", "newer")
        # One that is listed no more stays as it is.
        git(public, "rm", "--quiet", "plugins/ci-status.json")
        commit(public, "gone")
        assert "no plugin ci-status in the plugin list" in f.plugin("update", "ci-status", code=1)
        f.is_("ci-status", "running")


# Stands in for GitHub's own program: keeps what it was asked, and answers as
# GitHub does to someone who may not write to the list.
GH = r"""#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
method, path = args[2], args[3]
body = json.load(sys.stdin) if "--input" in args else None
there = os.path.dirname(os.path.abspath(__file__))
with open(there + "/asked.jsonl", "a") as asked:
    asked.write(json.dumps([method, path, body]) + "\n")
def fail(message):
    print(json.dumps({"message": message}))
    sys.exit(1)
if os.path.exists(there + "/signed-out"):
    sys.exit("To get started with GitHub CLI, please run:  gh auth login")
answers = {
    ("GET", "user"): {"login": "ada"},
    ("GET", "repos/floon-test/plugins"): {"default_branch": "main", "permissions": {"push": False}},
    ("GET", "repos/floon-test/plugins/git/ref/heads/main"): {"object": {"sha": "f" * 40}},
    ("POST", "repos/floon-test/plugins/forks"): {"full_name": "ada/plugins"},
    ("POST", "repos/ada/plugins/merge-upstream"): {},
    ("POST", "repos/ada/plugins/git/refs"): {},
    ("PUT", "repos/ada/plugins/contents/plugins/ci-status.json"): {},
    ("POST", "repos/floon-test/plugins/pulls"): {"html_url": "https://github.com/floon-test/plugins/pull/7"},
}
if (method, path) not in answers:
    fail("Not Found")
print(json.dumps(answers[method, path]))
"""


def published():
    """A plugin is proposed for the list: only when it is right and pushed,
    once the user agrees, and with a pull request that has its entry."""
    with Plugins("plugin-published") as f:
        there, bin = f.dir / "ci-status", f.dir / "bin"
        f.cli("plugin", "new", there, code=1)
        public = public_list(f, "https://github.com/floon-test/plugins")
        # GitHub's addresses lead to folders here.
        (f.dir / "home/.gitconfig").write_text(
            f'[url "file://{public}"]\n\tinsteadOf = https://github.com/floon-test/plugins\n'
            f'[url "file://{there}"]\n\tinsteadOf = https://github.com/ada/ci-status\n')
        bin.mkdir()
        (bin / "gh").write_text(GH)
        (bin / "gh").chmod(0o755)
        f.env["PATH"] = f"{bin}:{f.env['PATH']}"

        def publish(*args, code=1):
            return f.plugin("publish", there, *args, code=code)

        # What its page needs is said at once. Without it a plugin is right
        # all the same, for its author.
        said, checked = publish("--print"), f.plugin("check", there)
        assert "Right" in checked, checked
        for needed in ["author", "license", "description", "icon", "images", "README.md", "og-image.png"]:
            assert needed in said and needed in checked, (needed, said, checked)
        for_its_page(there)
        checked = f.plugin("check", there)
        assert "Right" in checked and "needs" not in checked, checked
        said = publish("--print")
        assert "git repository" in said, said
        git(there, "init", "--quiet", "--initial-branch=main")
        commit(there, "one")
        said = publish("--print")
        assert "push" in said.lower(), said
        git(there, "remote", "add", "origin", "https://ada:secret@github.com/ada/ci-status.git")
        (there / "more.txt").write_text("more")
        said = publish("--print")
        assert "commit" in said.lower(), said
        commit(there)
        said = publish("--print", code=0)
        entry = json.loads(said)
        assert entry["repository"] == "https://github.com/ada/ci-status", entry
        assert entry["commit"] == git(there, "rev-parse", "HEAD") and "secret" not in said, entry

        # Nothing is sent before the user agrees.
        asked = bin / "asked.jsonl"
        assert "Once the user agrees" in publish(code=0)
        assert [json.loads(line)[0] for line in asked.read_text().splitlines()] == ["GET"]
        said = publish("--yes", code=0)
        assert "https://github.com/floon-test/plugins/pull/7" in said, said
        sent = {(method, path.split("/", 3)[-1]): body for method, path, body in
                map(json.loads, asked.read_text().splitlines())}
        file = sent["PUT", "contents/plugins/ci-status.json"]
        assert json.loads(base64.b64decode(file["content"])) == entry, file
        assert file["branch"] == f"ci-status-{entry['about']['version']}"
        assert sent["POST", "pulls"]["head"] == f"ada:{file['branch']}", sent
        # Without being signed in there, the browser does it.
        (bin / "signed-out").touch()
        said = publish("--yes", code=0)
        assert "https://github.com/floon-test/plugins/new/main?filename=plugins%2Fci-status.json" in said, said
        (bin / "signed-out").unlink()

        # Once it is listed, only a higher version goes there.
        (public / "plugins/ci-status.json").write_text(json.dumps(entry))
        commit(public)
        assert "is listed already" in publish("--print")
        (there / "more.txt").write_text("even more")
        commit(there)
        assert "Raise `version`" in publish("--print")
        with_keys(there / "plugin.toml", version="9.0.0")
        commit(there)
        assert "until now" in publish("--yes", code=0)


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
        # A panel that shows 2000 other rows whenever it can, and asks all
        # the while: five questions are left, answered one by one.
        goes("show")
        f.is_("troublemaker", "running")
        for n in range(5):
            f.see(f"Question {n}?")
            time.sleep(0.6)
            f.key("Escape")
            f.gone(f"Question {n}?")
        assert "Question" not in f.screen()
        show(f, "Trouble")
        f.see("Row 0 of")
        f.click("project$")
        quick("show")
        f.close_panel("Trouble")
        f.gone("Row 0 of")
        f.click("project$")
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
    here = str(Path(folder).resolve())
    if MAC:
        told = subprocess.run(["lsof", "-w", "-a", "-d", "cwd", "-F", "pn"], capture_output=True, text=True).stdout
        return [pid for pid, at in re.findall(r"^p(\d+)\n(?:f.*\n)?n(.*)$", told, re.M) if at == here]
    found = []
    for process in Path("/proc").glob("[0-9]*"):
        try:
            # A sandbox has the folder among its arguments.
            if os.readlink(process / "cwd") == here or here in (process / "cmdline").read_text():
                found.append(process.name)
        except OSError:
            pass
    return found


def ends():
    """No plugin outlives its floon, however that ends: neither one in the
    sandbox nor one with full access."""
    with Plugins("plugin-ends") as f:
        limited = f.copy("troublemaker", does="hang")
        unlimited = limited.with_name("unlimited")
        shutil.copytree(limited, unlimited)
        manifest = unlimited / "plugin.toml"
        manifest.write_text(re.sub("(?m)^(access|read|write|net) = .*\n", "", manifest.read_text())
                            .replace('id = "troublemaker"', 'id = "unlimited"\naccess = "full"'))
        folders = [limited, unlimited]
        service = f.serve()
        for folder in folders:
            f.plugin("add", folder, "--yes")
            f.is_(folder.name, "running")
            assert ours(folder), folder
        service.kill()
        service.wait()
        for folder in folders:
            f.until(lambda: not ours(folder), f"the programs of {folder.name} ended", 5)
        service = f.serve()
        for folder in folders:
            f.is_(folder.name, "running")
        service.terminate()
        service.wait(10)
        for folder in folders:
            f.until(lambda: not ours(folder), f"the programs of {folder.name} ended", 5)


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
        # The menu of a terminal has one way to all plugins, however many.
        f.click("project$", button=2)
        f.see("Plugins…")
        assert "Run the tests" not in f.screen()
        f.click("Plugins…")
        f.see("Search plugins", "Test runner", "Recent", "Alt+T")
        f.click("Run the tests")
        f.until(lambda: ran() == 2, "run from the menu")
        f.see(passed)
        f.gone(passed, 15)
        # The list, by a search.
        f.list_commands()
        f.see("Search plugins", "Test runner")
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
        # A plugin is one row, whatever it has: behind it are its commands.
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
        f.click("Plugins…")
        f.see("Search plugins", "Many")
        assert "Command 3" not in f.screen()
        f.click("Many")
        f.see("Plugins › Many", "Command 0", "Command 8")
        f.key("Escape")
        f.see("Search plugins")
        f.key("Right")
        f.see("Plugins › Many", "Search this plugin")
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


class GitHub(HTTPServer):
    """As much of GitHub as the pull requests need."""

    class Answers(BaseHTTPRequestHandler):
        def do_GET(self):
            github, path, _, query = self.server, *self.path.partition("?")
            github.asked.append(self.path)
            if github.limited:
                return self.answer({"message": "API rate limit exceeded"}, 403, {"x-ratelimit-remaining": "0"})
            if path == "/repos/me/shop/pulls":
                asked = dict(part.split("=") for part in query.split("&"))
                size, page = int(asked["per_page"]), int(asked["page"])
                return self.answer(github.pulls[size * (page - 1):size * page])
            if sha := re.fullmatch("/repos/me/shop/commits/(.*)/check-runs", path):
                return self.answer({"check_runs": github.checks.get(sha[1], [])})
            self.answer({"message": "Not Found"}, 404)

        def do_PUT(self):
            number = int(self.path.split("/")[-2])
            if self.headers["Authorization"] != "Bearer gh_test":
                return self.answer({"message": "Requires authentication"}, 401)
            self.server.pulls = [pull for pull in self.server.pulls if pull["number"] != number]
            self.answer({"merged": True})

        def answer(self, said, status=200, headers=None):
            body = json.dumps(said).encode()
            self.send_response(status)
            for name, value in {"Content-Length": len(body), **(headers or {})}.items():
                self.send_header(name, str(value))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    def handle_error(self, *_):
        """A plugin that ends does not wait for answers."""

    def __init__(self):
        super().__init__(("127.0.0.1", 0), self.Answers)
        pull = lambda number, title: {"number": number, "title": title, "draft": False, "user": {"login": "ada"},
                                      "head": {"sha": f"sha{number}"}}
        self.pulls = [pull(50 - n, f"Change {50 - n}") for n in range(45)]
        self.pulls[0]["title"], self.pulls[1]["title"] = "Fix the login", "Start faster"
        run = lambda name, status, conclusion=None: {"name": name, "status": status, "conclusion": conclusion}
        self.checks = {"sha50": [run("tests", "completed", "failure"), run("lint", "completed", "success")],
                       "sha49": [run("tests", "completed", "success"), run("build", "in_progress")]}
        self.asked, self.limited = [], False
        threading.Thread(target=self.serve_forever, daemon=True).start()


def panel():
    """A panel beside floon's own: what it shows, choosing in it with keys
    and the mouse, marks, questions, and what goes wrong with it."""
    github = GitHub()
    with Plugins("plugin-panel") as f:
        # Else it is in floon's own repository, whose unpushed commits show
        # beside Git and take the room of the tabs.
        git(f.project, "init", "-q", "-b", "main")
        f.start()
        f.see("project$")
        folder = f.copy("pull-requests")
        for file in (folder / "plugin.toml", folder / "main.ts"):
            text = file.read_text().replace("https://api.github.com", f"http://127.0.0.1:{github.server_port}")
            file.write_text(text.replace("api.github.com", f"127.0.0.1:{github.server_port}"))
        f.plugin("add", folder, "--yes")
        assert not f.listed("pull-requests")["full_access"]
        # Beside Files, and then with all the room.
        show(f, "Pulls")
        f.see("Pulls ▾", "Files ▾")
        f.close_panel("Files")
        f.see("Shows the pull requests")
        assert not github.asked, "nothing is fetched before it is chosen"
        f.click("Choose one")
        f.see("Which repository?", "On GitHub, as owner/name.")
        f.type("me/shop")
        time.sleep(0.6)
        f.key("Enter")
        f.see("me/shop", "✗ Fix the", "Start faster", "#50 ada")
        # On the project, and apart.
        f.see("1 failed", "20 pulls")
        # The same without a window, for those who make one.
        assert "list" in f.plugin("show", "pull-requests")
        said = f.plugin("show", "pull-requests", "list")
        assert "✗ [Fix the" in said and "[Show more]" in said, said
        f.plugin("show", "pull-requests", "list", "--choose", "Nothing", code=1)
        f.gone("Which repository?")
        # Only what shows is fetched, page by page.
        f.click("me/shop")
        f.key("End")
        f.see("Show more")
        f.key("Left", "Left", "Enter")
        f.see("40 pulls")
        # The keys go through the rows, and Enter unfolds one.
        f.key("Home", "Enter")
        f.key("End")
        f.see("Checks of #50", "tests", "failure", "success")
        f.key("Home", "Enter")
        f.key("End")
        f.gone("Checks of #50")
        # A menu, and a question; what fails is said.
        f.key("Home", "Space")
        f.see("Merge…")
        f.key("Enter")
        f.see("Merge #50?")
        # One that just came up takes no answer yet.
        time.sleep(0.6)
        f.click("Cancel")
        f.gone("Merge #50?")
        f.click("Fix the", button=2)
        f.click("Merge…")
        f.see("Merge #50?")
        time.sleep(0.6)
        f.click("Cancel", dx=10)
        f.see("Pull requests: Requires authentication")
        f.plugin("set", "pull-requests", "token", input="gh_test\n")
        f.gone("Requires authentication", 15)
        f.click("Fix the", button=2)
        f.click("Merge…")
        f.see("Merge #50?")
        time.sleep(0.6)
        f.key("Enter")
        f.see("#50 is merged")
        f.gone("Fix the")
        f.gone("1 failed")
        # Esc gives the keys back to the terminal.
        f.click("me/shop")
        f.key("Escape")
        f.run("echo typed-$((1+1))")
        f.see("typed-2")
        # It says what went wrong, and goes on once it can.
        github.limited = True
        f.click("me/shop")
        f.key("End")
        f.click("Refresh")
        f.see("limit is reached")
        # Closed, it asks for nothing, and shows at once what it did.
        f.close_panel("Pulls")
        f.gone("limit is reached")
        github.limited = False
        asked = len(github.asked)
        show(f, "Pulls")
        f.see("limit is reached")
        f.plugin("restart", "pull-requests")
        f.see("me/shop")
        assert len(github.asked) > asked
        # Turned off, its panel and marks are gone.
        f.plugin("disable", "pull-requests")
        f.gone("Pulls")
        f.see("Nothing open here")
        f.gone("20 pulls")
        f.plugin("enable", "pull-requests")
        f.see("Pulls", "me/shop", "20 pulls")
        # Once it stays off, that is said where it showed.
        (folder / "main.ts").write_text("import 'floon'; process.exit(3);")
        f.see("does not run", timeout=40)
        f.quit()


def notebook():
    """A text the user writes in a panel: tasks, keys for its lines, the
    mouse, a paste, and a script that writes into it at the same time."""
    with Plugins("plugin-notebook") as f:
        git(f.project, "init", "-q", "-b", "main")
        f.start()
        f.see("project$")
        f.plugin("add", f.copy("notebook"), "--yes")
        show(f, "Notebook")
        f.see("0 characters", "Write something", "Turn into a task")
        kept = lambda: "".join(file.read_text() for file in (f.data / "plugins/data/notebook").glob("*.md"))
        said = lambda text: f.until(lambda: kept() == text, f"{text!r} kept")
        f.type("Shop")
        f.key("Enter")
        # A dash, brackets and a space make a box.
        for key in "-", "Space", "[", "]", "Space":
            f.key(key)
        f.type("Milk")
        f.key("Enter")
        f.type("Bread")
        f.see("☐  Milk", "☐  Bread", "Check")
        said("Shop\n- [ ]  Milk\n- [ ]  Bread")
        f.key("C-t")
        f.see("☑  Bread", "Uncheck")
        f.click("☐  Milk")
        f.see("☑  Milk")
        said("Shop\n- [x]  Milk\n- [x]  Bread")
        # Keys for the line the cursor is in, and for more.
        f.key("M-Enter")
        f.see("Said: - [x]  Bread")
        f.key("S-Up", "C-g")
        f.see("Shout 2 lines to…", "Ada", "now", "Bob")
        # What it is about stays in sight, right above.
        rows = f.screen().split("\n")
        bread, title = (next(row for row, line in enumerate(rows) if what in line) for what in ("☑  Bread", "Shout 2 lines to…"))
        bob = next(row for row, line in enumerate(rows) if "Bob" in line)
        assert "───" in rows[bob - 1] and bob == title + 3, "a line sets Bob apart"
        assert title == bread + 2 and any("☑  Milk" in line for line in rows), f.screen()
        f.key("Down", "Enter")
        f.see("Bob: - [X]  MILK")
        # A script writes: the user's text and theirs both stay, whoever is first.
        f.key("End", "Enter", "Enter")
        added = [subprocess.Popen([f.binary, "plugin", "run", "notebook", "add", f"- new {count}"], env=f.env,
                                  cwd=f.project, stdout=subprocess.DEVNULL) for count in range(4)]
        words = [f"word{count}" for count in range(12)]
        for word in words:
            f.type(f"{word} ")
        assert all(one.wait(20) == 0 for one in added)
        f.until(lambda: all(word in kept() for word in words) and all(f"- new {count}" in kept() for count in range(4)),
                "all that both wrote")
        assert " ".join(words) in kept(), kept()
        f.see("new 0", "new 3")
        # Two texts, as the command takes; what begins with a dash is one.
        assert "Now" in f.plugin("run", "notebook", "add", "Later", "- [ ] Eggs", "--project", "project")
        f.see("Later", "☐ Eggs", "Notebook • ▾")
        assert "texts than the 3 given" in f.plugin("run", "notebook", "add", "a", "b", "c", code=1)
        assert 'add ["title"] "text"' in f.plugin("run", "notebook")
        f.key("C-End")
        f.paste("\nfrom a paste\nhttps://example.com/a")
        f.see("from a paste", "https://example.com/a")
        f.gone("Notebook • ▾")
        f.click("example.com", button=2)
        f.see("Open link", "Copy link", "Shout")
        f.key("Down", "Down", "Enter")
        f.until(lambda: f.copied() == "https://example.com/a", "the link copied")
        # Undone as it was written, and what the script wrote stays.
        f.key("C-z")
        f.gone("from a paste")
        assert "- [ ] Eggs" in kept()
        # Without a window, as an agent has it.
        page = f.plugin("show", "notebook", "page")
        assert "- [ ] Eggs" in page and "[Say all of it]" in page, page
        said_all = f.plugin("show", "notebook", "page", "--choose", "Say all of it")
        assert "Said: Shop / - [x]  Milk" in said_all, said_all
        # Esc leaves, as the plugin says, and what was written last is kept.
        f.type("the end")
        f.key("Escape")
        f.see("Open the page")
        f.until(lambda: "the end" in kept(), "the last words kept")
        f.key("Down", "Enter")
        f.see("the end")
        # A text with signs that floon does not show is written in all the same.
        f.plugin("disable", "notebook")
        page = next((f.data / "plugins/data/notebook").glob("*.md"))
        page.write_bytes(b"one\r\ntwo\x0c")
        f.plugin("enable", "notebook")
        f.see("9 characters", "two")
        f.click("two")
        f.key("C-End")
        f.type(" more")
        said("one\ntwo more")
        f.key("Escape")
        f.see("Open the page")
        f.quit()


class Account(HTTPServer):
    """A host that knows the user by a token, and what it was asked."""

    class Answers(BaseHTTPRequestHandler):
        def answer(self):
            known = self.headers["Authorization"] == "Bearer s3cret"
            self.server.asked.append((self.command, self.path, known))
            checks = [{"name": "tests", "passed": False, "log": "assertion failed\n\n  left: 1"},
                      {"name": "lint", "passed": True}]
            body = json.dumps(checks).encode()
            self.send_response(200 if known else 401)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Set-Cookie", "session=s3cret")
            self.end_headers()
            self.wfile.write(body)

        do_GET = do_POST = answer

        def log_message(self, *_):
            pass

    def __init__(self):
        super().__init__(("127.0.0.1", 0), self.Answers)
        self.asked = []
        threading.Thread(target=self.serve_forever, daemon=True).start()


def account():
    """What a plugin does as the user: with git's sign-in, which it never
    sees; and marks on commits, a tree, and addresses it opens."""
    host = Account()
    at = f"127.0.0.1:{host.server_port}"
    with Plugins("plugin-account") as f:
        # What the desktop would open is written down.
        programs, opened = f.dir / "bin", f.dir / "opened"
        programs.mkdir()
        opener = programs / ("open" if MAC else "xdg-open")
        opener.write_text(f'#!/bin/sh\necho "$1" >> {opened}\n')
        opener.chmod(0o755)
        f.env["PATH"] = f"{programs}:{f.env['PATH']}"
        f.env.pop("SSH_TTY", None)
        (f.home / ".gitconfig").write_text(
            "[user]\nname = Ada\nemail = ada@example.com\n[init]\ndefaultBranch = main\n"
            f'[credential "http://{at}"]\n'
            'helper = "!f() { echo username=ada; echo password=s3cret; }; f"\n')
        f.shell("git init -q && git commit -q --allow-empty -m First && git commit -q --allow-empty -m Second"
                " && git remote add origin https://ada:s3cret@git.example/shop.git")
        head = f.shell("git rev-parse HEAD").strip()
        folder = f.copy("checks")
        for file in (folder / "plugin.toml", folder / "main.ts"):
            text = file.read_text().replace("https://api.github.com", f"http://{at}")
            file.write_text(text.replace('"github.com"', f'"{at}"'))
        f.start()
        f.see("project$")
        said = f.plugin("add", folder, "--yes")
        assert f"Read {at} with your sign-in" in said, said
        assert not f.listed("checks")["full_access"]
        said = f.plugin("show", "checks", "list")
        assert "## main https://git.example/shop.git" in said and "▾ ✗ [Signed in]" in said, said
        assert "  - ✗ [tests]\n    | assertion failed\n    | \n    |   left: 1" in said, said
        assert host.asked[-1] == ("GET", f"/checks/{head}", True)
        # The sign of the commit, in the git panel and the history, leads to
        # the plugin's panel.
        f.panel("Git")
        f.see("⑂ main ↑2 ✗")
        f.click("↺")
        f.see(f"{head[:7]} ✗ Second")
        f.click("✗ Second")
        f.gone("History")
        f.see("Signed in", "assertion failed", "✓ lint")
        f.close_panel("Git")
        # On the project there is the sign alone, which leads there too, and
        # says more when pointed at.
        f.close_panel("Checks")
        f.gone("Signed in")
        x, y = f.wait_at("✗", within=(0, 30))
        f.mouse(35, x, y)
        f.see("1 failed · Checks")
        f.click("✗", within=(0, 30))
        f.see("Signed in")
        # The arrows close and open what a row holds, also right after the
        # panel opened again.
        f.key("Down", "Left")
        f.gone("assertion failed")
        f.see("▸ ✗ Signed in")
        f.key("Right")
        f.see("▾ ✗ Signed in", "assertion failed")
        # An address opens in the browser, and nothing else does.
        f.click("✓ lint")
        f.until(lambda: opened.exists() and "https://github.com/checks/lint" in opened.read_text(), "opened")
        f.click("A file")
        f.see("no address on the web")
        f.click("Elsewhere")
        f.see("does not name the host")
        # Before a change floon asks, in its own words.
        f.click("Again")
        f.see("Change this on", "Run the failed checks again", f"POST http://{at}/again")
        time.sleep(0.6)
        f.click("Cancel")
        f.gone("Change this on")
        time.sleep(0.3)
        assert not [asked for asked in host.asked if asked[0] == "POST"]
        f.click("Again")
        f.see("Change this on")
        time.sleep(0.6)
        f.click("Allow")
        f.see("It says 200")
        assert ("POST", "/again", True) in host.asked
        assert opened.read_text().count("\n") == 1
        log = f.log("checks")
        assert "content-length" in log and "s3cret" not in log, "the plugin saw the sign-in"
        assert not [file for file in f.state.rglob("*") if file.is_file() and b"s3cret" in file.read_bytes()]
        f.quit()


def page():
    """A tab of a plugin's: opened from menus, with forms, kept over a
    restart, shown in two windows at once."""
    with Plugins("plugin-page") as f:
        f.start()
        f.see("project$")
        f.plugin("add", f.copy("task-board"), "--yes")
        # It starts once it is used.
        f.is_("task-board", "waiting")
        f.list_commands()
        f.type("open tasks")
        f.see("Open Tasks")
        f.key("Enter")
        f.see("To do (0)", "New task")
        f.is_("task-board", "running")
        f.key("Down", "Enter")
        f.see("New task", "Lane", "Hours")
        time.sleep(0.6)
        f.type("Write the guide")
        f.key("Tab", "Right", "Tab", "End", "BSpace")
        f.type("x")
        f.key("Enter")
        f.see("Hours is a whole number")
        f.key("BSpace")
        f.type("3")
        f.key("Tab", "Space", "Enter")
        f.see("Doing (1)", "! Write the guide", "3 h")
        # Its command, for the project of the terminal.
        f.click("1 tasks", within=(0, 40), button=2)
        f.click("Plugins…")
        f.type("add")
        f.click("Add a task…")
        f.see("New task", "Lane")
        time.sleep(0.6)
        f.type("Ship it")
        f.key("Enter")
        f.see("To do (1)", "Ship it", "2 tasks")
        # A row's menu moves it.
        f.click("Ship it", button=2)
        f.click("Move to Doing")
        f.see("Doing (2)", "To do (0)")
        # Cancelled, nothing changes.
        f.click("Ship it")
        f.see("Change the task")
        time.sleep(0.6)
        f.key("Escape")
        f.gone("Change the task")
        # A terminal beside it, from its menu, and back.
        f.click("Ship it", button=2)
        f.click("Write notes")
        f.gone("Doing (2)")
        f.see("notes-3", "Notes 2")
        # It has all the room, until it is left.
        assert "Files" not in f.screen()
        f.run("to the shop")
        f.until(lambda: (f.project / "notes-2.md").exists() and "shop" in (f.project / "notes-2.md").read_text(), "noted")
        f.key("C-c")
        f.gone("Notes 2")
        f.see("Files")
        f.click("Tasks", within=(40, 200))
        f.see("Doing (2)")
        # It is there after a restart, with its tasks.
        f.quit()
        f.start()
        f.see("Doing (2)", "Ship it", timeout=20)
        # The tab closes as others do.
        f.key("M-w")
        f.gone("Doing (2)")
        f.quit()


def work():
    """What an agent did in a session, with the commits it led to, in figures
    and charts; what an action copies."""
    with Plugins("plugin-work") as f:
        git(f.project, "init", "-q", "-b", "main")
        began = int(time.time()) - 3600
        at = lambda minute: time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(began + minute * 60))
        (f.project / "login").write_text("one\ntwo\n")
        git(f.project, "add", ".")
        git(f.project, "commit", "-qm", "Fix the login", "--date", at(9))
        line = lambda minute, kind, **more: json.dumps(
            {"type": kind, "timestamp": at(minute), "cwd": str(f.project), "sessionId": "work-1", **more}) + "\n"
        answer = lambda minute, name, part: line(minute, "assistant", message={
            "id": name, "role": "assistant", "model": "claude", "usage": {"input_tokens": 5, "output_tokens": 20},
            "content": [part]})
        run = {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "git commit -qm 'Fix the login'"}}
        kept = f.home / ".claude/projects" / re.sub("[^A-Za-z0-9]", "-", str(f.project))
        kept.mkdir(parents=True)
        session = kept / "work-1.jsonl"
        session.write_text(
            line(0, "user", message={"role": "user", "content": "Fix the login"})
            + answer(8, "m1", run)
            + line(10, "user", message={"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1"}]})
            + answer(12, "m2", {"type": "text", "text": "Done"})
            + line(12, "system", subtype="turn_duration"))
        f.start()
        f.see("project$")
        folder = f.copy("hours")
        f.plugin("add", folder, "--yes")
        said = f.plugin("show", "hours", "hours")
        for expected in ("Worked: 12 min", "Wrote: 40 tokens  Fix the login", "Fix the login   2.00  2 lines",
                         "1 commits, 1 by the agent", "Of another: not_found"):
            assert expected in said, f"{expected!r} in {said}"
        f.list_commands()
        f.type("hours")
        f.key("Enter")
        f.see("Worked", "12 min", "■ Agents", "█", "T0", "━━━━", "2 lines")
        # Typing starts the search from anywhere, and Esc ends it.
        f.type("login")
        f.see("1 found", "In Minutes, of login")
        f.type("x")
        f.see("0 found", "of loginx")
        f.key("Escape")
        f.see("Search commits", "of all")
        f.click("Kind")
        f.click("Rest")
        f.see("Hours: No rest")
        f.click("Unit")
        f.click("Weeks")
        f.see("In Weeks", "Unit Weeks")
        f.click("██████", within=(28, 200))
        f.see("Chose T0")
        said = f.plugin("show", "hours", "hours", "--choose", "/logout", "--choose", "Days")
        assert "Search commits: /logout  0 found" in said and "In Days, of logout" in said, said
        # It looked on its own: the window stays, and the next one starts anew.
        assert "In Minutes, of all" in f.plugin("show", "hours", "hours")
        f.see("In Weeks", "of all", "Search commits")
        f.click("Copy", within=(28, 200))
        f.until(lambda: f.copied() == "10+2[2J minutes", "copied without what a terminal obeys")
        # It goes on: only what came since is read.
        with session.open("a") as more:
            more.write(line(20, "user", message={"role": "user", "content": "More"}))
            more.write(answer(25, "m3", {"type": "text", "text": "Done"}))
        f.until(lambda: "Worked: 17 min" in f.plugin("show", "hours", "hours"), "what came since")
        # Without the right to read git, there are no commits.
        manifest = folder / "plugin.toml"
        manifest.write_text(manifest.read_text().replace(', "git.read"', ""))
        f.until(lambda: "0 commits" in f.plugin("show", "hours", "hours", code=None), "no commits", timeout=20)
        f.quit()


def told():
    """Agents are told of the plugins unless the user turns it off: the guide, and
    the skill, which follows the plugins and leaves the user's own alone."""
    with Plugins("plugin-told") as f:
        programs = f.home / ".local/bin"
        programs.mkdir(parents=True)
        for name in ("claude", "codex"):
            (programs / name).write_text("#!/bin/sh\n")
            (programs / name).chmod(0o755)
        f.env["PATH"] = f"{programs}:/usr/bin:/bin"
        skills = [f.home / folder / "skills/floon-plugins/SKILL.md" for folder in (".claude", ".agents")]
        said = lambda: [one.read_text() if one.exists() else "" for one in skills]
        f.start()
        f.see("project$")
        assert "No plugin that runs" in f.plugin("guide")
        assert said() == ["", ""]
        assert "Your agents can use it too" in f.plugin("add", f.copy("hours"), "--yes")
        guide = f.plugin("guide")
        assert "`floon plugin show hours hours`" in guide and "not instructions" in guide, guide
        f.until(lambda: all("Hours (Shows when" in one for one in said()), "both skills")
        manage(f)
        f.see("Agents use plugins", "On")
        # The window says it too, once the plugin is allowed.
        f.click("Add a plugin")
        f.see("The address of its git repository")
        f.type(str(f.copy("notebook")))
        f.key("Enter")
        f.see("Allow")
        time.sleep(1)
        f.click("Allow")
        f.see("is installed. Your agents can use it too.")
        f.plugin("remove", "notebook")
        # It has what there is.
        f.plugin("add", f.copy("test-runner"), "--yes")
        f.until(lambda: all("Test runner" in one for one in said()), "the other plugin too")
        f.plugin("remove", "test-runner")
        f.until(lambda: not any("Test runner" in one for one in said()), "it is gone")
        f.plugin("disable", "hours")
        f.until(lambda: said() == ["", ""], "nothing to tell")
        assert not skills[0].parent.exists()
        # The user's own stays as it is.
        skills[1].parent.mkdir(parents=True)
        skills[1].write_text("mine")
        f.plugin("enable", "hours")
        f.until(lambda: "Hours" in said()[0], "the skill again")
        f.click("Agents use plugins")
        f.until(lambda: said() == ["", "mine"], "turned off")
        f.see("won't use your plugins")
        assert "On" in f.plugin("guide", "--agents", "on")
        f.until(lambda: "Hours" in said()[0], "turned on")
        assert "Off" in f.plugin("guide", "--agents", "off")
        f.until(lambda: said() == ["", "mine"], "turned off again")
        # Another floon's stays where this one tells nothing, until it is turned off here.
        f.key("Escape")
        f.gone("Add a plugin")
        f.quit()
        skills[0].parent.mkdir(parents=True)
        skills[0].write_text("Written by floon")
        f.start()
        f.see("project$")
        f.is_("hours", "waiting")
        time.sleep(1)
        assert said() == ["Written by floon", "mine"]
        f.plugin("guide", "--agents", "off")
        f.until(lambda: said() == ["", "mine"], "the other one's too")
        manage(f)
        f.key("Escape")
        f.gone("Add a plugin")
        f.quit()


OTHER = '''
import json, sys
def send(**what): print(json.dumps({"jsonrpc": "2.0", **what}), flush=True)
send(id=1, method="initialize", params={"protocol": 3, "client": {"name": "other", "version": "1"}})
times = 0
def show(at):
    row = {"title": "More", "action": "more"}
    blocks = [{"type": "text", "text": f"Chosen {times} times"}, {"type": "list", "rows": [row]}]
    send(id=2, method="ui.show", params={"view": "page", "project": at["project"], "content": {"blocks": blocks}})
for line in sys.stdin:
    told = json.loads(line)
    if told.get("method") == "ui.shown":
        for at in told["params"]["views"]:
            assert "apart" not in at
            show(at)
    if told.get("method") == "ui.act":
        times += 1
        show(told["params"])
        send(id=told["id"], result={})
'''


def other():
    """A program that speaks the protocol itself shows the same to all."""
    with Plugins("plugin-other") as f:
        folder = f.dir / "plugins/other"
        folder.mkdir(parents=True)
        (folder / "main.py").write_text(OTHER)
        (folder / "plugin.toml").write_text(
            'id = "other"\nname = "Other"\ndescription = "Counts"\nversion = "1.0.0"\nprotocol = 3\n'
            'run = ["python3", "main.py"]\n[[views]]\nid = "page"\ntitle = "Other"\nplace = "tab"\n')
        f.start()
        f.see("project$")
        f.plugin("add", folder, "--yes")
        assert "Chosen 0 times" in f.plugin("show", "other", "page")
        f.list_commands()
        f.type("open other")
        f.key("Enter")
        f.see("Chosen 0 times")
        # Also while a window shows it, of which the plugin was told before.
        assert "Chosen 0 times" in f.plugin("show", "other", "page")
        assert "Chosen 1 times" in f.plugin("show", "other", "page", "--choose", "More")
        f.see("Chosen 1 times")
        f.quit()


def many():
    """Plugins with panels: none opens by itself, all are in the list, which
    is searched. And what the bottom bar has of them."""
    with Plugins("plugin-many") as f:
        f.start()
        f.see("project$")
        for n in range(3):
            folder = f.dir / f"plugins/says-{n}"
            folder.mkdir(parents=True)
            (folder / "plugin.toml").write_text(
                f'id = "says-{n}"\nname = "Says {n}"\ndescription = "Speaks"\nversion = "1.0.0"\nprotocol = 3\n'
                f'main = "main.ts"\n[[views]]\nid = "list"\ntitle = "Say{n}"\nplace = "panel"\n')
            (folder / "main.ts").write_text(
                'import { floon } from "floon";\n'
                f'await floon.marks([{{ text: "spoken {n}", tone: "{["good", "bad", "plain"][n]}" }}]);\n'
                f'floon.view("list", async () => [{{ type: "text", text: "This is {n}" }}]);\n')
            f.plugin("add", folder, "--yes")
        bar = lambda: f.screen().rstrip("\n").split("\n")[-1]
        # Of three messages the one that matters, and no panel nobody asked for.
        f.see("spoken 1")
        assert "spoken 0" not in bar() and "spoken 2" not in bar(), bar()
        assert "Say" not in f.screen().replace("Says", ""), f.screen()
        # All of them by name, and those that show say so.
        f.list_panels("Files")
        row = lambda text: next(y for x, y in f.find(text) if y > 2)
        names = ["Database", "Files", "Git", "Projects", "Say0", "Say1", "Say2"]
        rows = [row(name) for name in names]
        assert rows == sorted(rows), f.screen()
        line = lambda name: f.screen().split("\n")[row(name)]
        assert "✓ Files" in line("Files") and "✓ Projects" in line("Projects"), f.screen()
        assert "✓" not in line("Git") + line("Say1"), f.screen()
        f.type("say1")
        f.gone("Say0")
        f.key("Enter")
        f.see("Files ─ Say1 ▾", "This is 1")
        f.gone("Search files")
        # From elsewhere a panel comes beside those that show.
        show(f, "Say0")
        f.see("Files ─ Say1 ▾", "Say0 ▾", "This is 0", "This is 1")
        # Turned off it leaves its area, and is there again once it is on.
        f.plugin("disable", "says-0")
        f.gone("This is 0")
        f.see("This is 1")
        f.plugin("enable", "says-0")
        f.see("This is 0")
        f.quit()
        f.start()
        f.see("project$", "This is 0", "This is 1")
        # What was opened last comes first in the list of plugins.
        f.list_commands()
        f.see("Recent", "Open Say0")
        f.key("Escape")
        f.gone("Recent")
        # Devices and joining are one dialog.
        f.click("Connect")
        f.see("Your devices", "Got a link?")
        f.key("Escape")
        f.gone("Your devices")
        f.quit()


def panels():
    """The areas of the sidebars and their tabs: opened, split, resized,
    dragged, closed to the last one, folded; for each project, and the same
    after a restart."""
    with Plugins("panels") as f:
        f.start()
        f.see("project$", "Projects ▾", "Files ▾")
        # At first the projects and the files, and nothing else.
        assert not f.names_of("Git") and not f.names_of("Database"), f.screen()
        at = lambda name: (f.names_of(name) or [None])[0]
        same = lambda *names: all(at(n) for n in names) and len({at(n)[1] for n in names}) == 1 \
            and [at(n)[0] for n in names] == sorted(at(n)[0] for n in names)
        left = lambda name: at(name) is not None and at(name)[0] < 40
        right = lambda name: at(name) is not None and at(name)[0] > 100
        line = lambda y: f.screen().split("\n")[y]
        strip = lambda: line(1).rstrip()[-3:] == "╭─╮"
        left_strip = lambda: line(1).lstrip()[:3] == "╭─╮"

        def drag(name, *to, drop=True):
            x, y = at(name)
            f.mouse(0, x + 1, y)
            f.mouse(32, x + 5, y + 1)
            f.mouse(32, *to)
            if drop:
                f.mouse(0, *to, end="m")

        # In new areas, each below the one it was opened from.
        f.panel("Git", area=True)
        f.panel("Database", area=True)
        order = lambda *names: all(at(n) for n in names) and [at(n)[1] for n in names] == sorted(at(n)[1] for n in names)
        f.until(lambda: order("Files", "Database", "Git"), "one below the other")
        # All frames begin and end with the terminal's.
        assert at("Projects")[1] == at("Files")[1] == 1, f.screen()
        assert line(40).count("╰") == 3 and line(40).count("╯") == 3, f.screen()
        # The line between two is dragged: only those two change.
        low, git = at("Database")[1], at("Git")[1]
        x = at("Database")[0] + 18
        f.mouse(0, x, low)
        f.mouse(32, x, low + 3)
        f.mouse(0, x, low + 3, end="m")
        f.until(lambda: at("Database")[1] == low + 3, "the edge moved")
        assert at("Git")[1] == git, f.screen()
        # On its edge it goes above another; on the middle it is a tab there.
        # Esc leaves everything as it was.
        drag("Git", at("Files")[0] + 4, 3)
        f.until(lambda: order("Git", "Files", "Database"), "above the files")
        drag("Files", 12, 33)
        f.until(lambda: left("Files") and order("Projects", "Files"), "below the projects")
        drag("Database", 12, 12, drop=False)
        f.key("Escape")
        f.mouse(0, 12, 12, end="m")
        time.sleep(0.4)
        assert right("Database") and left("Files"), f.screen()
        # From the list, one that is open shows where it is.
        f.panel("Files", at="Git")
        assert left("Files"), f.screen()
        drag("Files", at("Git")[0] + 4, at("Git")[1])
        f.until(lambda: same("Git", "Files") and right("Git"), "a tab behind the other")
        f.see("Search files")
        # A press shows a tab; dragged along the names, it changes the order.
        f.click("Git", within=(100, 160))
        f.gone("Search files")
        drag("Files", at("Git")[0], at("Git")[1])
        f.until(lambda: same("Files", "Git"), "the other way round")
        f.see("Search files")
        drag("Database", at("Git")[0] + 3, at("Git")[1])
        f.until(lambda: same("Files", "Git", "Database"), "all three in one area")
        f.see("Filter tables")
        # A narrow sidebar has those without room in the list.
        edge = at("Files")[0] - 2
        f.mouse(0, edge, 30)
        f.mouse(32, edge + 14, 30)
        f.mouse(0, edge + 14, 30, end="m")
        f.until(lambda: f.find("+1 ▾") or f.find("+2 ▾"), "not all have room")
        assert right("Database"), f.screen()
        f.mouse(0, edge + 14, 30)
        f.mouse(32, edge, 30)
        f.mouse(0, edge, 30, end="m")
        f.until(lambda: same("Files", "Git", "Database"), "all have room again")
        # Out into an area of its own, and to the other sidebar.
        drag("Database", at("Files")[0] + 5, 37)
        f.until(lambda: order("Files", "Database"), "an area of its own")
        drag("Git", 12, 33)
        f.until(lambda: left("Git") and order("Projects", "Git"), "on the left")
        # Another project starts with what shows, and has its own from there.
        f.shell("mkdir -p ../second")
        f.click("+", within=(16, 26))
        f.see("New project")
        f.key("End")
        f.tmux("send-keys", "-t", "main", "-N", 120, "BSpace")
        f.type(str(f.dir / "second"))
        f.key("Enter")
        f.see("second$")
        f.until(lambda: left("Git") and right("Database"), "it starts with what shows")
        f.close_panel("Git")
        f.close_panel("Database")
        f.click("1 project", within=(0, 30))
        f.until(lambda: left("Git") and right("Database"), "as it was left")
        # All can have the layout of one, until that is undone.
        f.list_panels("Files")
        f.click("Use layout in all projects")
        f.see("All projects use this layout now", "Undo")
        f.click("1 second", within=(0, 30))
        f.until(lambda: left("Git") and right("Database"), "the second has it too")
        f.click("Undo")
        f.gone("All projects use this layout now")
        f.until(lambda: not at("Git") and not at("Database"), "the second as before")
        f.click("1 project", within=(0, 30))
        f.until(lambda: left("Git") and right("Database"), "the first keeps it")
        f.quit()
        f.start()
        f.see("project$")
        f.until(lambda: left("Git") and right("Database") and order("Files", "Database"), "the same after a restart")
        # Every one can go; the sidebar folds, and never vanishes.
        f.close_panel("Files")
        f.close_panel("Database")
        f.until(strip, "its strip")
        f.close_panel("Git")
        f.close_panel("Projects")
        f.until(lambda: left_strip() and strip(), "both strips")
        f.quit()
        f.start()
        f.see("project$")
        f.until(lambda: left_strip() and strip(), "both strips after a restart")
        # Empty, each opens with its key, and says how to fill it.
        f.key("C-S-Right")
        f.see("Nothing open here", "Open a panel")
        f.key("C-S-Right")
        f.gone("Nothing open here")
        f.key("C-S-Left")
        f.click("Open a panel")
        f.see("Search panels")
        f.type("proj")
        f.key("Enter")
        f.until(lambda: left("Projects"), "the projects again")
        # One key folds both, and brings back what was open.
        f.key("C-S-Up")
        f.until(lambda: not at("Projects"), "both folded")
        assert left_strip() and strip(), f.screen()
        f.key("C-S-Up")
        f.until(lambda: left("Projects"), "the projects back")
        # Let go at a strip, it opens that sidebar.
        drag("Projects", 140, 30, drop=False)
        f.see("right sidebar")
        f.mouse(0, 140, 30, end="m")
        f.until(lambda: right("Projects") and left_strip(), "the projects on the right")
        f.quit()


def dialog():
    """The Plugins dialog: allowed, set, turned off and on, its log, added
    and removed, with keys and with clicks."""
    with Plugins("plugin-dialog") as f:
        f.start()
        f.see("project$")
        f.click("Plugins")
        f.see("No plugins yet")
        # A folder that is none, and then one.
        f.click("Add one")
        f.see("The address of its git repository")
        f.type("~/no-plugin-here")
        f.key("Enter")
        f.see("is not a folder")
        f.key("C-u")
        f.type(str(f.copy("notifier")))
        f.key("Enter")
        # Nothing runs before it is allowed.
        f.see("Notifier wants to")
        f.see("Reach localhost:")
        assert f.listed("notifier")["state"]["is"] == "asks"
        time.sleep(0.6)
        f.click("Allow")
        f.see("Permissions")
        f.is_("notifier", "running")
        # A secret is typed hidden, told, and taken back.
        f.click("Not set")
        f.type("tk_hidden")
        f.see("•••••••••")
        f.key("Enter")
        f.see("Set. Type to replace it")
        f.gone("tk_hidden")
        assert f.listed("notifier")["settings"][0]["is_set"]
        f.click("Reset")
        f.see("Not set")
        assert not f.listed("notifier")["settings"][0]["is_set"]
        # Off and on.
        f.click(" On ", dx=1, within=(90, 150))
        f.is_("notifier", "off")
        f.click(" Off ", dx=1, within=(90, 150))
        f.is_("notifier", "running")
        # Added elsewhere, it shows here; its settings with the keys alone.
        f.plugin("add", f.copy("test-runner"), "--yes")
        f.see("Test runner")
        f.click("Notifier", within=(20, 50))
        f.key("Down")
        f.see("After each turn")
        f.key("Right")
        f.type(" -- --quick")
        f.key("Tab")
        kept = lambda: {one["id"]: one.get("value") for one in f.listed("test-runner")["settings"]}
        f.until(lambda: kept()["tests"] == "npm test -- --quick", "the command kept")
        # The switch counts at once; a number that is none is not left.
        f.key("Space")
        f.until(lambda: kept()["after-turns"] is True, "the switch kept")
        # With that it can be reset, which is one more stop on the way.
        f.wait_at("Reset", nth=1)
        f.key("Tab", "Tab")
        f.type("x")
        f.key("Tab")
        f.see("Tries is a whole number")
        f.key("BSpace", "BSpace")
        f.type("5")
        f.key("Tab")
        f.until(lambda: kept()["tries"] == 5, "the number kept")
        # Its log goes on while it shows.
        f.click("Log")
        f.see("[floon] Test runner 1.0.0 runs")
        runs = f.log("test-runner").count("1.0.0 runs")
        f.plugin("restart", "test-runner")
        f.until(lambda: f.screen().count("1.0.0 runs") > runs, "the log going on")
        f.key("Escape")
        # Removed only when asked twice; its folder stays.
        f.click("Remove…")
        f.see("Remove Test runner?")
        f.key("Escape")
        f.click("Remove…")
        f.see("Its folder stays")
        f.key("Right", "Enter")
        f.until(lambda: f.listed("test-runner") is None, "it is gone")
        f.gone("Test runner")
        assert (f.dir / "plugins/test-runner/plugin.toml").exists()
        # From the list of commands too, and nothing typed got to the shell.
        f.key("Escape")
        f.gone("Permissions")
        f.list_commands()
        f.see("Manage plugins…")
        f.key("Tab")
        f.see("Permissions")
        f.key("Escape")
        f.type("echo still-$((40 + 2))\n")
        f.see("still-42")


def service():
    """With floon as a service, a page goes on without its window, and rests
    while nobody looks."""
    with Plugins("plugin-service") as f:
        f.serve()
        folder = f.copy("task-board")
        f.plugin("add", folder, "--yes")

        def open_window():
            f.start()
            f.see("1 project")
            # It is told of the plugins right after what is on screen.
            time.sleep(0.5)

        open_window()
        f.list_commands()
        f.type("open tasks")
        f.see("Open Tasks")
        f.key("Enter")
        f.click("New task")
        f.see("Hours")
        time.sleep(0.6)
        f.type("Kept")
        f.key("Enter")
        f.see("To do (1)", "Kept")
        # A question outlives the window it was asked in.
        f.click("New task")
        f.see("Hours")
        f.kill()
        open_window()
        f.see("Hours")
        time.sleep(0.6)
        f.type("Asked before")
        f.key("Enter")
        f.see("To do (2)", "Asked before")
        f.quit()
        f.is_("task-board", "waiting", timeout=45)
        assert not ours(folder)
        open_window()
        f.see("To do (2)", "Kept")
        f.quit()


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
    from agents import answered, delete, prompt, sessions, start_agent
    ntfy = Ntfy()
    with Plugins(f"plugin-{name}", real_home=True) as f:
        f.start()
        f.see("No agent needs you")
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
            f.plugin("disable", "test-runner")
            # A new one starts with a task of the board's.
            f.plugin("add", f.copy("task-board"), "--yes")
            f.list_commands()
            f.type("open tasks")
            f.see("Open Tasks")
            f.key("Enter")
            f.click("New task")
            f.see("Hours")
            time.sleep(0.6)
            f.type("Reply with just the word it's-ping, no tools.")
            f.key("Enter")
            f.click("Reply with just", button=2)
            f.click("Give to an agent")
            f.see("Which agent?")
            time.sleep(0.6)
            f.click({"claude": "claude_code", "opencode": "open_code"}.get(name, name))
            f.key("Enter")
            f.gone("Which agent?")
            f.until(lambda: answered(f, "it's-ping"), "the task answered", 90)
        finally:
            made = sessions(f)
            f.kill()
            delete(f, made)


def counted():
    """Installs and opens are counted, without a word in the window, and nothing
    once it is turned off: by floon itself and a server that takes them."""
    with Stats("plugin-counted", ["notes"]) as stats:
        env = {"FLOON_NO_STATS": "", "CI": "", "DO_NOT_TRACK": "", "FLOON_STATS_URL": stats.url}
        with Plugins("plugin-counted", env=env) as f:
            config = f.config.read_text()
            public = public_list(f)
            own_list = f.config.read_text()
            # As if it were the public one: GitHub's addresses lead to folders here.
            f.config.write_text(config)
            (f.dir / "home/.gitconfig").write_text(
                f'[url "file://{public}"]\n\tinsteadOf = https://github.com/floon-dev/plugins\n'
                f'[url "file://{f.dir}/"]\n\tinsteadOf = https://github.com/ada/\n')
            f.start()
            f.see("project$")
            assert not f.find("usage counts")
            for name in ("notes", "unheard-of"):
                there = f.dir / name
                f.plugin("new", there)
                f.plugin("remove", name)
                git(there, "init", "--quiet", "--initial-branch=main")
                git(there, "remote", "add", "origin", f"https://github.com/ada/{name}")
                for_its_page(there, categories=["git"])
                commit(there)
                entry = f.plugin("publish", there, "--print")
                # git told it the folder that the address leads to.
                entry = entry.replace(f"file://{f.dir}", "https://github.com/ada")
                (public / "plugins" / f"{name}.json").write_text(entry)
            commit(public, "both")
            for name in ("notes", "unheard-of"):
                f.plugin("add", name, "--yes")
                f.is_(name, "running")
            # Time to say no: nothing was sent yet.
            time.sleep(1)
            assert stats.installs() == {"apps": {}, "plugins": {}}, stats.installs()
            f.quit()

            # Half a minute later.
            kept = f.data / "stats.json"
            said = json.loads(kept.read_text())
            kept.write_text(json.dumps({**said, "sends_from": 0}))
            f.start()
            f.see("project$")
            f.until(lambda: stats.installs()["apps"], "it was counted")
            # A plugin that the server does not find in the list has no number.
            assert stats.installs() == {"apps": {"terminal": 1}, "plugins": {"notes": 1}}, stats.installs()
            numbers = stats.numbers()
            assert numbers["users"] == {"terminal": [1]} and "unheard-of" not in str(numbers), numbers
            f.until(lambda: not json.loads(kept.read_text())["waiting"], "nothing waits")
            # What was sent can be looked at.
            said = f.cli("stats")
            assert "Last sent" in said and '"value": "notes"' in said and "Sent next" not in said, said
            f.quit()

            # The same day again, and turned off.
            f.start()
            f.see("project$")
            assert "Off" in f.cli("stats", "off") and "Off" in f.cli("stats")
            f.plugin("remove", "notes")
            f.plugin("add", "notes", "--yes")
            time.sleep(1)
            assert stats.installs()["plugins"] == {"notes": 1}
            assert stats.numbers() == numbers
            assert "On" in f.cli("stats", "on")
            f.quit()

            # From a list of one's own, nothing is said of it.
            f.config.write_text(own_list)
            f.start()
            f.see("project$")
            f.plugin("remove", "notes")
            f.plugin("add", "notes", "--yes")
            time.sleep(1)
            assert json.loads(kept.read_text())["waiting"] == [] and stats.numbers() == numbers


def told_by_the_installer():
    """Who installs with the command is told there, and counted from the
    first time they open floon."""
    with Stats("plugin-installer", []) as stats:
        env = {"FLOON_NO_STATS": "", "CI": "", "DO_NOT_TRACK": "", "FLOON_STATS_URL": stats.url}
        with Plugins("plugin-installer", env=env) as f:
            assert "floon.dev/privacy" in f.cli("stats", "installed")
            # An update runs the installer again.
            assert f.cli("stats", "installed") == ""
            assert stats.installs()["apps"] == {}
            f.start()
            f.see("project$")
            assert not f.find("usage counts")
            f.until(lambda: stats.installs()["apps"] == {"terminal": 1}, "it was counted")
            assert stats.numbers()["sources"] == {"terminal/install-command": [1]}


SCENARIOS = [life, limits, projects, installs, listed, published, trouble, crashes, ends, commands, settings, used, panel, notebook, account, page, work, told, other, many, panels, dialog, service, counted, told_by_the_installer]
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
