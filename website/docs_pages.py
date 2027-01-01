#!/usr/bin/env python3
"""The website's docs, made from the guide in docs/guide: floon.dev/docs.

docs/guide/README.md names the pages, in groups and in order, each with what
it is about; the menu, the overview and the descriptions for search engines
come from there. A page is a Markdown file as GitHub shows it. Its pictures
are the website's own, so they are taken again with these. Written are

    docs/index.html          the overview
    docs/<name>.html         a page
    docs/<name>.md           the same for agents, its links made whole
    docs/search.json         what the search looks through

What a page says can be wrong in a few ways a program can tell: `problems`
finds links, pictures, shortcuts and commands that are not there. The build
stops at them, and so does CI, which runs this file.
"""

import html
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
GUIDE = ROOT.parent / "docs/guide"
SRC = ROOT / "src/docs"
OUT = ROOT / "docs"
SITE = "https://floon.dev"
GITHUB = "https://github.com/floon-dev/floon"
# Keys that floon takes where they are named, and are no shortcuts of its own.
PLAIN_KEYS = {"Shift", "Enter", "Esc", "Tab", "Space", "Del", "F2", "F4", "F5", "F7", "Shift+F7", "Ctrl+C"}


def sources():
    return [*sorted(GUIDE.glob("*.md")), *sorted(SRC.glob("*.html"))]


def without_code(text):
    return re.sub(r"```.*?```|`[^`\n]*`", "", text, flags=re.S)


def plain(text):
    """Markdown of one line as its words alone."""
    text = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = html.unescape(re.sub(r"<[^>]+>|[*`]|(?<!\w)_|_(?!\w)", "", text)).strip()
    return re.sub(r"(?<=\w)'", "’", text)


def slug(heading):
    """The anchor GitHub gives a heading, so that links work in both places."""
    return re.sub(r"[^\w\- ]", "", plain(heading).lower()).strip().replace(" ", "-")


def contents():
    """What README.md lists: groups of pages."""
    groups = []
    for line in (GUIDE / "README.md").read_text().splitlines():
        if line.startswith("## "):
            groups.append({"title": line[3:], "pages": []})
        elif match := re.fullmatch(r"- \[(.+?)\]\(([\w-]+)\.md\): (.+)", line):
            groups[-1]["pages"].append({"title": match[1], "name": match[2], "about": match[3]})
    return groups


def problems():
    """What is wrong in the guide, a line for each."""
    found = []
    pages = {file.stem: file.read_text() for file in sorted(GUIDE.glob("*.md"))}
    listed = [page["name"] for group in contents() for page in group["pages"]]
    found += [f"README.md does not list {name}.md" for name in pages if name not in (*listed, "README")]
    found += [f"README.md lists {name}.md, which is missing" for name in listed if name not in pages]
    anchors = {name: {slug(title) for title in re.findall(r"^#+ (.+)$", re.sub(r"```.*?```", "", text, flags=re.S), re.M)} for name, text in pages.items()}
    keys = PLAIN_KEYS | set(re.findall(r"<kbd>(.+?)</kbd>", pages.get("shortcuts", "")))
    commands = set(re.findall(r"^#+ (floon.*)$", pages.get("commands", ""), re.M))
    settings = {(section, key) for section, rows in re.findall(r"^## \[(\w+)\]$(.*?)(?=^## |\Z)", pages.get("settings", ""), re.M | re.S) for key in re.findall(r"^\| `(\w+)`", rows, re.M)}
    source = "".join(file.read_text() for file in sorted((GUIDE.parents[1] / "crates/tui/src").rglob("*.rs")))
    for name, text in pages.items():
        said = without_code(text)
        # Bold is what stands in floon, such as a button; or it opens a line
        # of a list, and ends like one.
        for label in re.findall(r"\*\*(.+?)\*\*", said):
            if label[-1] not in ".:," and f'"{label}' not in source:
                found.append(f"{name}.md: nothing in floon is called {label}")
        for block in re.findall(r"^```toml\n(.*?)^```", text, re.M | re.S):
            section = ""
            for line in block.splitlines():
                if header := re.match(r"\[(\w+)\]", line):
                    section = header[1]
                elif (key := re.match(r"(\w+) *=", line)) and (section, key[1]) not in settings:
                    found.append(f"{name}.md: floon has no setting {key[1]} in [{section}]")
        for picture, link in re.findall(r"(!?)\[[^\]]*\]\(([^)\s]+)", said):
            if re.match(r"https?:", link):
                continue
            file, _, anchor = link.partition("#")
            to = Path(file).stem if file else name
            if picture or not file.endswith(".md") and file:
                if not (GUIDE / file).is_file():
                    found.append(f"{name}.md: {link} is missing")
            elif to not in pages:
                found.append(f"{name}.md: there is no page {link}")
            elif anchor and anchor not in anchors[to]:
                found.append(f"{name}.md: {to}.md has no heading for #{anchor}")
        for key in re.findall(r"<kbd>(.+?)</kbd>", said):
            if key not in keys:
                found.append(f"{name}.md: floon has no shortcut {key}")
        for block in re.findall(r"^```sh\n(.*?)^```", text, re.M | re.S):
            for line in block.splitlines():
                words = line.split("#")[0].split()
                if name == "commands" or words[:1] != ["floon"] or len(words) == 1:
                    continue
                # One with commands below it needs one of these.
                group = any(known.startswith(f"floon {words[1]} ") for known in commands)
                if " ".join(words[:3 if group else 2]) not in commands:
                    found.append(f"{name}.md: floon has no command `{line.strip()}`")
    return found


# --- The pages -------------------------------------------------------------


def rendered(text, name, images):
    """A page's Markdown as HTML, and its headings below the title."""
    from markdown_it import MarkdownIt

    read = MarkdownIt("commonmark", {"html": True, "typographer": True, "quotes": "“”‘’"}).enable(["table", "smartquotes"])
    text = re.sub(r"<!--.*?-->\n*", "", text, flags=re.S)
    tokens = read.parse(text.split("\n", 1)[1])
    headings = []
    for at, token in enumerate(tokens):
        if token.type == "heading_open":
            title = tokens[at + 1].content
            token.attrs["id"] = slug(title)
            headings.append({"level": int(token.tag[1]), "title": plain(title), "id": slug(title)})
        for child in token.children or []:
            if child.type == "link_open":
                href = child.attrs["href"]
                if re.match(r"https?:", href):
                    child.attrs["href"] = href.removeprefix(SITE) if href.startswith(SITE) else href
                else:
                    child.attrs["href"] = re.sub(r"^([\w-]+)\.md", r"/docs/\1", href)
    body = read.renderer.render(tokens, read.options, {})
    # A heading is a link to itself.
    body = re.sub(r'<(h[23]) id="([^"]+)">(.*?)</\1>', r'<\1 id="\2"><a href="#\2">\3</a></\1>', body)

    def figure(match):
        file = Path(match["src"]).name
        facts = next((facts for key, facts in images.items() if facts.get("file", f"{key}.webp") == file), None)
        if not facts:
            sys.exit(f"docs_pages.py: {name}.md: {file} is not in src/images.json")
        caption = f"<figcaption>{match['title']}</figcaption>" if match["title"] else ""
        return f'<figure><span><img src="/img/{file}" width="{facts["width"]}" height="{facts["height"]}" alt="{match["alt"]}" loading="lazy" decoding="async"></span>{caption}</figure>'

    body = re.sub(r'<p><img src="(?P<src>[^"]+)" alt="(?P<alt>[^"]*)"(?: title="(?P<title>[^"]*)")? ?/?></p>', figure, body)
    # As GitHub shows them: a quote that begins with its kind.
    body = re.sub(r"<blockquote>\n<p>\[!(\w+)\]\n?", lambda m: f'<blockquote class="{m[1].lower()}">\n<p>', body)
    body = re.sub(r"<table>.*?</table>", lambda m: f'<div class="docs-table{" is-wide" if "<td>" in m[0] and m[0].split("</tr>")[0].count("<th>") > 2 else ""}">{m[0].replace("<thead>\n<tr>\n<th></th>\n<th></th>\n</tr>\n</thead>\n", "")}</div>', body, flags=re.S)
    return re.sub(r'<pre><code(?: class="language-(\w+)")?>(.*?)</code></pre>', block, body, flags=re.S), headings


def block(match):
    """Code, its comments dimmed, with a button that copies it without them."""
    kind, code = match[1] or "", match[2].rstrip("\n")
    shown = re.sub(r"(?m)(^|\s)(#[^\n]*)$", r"\1<i>\2</i>", code) if kind in ("sh", "toml") else code
    if kind == "toml":
        shown = re.sub(r"(?m)^(\[.+?\])$", r"<b>\1</b>", shown)
    copied = re.sub(r"(?m)\s+#[^\n]*$", "", code) if kind == "sh" else code
    return f'<div class="code"><div><pre><code>{shown}</code></pre></div><div><button type="button" class="copy" data-copy="{html.escape(html.unescape(copied))}"><span data-label>Copy</span></button></div></div>'


def for_agents(text):
    """The page with whole addresses, to be read on its own."""
    text = re.sub(r"<!--.*?-->\n*", "", text, flags=re.S)
    text = re.sub(r"</?kbd>", "", text)
    text = re.sub(r"\]\(\.\./\.\./website/img/", f"]({SITE}/img/", text)
    return re.sub(r"\]\(([\w-]+\.md)", rf"]({SITE}/docs/\1", text)


def sections(name, title, text):
    """The parts of a page, each under its heading, for the search."""
    text = re.sub(r"<!--.*?-->\n*", "", text, flags=re.S).split("\n", 1)[1]
    parts = re.split(r"(?m)^#{2,3} (.+)$", text)
    found = [(None, parts[0]), *zip(parts[1::2], parts[2::2])]
    for heading, body in found:
        lines = [re.sub(r"^\s*(?:[-*>|]|\d+\.)\s*|\[!\w+\]|^```\w*$|\s*\|\s*$", "", line) for line in body.splitlines() if not re.fullmatch(r"[|\s:-]*", line) and not line.startswith("![")]
        words = plain(" ".join(re.sub(r"\s*\|\s*", " · ", line) for line in lines))
        yield {"page": title, "url": f"/docs/{name}" + (f"#{slug(heading)}" if heading else ""), "heading": plain(heading) if heading else "", "text": re.sub(r"\s+", " ", words)}


def write(expand, framed, images):
    """Writes all pages. Gives their paths, and what llms.txt says of them."""
    from plugin_pages import fill

    if wrong := problems():
        sys.exit("docs_pages.py: the guide has mistakes:\n  " + "\n  ".join(wrong))
    OUT.mkdir(exist_ok=True)
    for old in OUT.iterdir():
        old.unlink()
    groups = contents()
    pages = [{**page, "group": group["title"]} for group in groups for page in group["pages"]]
    searched, listed = [], ["docs/"]

    def menu(here):
        link = lambda page: f'<a href="/docs/{page["name"]}"{" aria-current=\"page\"" if page["name"] == here else ""}>{html.escape(page["title"])}</a>'
        return "".join(f'<div><h2>{html.escape(group["title"])}</h2>{"".join(map(link, group["pages"]))}</div>' for group in groups)

    find = (SRC / "find.html").read_text()
    template, overview = (expand((SRC / f"{name}.html").read_text().replace("{{docs find}}", find)) for name in ("page", "overview"))
    for at, page in enumerate(pages):
        name, text = page["name"], (GUIDE / f"{page['name']}.md").read_text()
        body, headings = rendered(text, name, images)
        before, after = pages[at - 1] if at else None, pages[at + 1] if at + 1 < len(pages) else None
        # Lists to look things up in are long: their smaller headings stay out.
        contents_of = [heading for heading in headings if heading["level"] == 2 or (heading["level"] == 3 and len(headings) < 14)]
        values = {
            "menu": menu(name),
            "title": page["title"],
            "about": plain(page["about"]),
            "group": page["group"],
            "name": name,
            "body": body,
            "on_page": "".join(f'<a class="level-{heading["level"]}" href="#{heading["id"]}">{html.escape(heading["title"])}</a>' for heading in contents_of),
            "edit": f"{GITHUB}/blob/main/docs/guide/{name}.md",
            "before": before,
            "before_url": before and f"/docs/{before['name']}",
            "before_title": before and before["title"],
            "after": after,
            "after_url": after and f"/docs/{after['name']}",
            "after_title": after and after["title"],
        }
        facts = {"title": f"{page['title']} · floon docs", "description": plain(page["about"]), "path": f"docs/{name}", "on": "docs", "head": f'<link rel="alternate" type="text/markdown" href="/docs/{name}.md">\n'}
        (OUT / f"{name}.html").write_text(framed(fill(template, values), facts))
        (OUT / f"{name}.md").write_text(for_agents(text))
        searched += sections(name, page["title"], text)
        listed.append(f"docs/{name}")
        # The last one: the first ones are of floon as a whole.
        # Its width goes along, so that the text in all cards has one size.
        page["picture"] = re.sub(r'<img (.*?width="(\d+)")', r'<img style="--of:\2" \1', (re.findall(r"<img [^>]*>", body) or [""])[-1])

    guides, *others = groups
    cards = [{"url": f"/docs/{page['name']}", "title": page["title"], "about": plain(page["about"]), "picture": page["picture"]} for page in pages if page["group"] == guides["title"]]
    rows = [{"url": f"/docs/{page['name']}", "title": page["title"], "about": plain(page["about"])} for page in pages if page["group"] != guides["title"]]
    overview = fill(overview, {"cards": cards, "rows": rows})
    facts = {"title": "floon docs: get to know floon", "description": "Short guides to floon, the terminal workspace for coding agents: install it, arrange your projects and work with your agents. With all shortcuts, settings and commands.", "shared": "Short guides to floon, and all its shortcuts, settings and commands.", "path": "docs/", "on": "docs"}
    (OUT / "index.html").write_text(framed(overview, facts))
    (OUT / "search.json").write_text(json.dumps(searched, ensure_ascii=False, separators=(",", ":")))
    named = "\n".join(f"- [{page['title']}]({SITE}/docs/{page['name']}.md): {page['about']}" for page in pages)
    return [(path, None) for path in listed], named


if __name__ == "__main__":
    if wrong := problems():
        sys.exit("\n".join(wrong))
    print("The guide names only what is there.")
