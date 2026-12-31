#!/usr/bin/env python3
"""The four real agents in a real floon, all at once, with harmless prompts:
each answers, asks, is interrupted, and continues after floon restarts.
They run as the user signed in here; only the sessions made are deleted.

    agents.py [--background] [claude codex opencode antigravity]

With `--background` systemd runs floon, by `floon service`.
"""

import json
import re
import shutil
import subprocess
import sys
import time
import traceback
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from background import installed
from floon import Failed, Floon

NAMES = {"claude": "Claude Code", "codex": "Codex", "opencode": "OpenCode", "antigravity": "Antigravity"}
PONG = "Reply with just the word pong, no tools."
ASK = ("Use your question tool to ask me one question: tea or coffee? "
       "Offer exactly the options Tea and Coffee. Afterwards reply with just: noted.")
COUNT = "Count from 1 to 600, one number per line, no tools, nothing left out."


def sessions(floon):
    """The agents' sessions in floon's saved workspace."""
    found = []

    def look(value):
        if isinstance(value, dict):
            if isinstance(value.get("session"), dict) and "agent" in value["session"]:
                found.append((value["session"]["agent"], value["session"]["id"]))
            for each in value.values():
                look(each)
        elif isinstance(value, list):
            for each in value:
                look(each)

    look(json.loads((floon.state / "state.json").read_text()))
    return found


def delete(floon, made):
    """Deletes the sessions `made`, and nothing else."""
    for agent, session in made:
        assert re.fullmatch(r"[\w-]{16,}", session), session
        home = Path.home()
        if agent == "claude_code":
            folder = home / ".claude/projects" / re.sub(r"[^A-Za-z0-9]", "-", str(floon.project))
            (folder / f"{session}.jsonl").unlink(missing_ok=True)
            shutil.rmtree(folder / session, ignore_errors=True)
            if folder.is_dir() and not any(folder.iterdir()):
                folder.rmdir()
        elif agent == "codex":
            subprocess.run(["codex", "delete", "--force", session], capture_output=True)
        elif agent == "open_code":
            subprocess.run(["opencode", "session", "delete", session], capture_output=True, cwd=floon.project)
        elif agent == "antigravity":
            of = home / ".gemini/antigravity-cli"
            for side in ("", "-wal", "-shm"):
                (of / f"conversations/{session}.db{side}").unlink(missing_ok=True)
            shutil.rmtree(of / "brain" / session, ignore_errors=True)


def start_agent(floon, name):
    """Opens a tab with a new session of the agent, ready for a prompt."""
    floon.key("M-n")
    floon.click(f"New {NAMES[name]} session")
    ready = {"claude": "shift+tab", "codex": "? for shortcuts", "opencode": "ctrl+p commands",
             "antigravity": "? for shortcuts"}[name]
    floon.until(lambda: ready in floon.screen() or "trust" in floon.screen(), f"{name} started", 40)
    if "trust" in floon.screen() and ready not in floon.screen():
        time.sleep(0.5)
        if "❯ No" in floon.screen():
            floon.key("Down")
            floon.see("❯ Yes")
        floon.key("Enter")
        floon.see(ready, timeout=30)
    time.sleep(1)


def plan_mode(floon, tab=None):
    """Codex has its question tool in plan mode only."""
    if tab:
        floon.click(f"  {tab} ", dx=3, within=(0, 30))
        floon.until(lambda: "OpenAI Codex" in main_area(floon), "Codex's tab")
        time.sleep(0.3)
    floon.key("BTab")
    floon.see("Plan mode")


def prompt(floon, text):
    floon.type(text)
    time.sleep(0.5)
    floon.key("Enter")


def answered(floon, word):
    """Whether `word` stands on a line of its own: the agent's, not the prompt."""
    return re.search(rf"^[^\w]*{word}\.?[^\w]*$", main_area(floon), re.M | re.I)


def marked(floon, text):
    """Whether the prompt `text` shows with its bar."""
    return re.search(rf"▐\W*{re.escape(text[:20])}", main_area(floon))


def main_area(floon):
    return "\n".join(line[29:116] for line in floon.screen().split("\n")[2:])


def agent(name):
    background = "--background" in sys.argv
    with (installed(f"floon-e2e-{name}") if background else Floon(f"agent-{name}", real_home=True)) as f:
        made = []
        try:
            f.start()
            f.see("No agent needs you")
            time.sleep(1)
            start_agent(f, name)
            prompt(f, PONG)
            f.until(lambda: answered(f, "pong"), "pong", 60)
            f.until(lambda: sessions(f), "its session saved", 15)
            made = sessions(f)
            time.sleep(2)
            asked = True
            if name == "codex":
                plan_mode(f)
            prompt(f, ASK)
            f.until(lambda: "No agent needs you" not in f.screen() or answered(f, "noted")
                    or name != "codex" and re.search("tea or coffee", main_area(f).split("just: noted")[-1], re.I), "a question", 60)
            if "No agent needs you" in f.screen():
                asked = False  # It asked in words, without its tool.
            else:
                if name == "codex":
                    f.key("S-Left")
                    time.sleep(0.5)
                f.key("Enter")
                f.until(lambda: answered(f, "noted"), "noted", 60)
                f.see("No agent needs you")
            time.sleep(2)
            prompt(f, COUNT)
            f.until(lambda: re.search(r"^\W*(1[0-9]|2[0-9])\W*$", main_area(f), re.M) or working(f), "counting", 60)
            time.sleep(1)
            f.key("Escape")
            if name == "opencode":
                f.key("Escape")
            f.until(lambda: not working(f), "interrupted", 20)
            last = ASK if taken_back(f, name) else COUNT
            f.key("C-Up")
            f.until(lambda: marked(f, last), "the last prompt", 20)
            f.key("C-Up")
            f.until(lambda: marked(f, PONG if last == ASK else ASK), "the one before", 20)
            f.key("C-Down")
            f.until(lambda: marked(f, last), "the last one again", 20)
            f.quit()
            made = list({*made, *sessions(f)})
            if background:
                f.cli("service", "restart", "--force")
            f.start()
            f.until(lambda: sessions(f) and re.search(r"count|pong|noted|\d", main_area(f), re.I), "continued", 40)
            time.sleep(4)
            f.quit()
            assert set(sessions(f)) & set(made), "the same session continues"
            return f"asked with its tool: {asked}"
        finally:
            f.kill()
            if background:
                f.cli("service", "stop", "--force")
            delete(f, made)


def taken_back(floon, name):
    """Whether the prompt COUNT is none any more: OpenCode and Claude take one
    back if its answer did not begin, Claude into its field."""
    shown = main_area(floon)
    if name == "opencode":
        return not re.search(r"^\W*1\W*$", shown, re.M)
    return name == "claude" and re.search(r"─{20,}\W*❯\W*" + re.escape(COUNT[:30]), shown)


def working(floon):
    """Whether the projects panel shows the agent at work, by its spinner."""
    return re.search(r"[⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏]", "\n".join(line[:29] for line in floon.screen().split("\n")))


def attempt(name):
    start = time.monotonic()
    try:
        said = agent(name)
        return True, f"ok     {name} ({time.monotonic() - start:.0f} s) {said}"
    except Exception as error:
        told = str(error) if isinstance(error, Failed) else traceback.format_exc()
        if "Model unavailable" in told:
            told = "its model is unavailable: the provider's, not floon's. Run it again later.\n" + told
        return False, f"FAILED {name} ({time.monotonic() - start:.0f} s)\n{told}"


def main():
    names = [name for name in sys.argv[1:] if name != "--background"] or list(NAMES)
    with ProcessPoolExecutor(4) as pool:
        done = list(pool.map(attempt, names))
    print("\n".join(told for _, told in done))
    return sum(not ok for ok, _ in done)


if __name__ == "__main__":
    sys.exit(main())
