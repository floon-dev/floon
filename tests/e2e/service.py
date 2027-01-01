#!/usr/bin/env python3
"""floon as a service: its window opens and closes on what runs, each side
dies, and the command line manages projects and devices.

    service.py [name…]      FLOON_BIN=… for another floon than target/release/floon
"""

import json
import os
import re
import signal
import socket
import sys
import time
from concurrent.futures import ThreadPoolExecutor

from floon import REPO, Floon
from scenarios import MIDDLE, RIGHT, SEED, open_floon, retype
from services import Relay, Stats


def pid(f, window="main"):
    return int(f.tmux("display-message", "-p", "-t", window, "#{pane_pid}"))


def window():
    """The window closes and opens again on what runs, however it closed."""
    with Floon("service") as f:
        f.shell(SEED)
        service = f.serve()
        assert "runs already" in f.cli("serve", code=1)
        f.start()
        f.see("No agent needs you", "project$")
        # Something runs and changes wait: quitting asks nothing.
        f.panel("Database")
        f.click("users", double=True, within=RIGHT)
        f.click("Read only")
        f.see("llow")
        f.key("Enter")
        f.gone("Read only")
        f.click("Ana", double=True)
        retype(f, "Anna")
        f.see("1 row changed")
        f.click("1 project", within=MIDDLE)
        f.run("sleep 2; echo out-$((40+2))")
        f.see("sleep 2")
        # A second window has its own workspace, as ever.
        f.start(window="second")
        f.see("No agent needs you", "project$", window="second")
        assert "sleep 2" not in f.screen("second")
        f.quit("second")
        f.key("C-q")
        f.until(lambda: not f.running(), "the window closed at once", timeout=2)
        assert service.poll() is None
        f.start()
        f.see("No agent needs you", "out-42")
        f.click("2 ▦ users", within=MIDDLE)
        f.see("Anna", "1 row changed")
        f.click("1 project", within=MIDDLE)
        # The window dies, or its terminal is closed.
        os.kill(pid(f), signal.SIGKILL)
        f.until(lambda: not f.running(), "the window is gone")
        f.start()
        f.see("No agent needs you", "out-42")
        f.kill()
        f.start()
        f.see("No agent needs you", "out-42")
        # The service dies: the window ends. Its socket stays, and the next
        # one takes it over.
        service.kill()
        service.wait()
        f.until(lambda: not f.running(), "the window ended")
        assert (f.state / "state.sock").exists()
        service = f.serve()
        f.start()
        f.see("No agent needs you", "1 project")
        # Stopped, it saves and ends its window.
        service.send_signal(signal.SIGINT)
        assert service.wait(10) == 0
        f.until(lambda: not f.running(), "the window ended")
        assert not (f.state / "state.sock").exists()
        # In a window of its own, floon is as ever.
        f.start()
        f.see("No agent needs you", "1 project")
        assert "open in a window" in f.cli("serve", code=1)
        # The command line reaches it there too.
        assert "project" in f.cli("project", "list")
        f.quit()
        assert "floon does not run" in f.cli("project", "list", code=1)


def versions():
    """A service of another version: said so, or refused where the two would
    not understand each other."""
    with Floon("versions") as f, socket.socket(socket.AF_UNIX) as server:
        revision = int(re.search(r"PROTOCOL_REVISION: u32 = (\d+)",
                                 (REPO / "crates/protocol/src/wire.rs").read_text())[1])
        f.state.mkdir(parents=True, exist_ok=True)
        server.bind(str(f.state / "state.sock"))
        server.listen()

        def answer(revision):
            client, _ = server.accept()
            asked = json.loads(client.recv(4096).splitlines()[0])
            assert asked["method"] == "initialize", asked
            result = {"protocol": asked["params"]["protocol"], "revision": revision,
                      "server": {"name": "floon", "version": "0.0.9"}, "rights": []}
            client.sendall(json.dumps({"jsonrpc": "2.0", "id": asked["id"],
                                       "result": result}).encode() + b"\n")
            return client

        f.start()
        with answer(revision):
            f.see("still runs floon 0.0.9")
        f.until(lambda: not f.running(), "the window ended")
        with ThreadPoolExecutor(1) as beside:
            answered = beside.submit(answer, revision + 1)
            said = f.cli("project", "list", code=1)
            answered.result().close()
        assert "another version" in said and "Restart it" in said, said


def odd_names():
    """A terminal in a folder whose name is not UTF-8: all else goes on."""
    with Floon("odd-names") as f:
        os.mkdir(os.fsencode(f.project) + b"/caf\xe9")
        f.serve()
        f.start()
        f.see("No agent needs you", "project$", "caf")
        f.run("cd caf*; echo in-$((1+1))")
        f.see("in-2")
        time.sleep(1.5)  # Until floon saw where the shell is.
        f.key("M-n")
        f.see("New terminal")
        f.key("Enter")
        f.wait_at("2 project")
        f.until(lambda: len(json.loads((f.state / "state.json").read_text())["workspace"]["projects"][0]["tabs"]) == 2,
                "saved")


def projects():
    """Projects listed, added and removed from the command line."""
    with Floon("projects") as f:
        f.serve()
        f.start()
        f.see("No agent needs you", "project$")
        f.shell("mkdir -p other/sub")
        assert "Added" in f.cli("project", "add", "other")
        assert "already" in f.cli("project", "add", "./other")
        f.cli("project", "add", "other/sub", "--name", "Deep")
        assert "is not a folder" in f.cli("project", "add", "nowhere", code=1)
        f.see("other", "Deep")
        listed = json.loads(f.cli("project", "list", "--json"))
        assert [p["name"] for p in listed] == ["project", "other", "Deep"], listed
        assert listed[1]["folder"] == str(f.project / "other")
        # What runs is not stopped unasked.
        f.run("sleep 300")
        f.until(lambda: "1 running" in f.cli("project", "list"), "it runs")
        assert "--force" in f.cli("project", "remove", "project", code=1)
        f.cli("project", "remove", "project", "--force")
        f.cli("project", "remove", "other")
        assert "No project is named" in f.cli("project", "remove", "other", code=1)
        assert [p["name"] for p in json.loads(f.cli("project", "list", "--json"))] == ["Deep"]


def devices():
    """Another computer paired, paused, resumed and removed from the
    command line, with no window open."""
    with Relay("service") as relay, Floon("served", relay=relay.url) as f, \
            open_floon("beside", relay=relay.url) as away:
        f.serve()
        assert "None" in f.cli("device", "list")
        f.start("device", "add", window="add")
        f.tmux("set", "-g", "remain-on-exit", "on")
        f.see("▀▀▀", "Scan it", "://", window="add")
        link = "".join(re.search(r"https://\S+(?:\n\S+)*", f.screen("add"))[0].split())
        away.key("M-p")
        away.see("Got a link?")
        away.type(link)
        away.key("Enter")
        f.see("wants to pair", "[y/N]", timeout=15, window="add")
        code = re.search(r"Its code: (.+)", f.screen("add"))[1].strip()
        away.see(code)
        f.type("y", window="add")
        f.key("Enter", window="add")
        f.see("Paired", window="add")
        [device] = json.loads(f.cli("device", "list", "--json"))
        assert "connected" in f.cli("device", "list")
        f.cli("device", "pause", device["name"])
        assert "paused" in f.cli("device", "list")
        f.cli("device", "resume", device["id"])
        assert "paused" not in f.cli("device", "list")
        f.cli("device", "remove", device["name"])
        assert "None" in f.cli("device", "list")
        assert "No device is named" in f.cli("device", "remove", "x", code=1)
        # Stopped by the user, and denied.
        f.start("device", "add", window="stop")
        f.see("Scan it", window="stop")
        f.key("C-c", window="stop")
        f.see("Not paired", window="stop")


def counted():
    """A service nobody opens a window on is counted too, ten minutes after
    it said so; one that was used before is no new install."""
    with Stats("served", []) as stats:
        env = {"FLOON_NO_STATS": "", "CI": "", "DO_NOT_TRACK": "", "FLOON_STATS_URL": stats.url}
        with Floon("served-counted", env=env) as f:
            def serve(says):
                service = f.serve()
                said = f.said
                assert ("counts installs and opens, anonymously" in said) == says, said
                return service

            def stop(service):
                service.send_signal(signal.SIGINT)
                assert service.wait(10) == 0

            kept = f.data / "stats.json"
            service = serve(says=True)
            time.sleep(1)
            assert stats.installs()["apps"] == {}
            stop(service)
            kept.write_text(json.dumps({**json.loads(kept.read_text()), "sends_from": 0}))
            service = serve(says=False)
            f.until(lambda: stats.installs()["apps"] == {"terminal": 1}, "it was counted")
            numbers = stats.numbers()
            assert numbers["users"] == {"terminal": [1]}, numbers
            # A window on it is the same floon, open the same day.
            f.start()
            f.see("No agent needs you")
            time.sleep(1)
            assert not f.find("counts installs") and stats.numbers() == numbers
            f.kill()
            stop(service)
            # As if floon had been used here before it counted.
            kept.unlink()
            service = serve(says=True)
            stop(service)
            assert json.loads(kept.read_text())["waiting"] == []


if __name__ == "__main__":
    names = {"window": window, "versions": versions, "odd_names": odd_names, "projects": projects, "devices": devices,
             "counted": counted}
    failed = 0
    for name in sys.argv[1:] or names:
        begun = time.monotonic()
        try:
            names[name]()
            print(f"ok     {name} ({time.monotonic() - begun:.1f} s)", flush=True)
        except Exception as error:
            failed += 1
            print(f"FAILED {name}: {error!r}\n{error}", flush=True)
    sys.exit(failed)
