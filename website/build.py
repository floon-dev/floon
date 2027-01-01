#!/usr/bin/env python3
"""Builds the website's pages: each page in src/pages is put into
src/layout.html and written next to this file: docs.html, say, is served by
floon.dev as /docs. `mise run website` runs this before the CSS is built;
dev.py runs it on every change.

sitemap.xml lists all pages but those search engines are to leave out, and
llms.txt, for AI tools, is src/llms.txt with the first plugins named.

The pages about plugins are made too, one for each plugin of the public
list and those that list them: see plugin_pages.py. PLUGINS names the
folder of the list; without it there are no plugins, and with `demo` those
that demo.py invents.

A page starts with a comment that holds its title and description, one
`key: value` per line. In a page and in the layout:

    {{part name}}            src/parts/name.html, put in as it is;
    {{part name|a|b}}        with $1, $2 in it replaced by a, b
    {{img name | classes }}  the picture img/name.webp, with its size and
                             its description from src/images.json;
                             a third field `eager` loads it at once. The
                             spaces are needed: Tailwind reads the classes
                             here, and takes a }} for part of the last one
    {{version}}              floon's version; in a page only

The docs are made of the guide in docs/guide: see docs_pages.py.

The changelog is filled as plugin_pages.py fills its templates, with what
releases.py knows.
"""

import fcntl
import html
import json
import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
SRC = ROOT / "src"
SITE = "https://floon.dev/"
PICTURE = "/img/og.jpg"
PICTURE_SIZE = (2400, 1260)
PICTURE_ALT = "The floon logo and the words: The terminal workspace for coding agents. Beside them, floon in a terminal window and its app on a phone."
DEMO = os.environ.get("PLUGINS") == "demo"
# Nobody takes what is invented for real, a search engine neither.
SAYS_DEMO = '<p class="fixed bottom-4 left-4 z-[70] rounded-full bg-ink px-4 py-2 text-[14px] font-medium text-white shadow-lg">Sample plugins, not real ones</p>'


def sources():
    """Every file a page is built from, for dev.py to watch."""
    import docs_pages

    return [*docs_pages.sources(), SRC / "layout.html", SRC / "images.json", SRC / "llms.txt", *(file for folder in ("pages", "parts", "plugins") for file in sorted((SRC / folder).glob("*.html")))]


def picture(images, name, classes="", loading="lazy"):
    if name not in images:
        sys.exit(f"build.py: no picture {name!r} in src/images.json")
    image = images[name]
    file = image.get("file", f"{name}.webp")
    if not (ROOT / "img" / file).is_file():
        sys.exit(f"build.py: img/{file} is missing")
    how = 'fetchpriority="high"' if loading == "eager" else 'loading="lazy" decoding="async"'
    return f'<img class="{classes}" src="/img/{file}" width="{image["width"]}" height="{image["height"]}" alt="{html.escape(image["alt"])}" {how}>'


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


def framed(content, layout, images, facts):
    """`content`, which is finished, in the layout. `facts` has its title, description and path,
    and may have a shorter description for links to it (`shared`: a phone shows
    about 125 characters), a picture for links to it with its size, `index`, which says
    whether search engines are to list it, lines for its head (`head`) and
    the menu's entry it is under (`on`)."""
    path = facts["path"]
    out = expand(layout, images)
    # Only the start page says what floon is, for search engines.
    out = re.sub(r"\{\{home\}\}(.*?)\{\{/home\}\}\n?", r"\1\n" if path == "" else "", out, flags=re.S)
    values = {
        "content": content.rstrip("\n"),
        "title": html.escape(facts["title"]),
        "description": html.escape(facts["description"]),
        "shared": html.escape(facts.get("shared", facts["description"])),
        "url": SITE + path,
        "image": SITE.rstrip("/") + facts.get("image", PICTURE),
        "image_width": (size := facts.get("image_size", PICTURE_SIZE))[0],
        "image_height": size[1],
        "image_alt": html.escape(facts.get("image_alt", PICTURE_ALT)),
        "head": ('<meta name="robots" content="noindex">\n' if DEMO or not facts.get("index", True) else "") + facts.get("head", ""),
        "demo": SAYS_DEMO + "\n" if DEMO and facts.get("on") == "plugins" else "",
        "on changelog": ' aria-current="page"' if facts.get("on") == "changelog" else "",
        "on docs": ' aria-current="page"' if facts.get("on") == "docs" else "",
        "on download": ' aria-current="page"' if facts.get("on") == "download" else "",
        "on plugins": ' aria-current="page"' if facts.get("on") == "plugins" else "",
        "on privacy": ' aria-current="page"' if facts.get("on") == "privacy" else "",
    }

    def value(match):
        if match[1] not in values:
            sys.exit(f"build.py: /{path}: {match[0]} was not filled in")
        return str(values[match[1]])

    # In one go: what a plugin says of itself is not read for more of these.
    return re.sub(r"\{\{([^}]*)\}\}", value, out)


def version():
    """floon's version, as its installer names it."""
    return re.search(r'^version = "([^"]+)"', (ROOT.parent / "Cargo.toml").read_text(), re.M)[1]


def page(file, layout, images, filled=None):
    text = file.read_text()
    head = re.match(r"<!--\n(.*?)\n-->\n", text, re.S)
    if not head:
        sys.exit(f"build.py: {file.name} does not start with its title and description")
    facts = dict(line.split(": ", 1) for line in head.group(1).splitlines())
    content = expand(text[head.end():], images).replace("{{version}}", version())
    if filled:
        from plugin_pages import fill

        content = fill(content, filled)
    left = re.search(r"\{\{[^}]*\}\}", content)
    if left:
        sys.exit(f"build.py: {file.name}: {left[0]} was not filled in")
    return framed(content, layout, images, {**facts, "path": "" if file.stem == "index" else file.stem})


def sitemap(pages):
    """The addresses for search engines, each with the day it changed last."""
    entry = lambda path, day: f"  <url><loc>{SITE}{path}</loc>{f'<lastmod>{day}</lastmod>' if day else ''}</url>\n"
    urls = "".join(entry(path, day) for path, day in pages)
    return f'<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n{urls}</urlset>\n'


def build():
    # One at a time: dev.py builds too, once for each open page.
    (ROOT / ".cache").mkdir(exist_ok=True)
    with open(ROOT / ".cache/building", "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        return build_all()


def build_all():
    import docs_pages
    import plugin_pages
    import releases

    layout = (SRC / "layout.html").read_text()
    images = json.loads((SRC / "images.json").read_text())
    known = []
    for file in sorted((SRC / "pages").glob("*.html")):
        filled = releases.values(lambda name: picture(images, name, "block h-auto max-w-full")) if file.stem == "changelog" else None
        (ROOT / file.name).write_text(page(file, layout, images, filled))
        known.append(("" if file.stem == "index" else file.stem, filled and filled["newest"]))
    (ROOT / "releases.txt").write_text(releases.online())
    listed, named = plugin_pages.write(lambda text: expand(text, images), lambda content, facts: framed(content, layout, images, facts))
    known += listed
    listed, guide = docs_pages.write(lambda text: expand(text, images), lambda content, facts: framed(content, layout, images, facts), images)
    known += listed
    (ROOT / "llms.txt").write_text((SRC / "llms.txt").read_text().replace("{{plugins}}", named).replace("{{docs}}", guide))
    (ROOT / "sitemap.xml").write_text(sitemap(known))
    return known


if __name__ == "__main__":
    print(f"built {len(build())} pages")
