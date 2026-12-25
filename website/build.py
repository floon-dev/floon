#!/usr/bin/env python3
"""Builds the website's pages: each page in src/pages is put into
src/layout.html and written next to this file. There is one page today,
index.html; a second one, say docs.html, would be served by floon.dev as
/docs. `mise run website` runs this before the CSS is built; dev.py runs it
on every change.

A page starts with a comment that holds its title and description, one
`key: value` per line. In a page and in the layout:

    {{part name}}            src/parts/name.html, put in as it is;
    {{part name|a|b}}        with $1, $2 in it replaced by a, b
    {{img name | classes }}  the picture img/name.webp, with its size and
                             its description from src/images.json;
                             a third field `eager` loads it at once. The
                             spaces are needed: Tailwind reads the classes
                             here, and takes a }} for part of the last one
"""

import html
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
SRC = ROOT / "src"
SITE = "https://floon.dev/"


def sources():
    """Every file a page is built from, for dev.py to watch."""
    return [SRC / "layout.html", SRC / "images.json", *(file for folder in ("pages", "parts") for file in sorted((SRC / folder).glob("*.html")))]


def picture(images, name, classes="", loading="lazy"):
    if name not in images:
        sys.exit(f"build.py: no picture {name!r} in src/images.json")
    image = images[name]
    file = image.get("file", f"{name}.webp")
    if not (ROOT / "img" / file).is_file():
        sys.exit(f"build.py: img/{file} is missing")
    how = 'fetchpriority="high"' if loading == "eager" else 'loading="lazy" decoding="async"'
    return f'<img class="{classes}" src="img/{file}" width="{image["width"]}" height="{image["height"]}" alt="{html.escape(image["alt"])}" {how}>'


def expand(text, images, seen=()):
    def part(match):
        name, *given = match.group(1).split("|")
        if name in seen:
            sys.exit(f"build.py: part {name!r} includes itself")
        text = (SRC / "parts" / f"{name}.html").read_text().rstrip("\n")
        for number, value in enumerate(given, 1):
            text = text.replace(f"${number}", value)
        return expand(text, images, (*seen, name))

    text = re.sub(r"\{\{part ([\w.-]+(?:\|[^}]*)?)\}\}", part, text)
    return re.sub(r"\{\{img ([\w-]+)(?: \| ([^|}]*?))?(?: \| (\w+))? \}\}", lambda m: picture(images, m.group(1), m.group(2) or "", m.group(3) or "lazy"), text)


def page(file, layout, images):
    text = file.read_text()
    head = re.match(r"<!--\n(.*?)\n-->\n", text, re.S)
    if not head:
        sys.exit(f"build.py: {file.name} does not start with its title and description")
    facts = dict(line.split(": ", 1) for line in head.group(1).splitlines())
    name = file.stem
    out = layout.replace("{{content}}", text[head.end():].rstrip("\n"))
    out = expand(out, images)
    # Only the start page says what floon is, for search engines.
    out = re.sub(r"\{\{home\}\}(.*?)\{\{/home\}\}\n?", r"\1\n" if name == "index" else "", out, flags=re.S)
    values = {
        "title": html.escape(facts["title"]),
        "description": html.escape(facts["description"]),
        "url": SITE + ("" if name == "index" else name),
    }
    for key, value in values.items():
        out = out.replace("{{" + key + "}}", value)
    left = re.search(r"\{\{[^}]*\}\}", out)
    if left:
        sys.exit(f"build.py: {file.name}: {left.group(0)} was not filled in")
    return out


def build():
    layout = (SRC / "layout.html").read_text()
    images = json.loads((SRC / "images.json").read_text())
    names = []
    for file in sorted((SRC / "pages").glob("*.html")):
        (ROOT / file.name).write_text(page(file, layout, images))
        names.append(file.name)
    return names


if __name__ == "__main__":
    print("built " + ", ".join(build()))
