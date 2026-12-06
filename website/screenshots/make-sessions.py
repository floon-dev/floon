#!/usr/bin/env python3
"""Gives the shop a few saved Claude Code sessions from earlier days, for
floon's session picker. Each is a real, short conversation, held now and
then dated back: its times are moved, its branch set and its name given,
as `/rename` would.

    make-sessions.py
"""
import datetime
import json
import os
import re
import subprocess
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
STAGE = os.path.join(HERE, "stage")
HOME = os.path.join(STAGE, "home")
SHOP = os.path.join(HOME, "shop")
SESSIONS = os.path.join(HOME, ".claude", "projects", re.sub(r"[^A-Za-z0-9]", "-", SHOP))

# Name, branch, how long ago, and what was asked.
EARLIER = [
    ("fix flaky test", "main", datetime.timedelta(minutes=26),
     "Read test/cart.test.ts. In two sentences: does any test depend on the order they run in?"),
    ("product search", "main", datetime.timedelta(hours=3),
     "In two sentences: how does src/catalog/search.ts match a query?"),
    ("stripe webhook", "feature/payment-webhook", datetime.timedelta(days=1, hours=2),
     "In two sentences: what would a webhook handler for src/checkout/payment.ts have to do?"),
    ("shipping rates", "main", datetime.timedelta(days=4),
     "In two sentences: how is shipping priced in src/cart/shipping.ts?"),
]

ENV = {
    "HOME": HOME,
    "PATH": os.path.join(STAGE, "bin") + ":/usr/bin:/bin",
    "LANG": "C.UTF-8",
    "TERM": "xterm-256color",
    "GIT_CEILING_DIRECTORIES": STAGE,
}

TIME = re.compile(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z")


def main():
    for name, branch, ago, prompt in EARLIER:
        session = str(uuid.uuid4())
        subprocess.run(
            ["claude", "--model", "haiku", "--session-id", session, "-p", prompt],
            cwd=SHOP, env=ENV, check=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
        )
        path = os.path.join(SESSIONS, session + ".jsonl")
        with open(path) as file:
            text = file.read()

        def earlier(match):
            time = datetime.datetime.strptime(match.group(), "%Y-%m-%dT%H:%M:%S.%fZ") - ago
            return time.strftime("%Y-%m-%dT%H:%M:%S.") + f"{time.microsecond // 1000:03d}Z"

        text = TIME.sub(earlier, text)
        # Held in a terminal, not by a script: floon leaves those out.
        text = text.replace('"entrypoint":"sdk-cli"', '"entrypoint":"cli"')
        text = re.sub(r'"gitBranch":"[^"]*"', f'"gitBranch":{json.dumps(branch)}', text)
        text += json.dumps({"type": "custom-title", "customTitle": name, "sessionId": session}) + "\n"
        with open(path, "w") as file:
            file.write(text)
        when = (datetime.datetime.now() - ago).timestamp()
        os.utime(path, (when, when))
        print(name, "→", path)


main()
