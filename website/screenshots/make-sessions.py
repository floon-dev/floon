#!/usr/bin/env python3
"""Invents the agents' saved sessions of a staged home: conversations of
Claude Code to continue, and older ones of all four agents for the list of a
new tab. Written as each agent writes them itself; none was ever held.

    SET=website ./make-sessions.py
"""
import json
import os
import random
import re
import shutil
import sqlite3
import sys
import uuid
from datetime import datetime, timedelta, timezone

HERE = os.path.dirname(os.path.abspath(__file__))
STAGE = os.environ["SHOTS_STAGE"]
SET = os.environ.get("SET", "website")
HOME = os.path.join(STAGE, "home")
CODE = os.path.join(HOME, "Code") if SET == "phone" else HOME
NOW = datetime.now(timezone.utc)
MODEL = "claude-opus-5-6"
VERSION = "2.1.355"

random.seed(23)


def iso(at):
    return at.strftime("%Y-%m-%dT%H:%M:%S.") + f"{at.microsecond // 1000:03d}Z"


def new_id():
    return str(uuid.UUID(int=random.getrandbits(128), version=4))


def claude(folder, branch, name, ago, turns, session=None, size=0):
    """A conversation: `turns` are what the user wrote, what the agent used
    (tool, input, result), what it answered, and how many seconds it took.
    `ago` is when it ended; `size` fills it up, as long ones are."""
    cwd = os.path.join(CODE, folder)
    session = session or new_id()
    at = NOW - ago - timedelta(seconds=sum(took + 40 for *_, took in turns))
    lines, parent = [{"type": "custom-title", "customTitle": name, "sessionId": session}], None

    def add(kind, **more):
        nonlocal parent
        line = {"parentUuid": parent, "isSidechain": False, "type": kind, "uuid": new_id(), "timestamp": iso(at),
                "userType": "external", "entrypoint": "cli", "cwd": cwd, "sessionId": session, "version": VERSION,
                "gitBranch": branch, **more}
        parent = line["uuid"]
        lines.append(line)

    def says(content, stop="end_turn"):
        add("assistant", requestId=f"req_{random.getrandbits(48):x}", message={
            "id": f"msg_{random.getrandbits(48):x}", "type": "message", "role": "assistant", "model": MODEL,
            "content": [content], "stop_reason": stop, "stop_sequence": None,
            "usage": {"input_tokens": 4, "output_tokens": 160, "cache_read_input_tokens": 38000, "cache_creation_input_tokens": 900}})

    for wrote, used, answer, took in turns:
        add("user", message={"role": "user", "content": wrote})
        for tool, what, result in used:
            at += timedelta(seconds=1)
            identity = f"toolu_{random.getrandbits(64):x}"
            says({"type": "tool_use", "id": identity, "name": tool, "input": what}, "tool_use")
            add("user", message={"role": "user", "content": [{"type": "tool_result", "tool_use_id": identity, "content": result}]})
        at += timedelta(seconds=max(took - len(used), 1))
        says({"type": "text", "text": answer})
        add("system", subtype="turn_duration", durationMs=took * 1000, isMeta=False)
        at += timedelta(seconds=40)
    if size:
        lines.insert(-1, {"type": "file-history-snapshot", "messageId": new_id(), "isSnapshotUpdate": False,
                         "snapshot": {"messageId": new_id(), "trackedFileBackups": {}, "timestamp": iso(at), "note": "·" * (size // 6)}})
    lines.append(lines[0])  # Claude Code writes the name again now and then.
    path = os.path.join(HOME, ".claude", "projects", re.sub(r"[^A-Za-z0-9]", "-", cwd), session + ".jsonl")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as file:
        file.writelines(json.dumps(line) + "\n" for line in lines)
    when = (NOW - ago).timestamp()
    os.utime(path, (when, when))
    return session


def codex(folder, branch, title, ago, size):
    session, cwd, at = new_id(), os.path.join(CODE, folder), NOW - ago
    path = os.path.join(HOME, ".codex", "sessions", at.strftime("%Y/%m/%d"), f"rollout-{at:%Y-%m-%dT%H-%M-%S}-{session}.jsonl")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as file:
        file.write(json.dumps({"type": "session_meta", "timestamp": iso(at), "payload": {"id": session, "cwd": cwd, "git": {"branch": branch}}}) + "\n")
        file.write(json.dumps({"type": "note", "timestamp": iso(at), "payload": "." * size}) + "\n")
    db = sqlite3.connect(os.path.join(HOME, ".codex", "state_5.sqlite"))
    db.executescript("""CREATE TABLE IF NOT EXISTS threads (id TEXT, cwd TEXT, name TEXT, title TEXT, first_user_message TEXT,
        git_branch TEXT, updated_at INTEGER, rollout_path TEXT, archived INTEGER, attached_thread_parent_id TEXT, thread_source TEXT);
        CREATE TABLE IF NOT EXISTS thread_spawn_edges (parent_thread_id TEXT, child_thread_id TEXT);""")
    db.execute("INSERT INTO threads VALUES (?,?,?,?,?,?,?,?,0,NULL,'user')", (session, cwd, title, title, title, branch, int(at.timestamp()), path))
    db.commit()


def open_code(folder, title, ago):
    path = os.path.join(HOME, ".local", "share", "opencode", "opencode.db")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    db = sqlite3.connect(path)
    db.execute("CREATE TABLE IF NOT EXISTS session_v2 (id TEXT, parent_id TEXT, directory TEXT, title TEXT, time_updated INTEGER, time_archived INTEGER)")
    db.execute("INSERT INTO session_v2 VALUES (?,NULL,?,?,?,NULL)", ("ses_" + new_id()[:8], os.path.join(CODE, folder), title, int((NOW - ago).timestamp() * 1000)))
    db.commit()


def antigravity(folder, title, ago, size):
    home, identity = os.path.join(HOME, ".gemini", "antigravity-cli"), new_id()
    os.makedirs(os.path.join(home, "conversations"), exist_ok=True)
    with open(os.path.join(home, "conversations", identity + ".db"), "wb") as file:
        file.write(b"\0" * size)
    db = sqlite3.connect(os.path.join(home, "conversation_summaries.db"))
    db.execute("""CREATE TABLE IF NOT EXISTS conversation_summaries (conversation_id TEXT, title TEXT, preview TEXT, step_count INTEGER,
        last_modified_time DATETIME, workspace_uris TEXT, parent_conversation_id TEXT, nesting_depth INTEGER)""")
    db.execute("INSERT INTO conversation_summaries VALUES (?,?,'',4,?,?,'',0)", (
        identity, title, (NOW - ago).strftime("%Y-%m-%d %H:%M:%S.0+00:00"), json.dumps(["file://" + os.path.join(CODE, folder)])))
    db.commit()


# The conversation of the first picture, up to where the user says yes.
FORM = [
    ("How should a discount code work on the cart page?",
     [("Read", {"file_path": "src/views/cart-page.ts"}, "…"), ("Read", {"file_path": "src/cart/discounts.ts"}, "…")],
     "The cart page already shows a discount line when the cart has a code, but it has no box for typing one in. I suggest this:\n\n"
     "- Add a small \"Discount code\" field with an Apply button under the totals, accepting any capitals and extra spaces.\n"
     "- For a valid code, save it on the cart and reload the page, showing the discount line and the new total.\n"
     "- For an unknown code, leave the cart unchanged and show a short \"That code isn't valid\" message by the field.", 4),
    ("And if the cart already has a code?", [],
     "I suggest one code at a time, so a new valid code replaces the old one. A mistyped or unknown code should leave the "
     "current one in place. The discount line should also get a small \"Remove\" button.", 2),
]
# The conversation on the phone.
TOTAL = [
    ("How is the cart total calculated? Keep it short.", [("Read", {"file_path": "src/cart/total.ts"}, "…")],
     "In `totals()` (`src/cart/total.ts:19`):\n\n"
     "1. **Subtotal:** price × quantity, summed over all items.\n"
     "2. **Discount:** worked out on the subtotal from the cart's discount code.\n"
     "3. **Tax:** 19% VAT on the subtotal minus the discount.\n"
     "4. **Total:** subtotal − discount + tax.\n\n"
     "Shipping isn't part of this total.", 9),
    ("Can a discount make the total negative?", [("Read", {"file_path": "src/cart/discounts.ts"}, "…")],
     "No. The only codes are `SAVE10` (10%) and `FRIENDS20` (20%), only one applies per cart, and an unknown code takes "
     "off nothing (`src/cart/discounts.ts`).\n\n"
     "Nothing in `discountOn` caps the amount, though, so a code added later with more than 100% would make the total negative.", 11),
]
SHORT = [("What does this do?", [], "It works out what an order costs.", 3)]
minutes, hours, days = (lambda n: timedelta(minutes=n)), (lambda n: timedelta(hours=n)), (lambda n: timedelta(days=n))
WORKS_ON = "feature/discount-codes"


def main():
    for name in (".claude", ".codex", ".gemini", ".local/share/opencode"):
        path = os.path.join(HOME, name)
        # Never through a link: it could lead to your own sessions.
        if not os.path.realpath(path).startswith(os.path.realpath(HOME) + os.sep):
            sys.exit(f"{path} leads out of the staged home")
        if os.path.exists(path):
            shutil.rmtree(path)
    ids = {
        "form": claude("shop", WORKS_ON, "discount code form", minutes(1), FORM, size=610_000),
        "limit": claude("api", "main", "rate limiting", minutes(3), [
            ("Which routes does this service have, and which of them check the API key?", [],
             "Five routes. All but `/health` check the API key, in `src/middleware/auth.ts`.", 6)]),
        "guide": claude("docs", "main", "discount codes guide", minutes(12), [
            ("Add a guide on discount codes for the support team.", [],
             "Done. `guides/discount-codes.md` explains the codes, and `index.md` links to it.", 48)]),
    }
    if SET == "phone":
        ids["total"] = claude("shop", WORKS_ON, "cart total", minutes(2), TOTAL)
    if SET == "website":
        claude("shop", WORKS_ON, "delivery options", hours(2), SHORT, size=480_000)
        claude("shop", "main", "fix flaky test", hours(5), SHORT, size=206_000)
        antigravity("shop", "Explanation of cart totals", hours(20), 480_000)
        open_code("shop", "Shipping cost calculation", days(1))
        codex("shop", WORKS_ON, "Review uncommitted changes", days(1) + hours(3), 245_000)
        claude("shop", "main", "product search", days(2), SHORT, size=204_000)
        claude("shop", "feature/payment-webhook", "stripe webhook", days(3), SHORT, size=208_000)
        claude("shop", "main", "shipping rates", days(5), SHORT, size=205_000)
    with open(os.path.join(STAGE, "run", "sessions.json"), "w") as file:
        json.dump(ids, file, indent=1)


if __name__ == "__main__":
    main()
