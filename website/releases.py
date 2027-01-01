"""What the changelog shows: each release of floon and of its app, in the words
of its notes on GitHub, and each plugin that came to the list.

Notes can be written or changed after a release. pages.yml builds the site
again then: `releases.txt` says which notes are online, one line for each
release with the time it was changed last.

What GitHub answered is kept in .cache/releases for a few minutes."""

import json
import os
import re
import sys
import time
import urllib.request
from datetime import date
from itertools import groupby
from pathlib import Path

import plugins as listed

ROOT = Path(__file__).resolve().parent
CACHE = ROOT / ".cache" / "releases"
FRESH = 600
REPOSITORIES = {"terminal": "floon-dev/floon", "android": "floon-dev/floon-mobile"}
NAMES = {"terminal": "floon", "android": "Android app"}
# Notes from before were lists of commits.
FIRST = (0, 2, 0)
# The releases with a picture: its name in images.json.
PICTURES = {"v0.6.5": "changelog-colors", "v0.6.0": "changelog-panels", "app-0.2.4": "changelog-session"}
DEVELOPERS = r"(For plugins|Making plugins|For apps)"


def answered(repository):
    """The releases of `repository`, the newest first."""
    kept = CACHE / f"{repository.split('/')[1]}.json"
    if kept.is_file() and time.time() - kept.stat().st_mtime < FRESH:
        return json.loads(kept.read_text())
    asked = urllib.request.Request(f"https://api.github.com/repos/{repository}/releases?per_page=100", headers={"User-Agent": "floon-website"})
    # Without a token GitHub soon has enough of a shared address.
    if token := os.environ.get("GH_TOKEN"):
        asked.add_header("Authorization", f"Bearer {token}")
    try:
        with urllib.request.urlopen(asked, timeout=20) as answer:
            releases = [one for one in json.load(answer) if not one["draft"] and not one["prerelease"]]
    except (OSError, ValueError) as why:
        if kept.is_file():
            print(f"releases.py: {repository}: {why}; what is kept is used", file=sys.stderr)
            return json.loads(kept.read_text())
        # Better the page that is online than one without its content.
        sys.exit(f"releases.py: {repository}: {why}")
    CACHE.mkdir(parents=True, exist_ok=True)
    kept.write_text(json.dumps(releases))
    return releases


def said_notes(body, tag):
    """Notes as what is new, what was fixed and what is for developers, each
    a list of lines of HTML. What only says how to install, or with what it
    works, is left to GitHub."""
    from markdown_it import MarkdownIt

    notes = {"new": [], "fixed": [], "developers": []}
    # As scripts/release-notes.sh writes them: commits, until someone writes better ones.
    if body.lstrip().startswith("## Changes"):
        return notes
    read = MarkdownIt("commonmark", {"html": False})
    inside = 0
    for token in read.parse(body):
        inside += {"list_item_open": 1, "list_item_close": -1}.get(token.type, 0)
        if token.type != "inline" or not inside:
            continue
        line, kind = token.content, "new"
        if re.match(r"Works with (app|floon) ", line):
            continue
        if found := re.match(r"\**Fixed:?\**:?\s+", line):
            kind = "fixed"
        elif found := re.match(rf"\*\*{DEVELOPERS}:\*\*\s+", line):
            kind = "developers"
        else:
            found = re.match(r"New:\s+", line)
        if found:
            line = line[found.end():]
            # floon's name stays small.
            line = line if line.startswith("floon") else line[:1].upper() + line[1:]
        said = read.renderInline(line if line.endswith((".", "!", "?")) else f"{line}.")
        # The guides are in the repository, as they were with the release.
        said = re.sub(r"<code>(docs/[\w/.-]+\.md)</code>", rf'<a href="https://github.com/{REPOSITORIES["terminal"]}/blob/{tag}/\1">\1</a>', said)
        notes[kind].append({"line": said})
    return notes


def released(kind):
    for one in answered(REPOSITORIES[kind]):
        number = one["tag_name"].removeprefix("v")
        if not re.fullmatch(r"\d+\.\d+\.\d+", number) or tuple(map(int, number.split("."))) < FIRST:
            continue
        identity = f"v{number}" if kind == "terminal" else f"app-{number}"
        notes = said_notes(one["body"] or "", one["tag_name"] if kind == "terminal" else "main")
        yield {
            "kind": kind, "id": identity, "name": NAMES[kind], "number": number,
            "day": one["published_at"][:10], "order": one["published_at"],
            "link": one["html_url"], "large": number.endswith(".0"),
            "picture": PICTURES.get(identity), **notes, "bare": not any(notes.values()),
        }


def added():
    """The plugins, each on the day it came to the list."""
    folder = os.environ.get("PLUGINS")
    for plugin in listed.read_list(Path(folder)) if folder and folder != "demo" else []:
        yield {
            "kind": "plugins", "id": f"plugin-{plugin['id']}", "name": plugin["name"], "day": plugin["added"], "order": plugin["added"],
            "link": f"/plugins/{plugin['id']}/", "says": plugin["description"],
            "icon": f"/plugins/{plugin['id']}/{plugin['icon']}" if plugin["icon"] else "",
        }


def values(picture):
    """What the page is filled with. `picture` makes the picture of a name."""
    blank = {"number": "", "large": False, "new": [], "fixed": [], "developers": [], "bare": False, "says": "", "icon": ""}
    entries = []
    for one in [*released("terminal"), *released("android"), *added()]:
        shown = picture(one["picture"]) if one.get("picture") else ""
        entries.append({**blank, **one, "picture": shown, one["kind"]: True, **{f"is_{kind}": kind == one["kind"] for kind in ("terminal", "android", "plugins")},
                        "has_fixed": bool(one.get("fixed")), "has_new": bool(one.get("new")), "has_developers": bool(one.get("developers"))})
    entries.sort(key=lambda one: one["order"], reverse=True)
    days = []
    for day, those in groupby(entries, key=lambda one: one["day"]):
        when = date.fromisoformat(day)
        days.append({"day": day, "said": f"{when:%B} {when.day}", "year": when.year, "entries": list(those)})
    return {"days": days, "newest": days[0]["day"] if days else None}


def online():
    """As pages.yml asks GitHub for it, to see whether the site is behind."""
    return "".join(f"{one['tag_name']} {one['updated_at']}\n" for name in REPOSITORIES.values() for one in answered(name))
