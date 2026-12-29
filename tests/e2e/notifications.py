#!/usr/bin/env python3
"""Whether a phone is told what an agent asks: not while the user is at
floon's window, but once they left it. The phone is one floon keeps as
paired, never connected; the test's relay reaches no push service and
refuses each push, which floon logs. With a real Claude Code.

    notifications.py [name]      a name of its own, to run two at once
"""

import base64
import json
import os
import sys
import time

from agents import ASK, answered, delete, prompt, sessions, start_agent
from floon import Floon
from services import Relay

FOCUS_LOST = "\x1b[O"
PHONE = {"key": base64.urlsafe_b64encode(os.urandom(32)).decode().rstrip("="), "name": "Test phone",
         "platform": "android", "paired": 1, "push": {"service": "fcm", "token": "none"}}


def main():
    name = sys.argv[1] if len(sys.argv) > 1 else "notifications"
    with Relay(name) as relay, Floon(name, relay=relay.url, real_home=True) as f:
        f.env["FLOON_LOG"] = "remote=debug"
        (f.data / "remote").mkdir(parents=True)
        (f.data / "remote/devices.json").write_text(json.dumps({"devices": [PHONE]}))
        logged = lambda text: any(text in log.read_text() for log in f.state.glob("logs/*"))
        try:
            f.start()
            f.see("No agent needs you")
            time.sleep(1)
            start_agent(f, "claude")
            prompt(f, ASK)
            f.until(lambda: "No agent needs you" not in f.screen(), "a question", 60)
            time.sleep(2)
            assert logged("relay"), "nothing logged of the relay"
            assert not logged("NotPushed"), "told while the user is at the computer"
            f.key("Enter")
            f.until(lambda: answered(f, "noted"), "noted", 60)
            f.see("No agent needs you")
            time.sleep(1)
            prompt(f, ASK)
            f.type(FOCUS_LOST)
            f.until(lambda: "No agent needs you" not in f.screen(), "a second question", 60)
            f.until(lambda: logged("NotPushed"), "the phone told", 5)
            print(f"ok     {name}: quiet at the computer, told once away")
        finally:
            made = sessions(f) if (f.state / "state.json").exists() else []
            f.kill()
            delete(f, made)


if __name__ == "__main__":
    main()
