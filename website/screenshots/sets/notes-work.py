#!/usr/bin/env python3
"""An invented afternoon in the shop: notes, and a Claude Code session that
was sent two tasks of one and wrote two into it. The real Claude Code opens
the session; what it did to the note, sets/notes.sh does for real."""
import importlib.util
import os
import time
from datetime import timedelta
from pathlib import Path

HERE = Path(__file__).resolve().parent
found = importlib.util.spec_from_file_location("sessions", HERE.parent / "make-sessions.py")
sessions = importlib.util.module_from_spec(found)
found.loader.exec_module(sessions)

HOME = Path(os.environ["SHOTS_STAGE"]) / "home"
NOTES = HOME / ".local/share/floon/plugins/data/notes/notes"
SESSION = "7d2c9a4e-31b5-4f0a-8c6d-5e1f0b9a2d73"

# Folder, minutes since it was changed, text.
WRITTEN = [
    ("shop", 6, """Checkout

Live on Friday, before the newsletter goes out.

- [ ]  Free shipping from 50 €
- [ ]  Keep the discount code after a reload
- [ ]  Order button above the keyboard on phones

Ask Mia what express costs in January
"""),
    ("shop", 95, "Newsletter\n\n- [ ]  Three pictures of the new mugs\n- [ ]  Subject line, not longer than 40 letters\n"),
    ("shop", 60 * 26, "Questions for the warehouse\n\nWhen does the last parcel leave on Fridays?\n"),
    ("shop", 60 * 24 * 4, "Ideas for spring\n\nGift cards, and a bundle for two\n"),
    ("Everywhere", 60 * 5, "How I like commits\n\nOne thing each, and say why\n"),
    ("Everywhere", 60 * 24 * 2, "Talk in March\n\n- [x]  Title\n- [ ]  Outline\n"),
]

SENT = """From my note “Checkout”:
- [ ]  Free shipping from 50 €
- [ ]  Keep the discount code after a reload

Tick each off once it is done: floon plugin run notes done "Checkout" "<task>\""""


def done(task):
    return ("Bash", {"command": f'floon plugin run notes done "Checkout" "{task}"', "description": "Tick off the task"}, f"Ticked off: {task}")


def edit(file):
    return ("Edit", {"file_path": str(HOME / "shop" / file), "old_string": "a", "new_string": "b"}, "The file has been updated.")


TURNS = [
    (SENT,
     [("Read", {"file_path": "src/cart/total.ts"}, "…"), edit("src/cart/total.ts"), done("Free shipping from 50 €"),
      edit("src/cart/discounts.ts"), done("Keep the discount code after a reload")],
     "Both are done, and ticked off in your note:\n\n"
     "- **Free shipping:** orders from 50 € ship free, counted after the discount.\n"
     "- **Discount code:** the cart keeps it, and drops it once it has ended.", 184),
    ("What else should we do before Friday? Write it into my note",
     [("Bash", {"command": 'floon plugin run notes add "Checkout" "- [ ] Show the delivery date in the cart\n- [ ] Test an order with two addresses"',
                "description": "Add two tasks to the note"}, "Added to “Checkout”")],
     "I added two tasks to “Checkout”: show the delivery date in the cart, and test an order with two addresses. "
     "The second matters more, as nothing tests it yet.", 21),
]


def main():
    for folder, ago, text in WRITTEN:
        file = NOTES / folder / (text.split("\n", 1)[0] + ".md")
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)
        os.utime(file, (time.time() - ago * 60,) * 2)
    (NOTES.parent / "notes.json").write_text(sessions.json.dumps({
        "folders": {"": "Everywhere", str(HOME / "shop"): "shop"}, "projects": {}, "notes": {}, "open": {}, "agents": {}}))
    sessions.claude("shop", "main", "Checkout for Friday", timedelta(minutes=2), TURNS, SESSION)


main()
