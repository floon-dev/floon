"""The pages about plugins: /plugins/ with all of them, a page for each at
/plugins/<id>/, one for each category, and what the search reads. Made
ahead, when the website is built, so that each is a file that is there at
once; pages.yml builds it again when the list changes.

The templates are in src/plugins. In them:

    [[name]]                  a value, as text
    [[!name]]                 a value that is HTML already
    [[?name]] … [[/name]]     only where the value is something
    [[*name]] … [[/name]]     for each of a list, with its values

The page's script fills the same card for what a search finds, and knows the
first and the third."""

import html
import json
import os
import re
import shutil
from datetime import date
from pathlib import Path

import plugins as listed

ROOT = Path(__file__).resolve().parent
TEMPLATES = ROOT / "src" / "plugins"
OUT = ROOT / "plugins"
SITE = "https://floon.dev"
PER_PAGE = 12
# As many are named in llms.txt.
MOST_IN_LLMS = 50
# The most a picture is wider than high to be one from close by, as `floon
# plugin check` has it too.
CLOSE = 1.2
# Fewer need no search.
SEARCHED_FROM = 5

# By id as in a manifest: its name, and what its page says.
CATEGORIES = {
    "agents": ("Agents", "Plugins that work with your coding agents: hand them tasks, check their work, see what they use."),
    "git": ("Git", "Plugins for git and what is around it: pull requests, checks, branches and commits."),
    "notifications": ("Notifications", "Plugins that tell you when an agent needs you or is done, wherever you are."),
    "productivity": ("Productivity", "Plugins for what is to be done, and for getting it done."),
    "services": ("Services", "Plugins that bring the services you use into floon."),
    "testing": ("Testing", "Plugins that run your tests, and do something with what fails."),
    "databases": ("Databases", "Plugins for what is in your databases, and how they do."),
    "files": ("Files", "Plugins that look through a project's files, so that you need not."),
    "games": ("Games", "Games to play in floon while your agents work."),
    "appearance": ("Appearance", "Plugins for how things look, in floon and around it."),
    "other": ("Other", "Plugins that fit nowhere else."),
}
# The light behind a plugin, out of the same day. They take turns in the order
# the plugins came to the list, so each keeps its own and a row is not all alike.
SKIES = ("sky-noon", "sky-dusk", "sky-mist", "sky-rose", "sky-amber", "sky-morning")

ADDS = {
    "panel": ("A panel", "Beside Files, Git and Database"),
    "page": ("A page", "In a tab of its own"),
    "command": ("A command", "In menus and with Alt+X"),
}

TOKEN = re.compile(r"\[\[([?*])(\w+)\]\](.*?)\[\[/\2\]\]|\[\[(!?)(\w+)\]\]", re.S)


def fill(text, values):
    """`text` with its `values`. What is put in is not read again."""

    def one(match):
        kind, block, inner, raw, name = match.groups()
        if kind == "?":
            return fill(inner, values) if values[block] else ""
        if kind == "*":
            return "".join(fill(inner, {**values, **item}) for item in values[block])
        value = str(values[name])
        return value if raw else html.escape(value)

    return TOKEN.sub(one, text)


def closer(plugin):
    """Its picture for phones: the first one that is about as high as wide or
    higher, as one of its panel from close by is. A whole window is too wide
    to read there."""
    close = (image for image in plugin["images"] if image["width"] <= CLOSE * image["height"])
    return next((image["file"] for image in close), "")


def for_card(plugin):
    """What a card shows of `plugin`, and the search has."""
    name, _ = CATEGORIES.get(plugin["categories"][0], CATEGORIES["other"])
    return {
        "id": plugin["id"],
        "name": plugin["name"],
        "description": plugin["description"],
        "author": plugin["author"],
        "category": name,
        "sky": plugin["sky"],
        "official": plugin["official"],
        "icon": f"/plugins/{plugin['id']}/{plugin['icon']}" if plugin["icon"] else "",
        "letter": "" if plugin["icon"] else plugin["name"][0].upper(),
    }


def for_search(plugin):
    card = for_card(plugin)
    card["categories"] = [CATEGORIES.get(one, CATEGORIES["other"])[0] for one in plugin["categories"]]
    card["access"] = plugin["access"]
    card["full"] = plugin["full"]
    return card


def pager(page, pages, path):
    """The links between the pages of a list: the first, the last and those
    around the one that shows."""
    at = lambda number: path if number == 1 else f"{path}page/{number}/"
    shown, before = [], 0
    for number in sorted({1, pages, page - 1, page, page + 1} & set(range(1, pages + 1))):
        shown.append({"gap": number - before > 1, "number": number, "href": at(number), "here": number == page, "link": number != page})
        before = number
    return {
        "pages": pages > 1,
        "numbers": shown,
        "back": at(page - 1) if page > 1 else "",
        "on": at(page + 1) if page < pages else "",
    }


def data(value):
    """`value` for search engines. No text in it can end the script."""
    text = json.dumps(value, ensure_ascii=False).replace("<", "\\u003c")
    return f'<script type="application/ld+json">{text}</script>\n'


def trail(*steps):
    """The way to a page, for search engines."""
    return {
        "@context": "https://schema.org",
        "@type": "BreadcrumbList",
        "itemListElement": [
            {"@type": "ListItem", "position": at, "name": name, "item": SITE + path} for at, (name, path) in enumerate(steps, 1)
        ],
    }


def for_results(plugin):
    """What a search result says below the title: the plugin's own sentence,
    and what floon is where there is room, as more than about 160 characters
    are cut off."""
    own = plugin["description"] + "."
    for more in (" A plugin for floon, the terminal workspace for coding agents.", " A plugin for floon."):
        if len(own + more) <= 160:
            return own + more
    return own


def for_llms(plugins):
    """The first of `plugins` as a section of llms.txt, and where the others
    are. Their words are their authors', so none may pass for a link or for
    ours."""
    if not plugins:
        return ""
    plain = lambda text: re.sub(r"[\[\]<>`]", "", " ".join(text.split()))
    lines = [f"- [{plain(plugin['name'])}]({SITE}/plugins/{plugin['id']}/): {plain(plugin['description'])}." for plugin in plugins[:MOST_IN_LLMS]]
    if more := len(plugins) - len(lines):
        lines.append(f"- And {more} more: [all plugins]({SITE}/plugins/), also [as JSON]({SITE}/plugins/all.json)")
    return "\n## Published plugins\n\nEach in its author's words, and added with `floon plugin add <id>`, the last part of its address.\n\n" + "\n".join(lines) + "\n"


def said_date(day):
    day = date.fromisoformat(day)
    return f"{day:%B} {day.day}, {day.year}"


def write(expand, framed):
    """Writes the pages and says which there are, each with the day it
    changed last, and what llms.txt says of the plugins. `expand` puts parts and pictures into a template, and
    `framed` a finished page into the layout."""
    wanted = os.environ.get("PLUGINS")
    if wanted == "demo":
        import demo

        if not demo.DEMO.is_dir():
            demo.make()
        folder = demo.DEMO
        plugins = listed.read_list(folder, lambda entry, _: listed.Folder(folder / "code" / entry["id"]))
        featured = json.loads((folder / "featured.json").read_text())
    else:
        plugins = listed.read_list(Path(wanted)) if wanted else []
        featured = json.loads((TEMPLATES / "featured.json").read_text())
    template = lambda name: (TEMPLATES / f"{name}.html").read_text()
    # A template may hold others of its kind.
    whole = lambda name: expand(re.sub(r"\{\{plugins (\w+)\}\}", lambda match: whole(match[1]), template(name)))
    known = []
    new = ROOT / ".plugins-new"
    shutil.rmtree(new, ignore_errors=True)
    new.mkdir()

    def put(path, text):
        file = new / path / "index.html"
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)

    for at, plugin in enumerate(sorted(plugins, key=lambda one: (one["added"], one["id"]))):
        plugin["sky"] = SKIES[at % len(SKIES)]
    by_id = {plugin["id"]: plugin for plugin in plugins}
    in_category = {
        key: found for key in CATEGORIES if (found := [plugin for plugin in plugins if key in plugin["categories"]])
    }
    newest = max((plugin["updated"] for plugin in plugins), default=None)

    # The lists.
    picked = [by_id[one] for one in featured if one in by_id and by_id[one]["images"]][:3]
    # As long as there are only a few, each is shown large, and none in a list.
    few = 0 < len(plugins) < SEARCHED_FROM
    all_large = few and all(plugin["images"] for plugin in plugins)
    if all_large:
        picked = plugins
    # A single one would look like an advertisement.
    shows_picked = len(picked) >= 2
    beside = [plugin for plugin in plugins if not shows_picked or plugin not in picked]
    # Two in a row are small ones.
    large = {1: 1, 2: 2, 3: 1, 4: 2}.get(len(picked), 0)
    hanging = ([by_id[one] for one in featured if one in by_id] + [plugin for plugin in plugins if plugin["id"] not in featured])
    hanging = [plugin for plugin in hanging if plugin["icon"]][:6]
    # Where each hangs. While there are only a few, they take the places of
    # the drawings one by one.
    places = range(6) if len(hanging) == 6 else (5, 1, 3, 4, 0, 2)
    hanging = dict(zip(places, hanging))
    listing = whole("list")
    # For the page's script, which fills it itself.
    blank = whole("card")

    def lists(key, found, path):
        pages = max(1, -(-len(found) // PER_PAGE))
        name, says = CATEGORIES.get(key, ("", ""))
        for page in range(1, pages + 1):
            first = key is None and page == 1
            starts = first and shows_picked
            here = path if page == 1 else f"{path}page/{page}/"
            title = f"{name} plugins" if key else "Plugins"
            chips = [{"name": "All", "href": "/plugins/", "count": len(plugins), "here": key is None, "away": key is not None}]
            chips += [
                {"name": CATEGORIES[one][0], "href": f"/plugins/category/{one}/", "count": len(those), "here": one == key, "away": one != key}
                for one, those in in_category.items()
            ]
            shown = found[(page - 1) * PER_PAGE:page * PER_PAGE]
            values = {
                "blank": blank,
                # The sheet's, before one is chosen.
                "id": "",
                "first": first,
                "inner": not first,
                "title": title,
                "says": says or "Have everything you work with right beside your agents.",
                "total": len(plugins),
                "listed": bool(plugins) and not (first and all_large),
                "none": not plugins,
                "searched": len(plugins) >= SEARCHED_FROM,
                "chips": chips,
                "chosen": len(in_category) > 1 and not few and not starts,
                "chosen_first": len(in_category) > 1 and not few and starts,
                "heading": f"Page {page} of {pages}" if page > 1 else (("More plugins" if starts else "All plugins") if key is None else f"{len(found)} {'plugin' if len(found) == 1 else 'plugins'}"),
                "cards": [{**for_card(plugin), "delay": at % 3 * 70} for at, plugin in enumerate(shown)],
                "featured": starts or (first and all_large),
                "all_large": all_large,
                "starting": "Available now" if all_large else "Good to start with",
                "picked": [
                    {**for_card(plugin), "picture": f"/plugins/{plugin['id']}/{plugin['images'][0]['file']}", "width": plugin["images"][0]["width"],
                     "closer": closer(plugin) and f"/plugins/{plugin['id']}/{closer(plugin)}",
                     "height": plugin["images"][0]["height"], "large": at < large, "small": at >= large}
                    for at, plugin in enumerate(picked if first else [])
                ],
                **{f"hangs{at}": at in hanging for at in range(6)},
                **{f"kind{at}": at not in hanging for at in range(6)},
                **{f"tile{at}": f"/plugins/{plugin['id']}/{plugin['icon']}" for at, plugin in hanging.items()},
                **{f"to{at}": plugin["id"] for at, plugin in hanging.items()},
                **{f"called{at}": plugin["name"] for at, plugin in hanging.items()},
                **pager(page, pages, path),
            }
            values = {**{f"{key}{at}": "" for key in ("tile", "to", "called") for at in range(6)}, **values}
            heads = {
                None: ("Plugins for floon · Make floon yours", "Have everything you work with right beside your coding agents. Find a plugin for floon, see what it may do, and add it with one command."),
            }.get(key, (f"{name} plugins for floon", f"{says} Each is added with one command, and does only what you allow."))
            more = f" · Page {page}" if page > 1 else ""
            before = (page - 1) * PER_PAGE + (len(picked) if key is None and shows_picked and page > 1 else 0)
            steps = [("floon", "/"), ("Plugins", "/plugins/")] + ([(name, path)] if key else [])
            items = {
                "@context": "https://schema.org",
                "@type": "ItemList",
                "itemListElement": [
                    {"@type": "ListItem", "position": before + at, "name": plugin["name"], "url": f"{SITE}/plugins/{plugin['id']}/"}
                    for at, plugin in enumerate((picked if starts else []) + shown, 1)
                ],
            }
            facts = {
                "shared": says or "Have everything you work with right beside your agents. Find a plugin, or let your agent build one.",
                "title": heads[0] + more, "description": heads[1], "path": here.strip("/") + "/", "on": "plugins",
                "head": data(trail(*steps)) + (data(items) if shown else ""),
                # A category of one or two says nothing its plugins do not.
                "index": key is None or len(found) > 2,
            }
            put(here.removeprefix("/plugins/"), framed(fill(listing, values), facts))
            if page == 1 and facts["index"]:
                known.append((facts["path"], max((plugin["updated"] for plugin in found), default=newest)))

    lists(None, beside, "/plugins/")
    for key, found in in_category.items():
        lists(key, found, f"/plugins/category/{key}/")

    # One for each.
    alone = whole("plugin")
    for plugin in plugins:
        card = for_card(plugin)
        path = f"/plugins/{plugin['id']}/"
        key = plugin["categories"][0] if plugin["categories"][0] in CATEGORIES else "other"
        close = [other for other in plugins if other is not plugin and set(other["categories"]) & set(plugin["categories"])]
        close.sort(key=lambda other: -len(set(other["categories"]) & set(plugin["categories"])))
        images = [{**image, "src": path + image["file"], "number": at, "close": image["file"] == closer(plugin), "called": f"{plugin['name']} in floon: {plugin['description']}" if at == 1 else f"{plugin['name']} in floon, picture {at}"} for at, image in enumerate(plugin["images"], 1)]
        values = {
            **card,
            "key": key,
            "version": plugin["version"],
            "license": plugin["license"],
            "homepage": plugin["homepage"],
            "repository": plugin["repository"],
            "host": plugin["repository"].split("/")[2],
            "commit": plugin["commit"][:7],
            "updated": said_date(plugin["updated"]),
            "updated_day": plugin["updated"],
            "full": plugin["full"],
            "access": [{"kind": kind, "line": line} for kind, line in plugin["access"]],
            "nothing": not plugin["access"],
            "adds": [{"kind": kind, "what": what, "title": title, "how": ADDS[kind][1]} for kind, title in plugin["adds"] if (what := ADDS[kind][0])],
            "added": bool(plugin["adds"] or plugin["settings"]),
            "settings": ", ".join(plugin["settings"]),
            "images": images if len(images) > 1 else [],
            "several": len(images) > 1,
            "only": len(images) == 1,
            **({"image": images[0]["src"], "image_width": images[0]["width"], "image_height": images[0]["height"], "image_called": images[0]["called"]} if images else {}),
            "readme": plugin["readme"],
            "bare": not plugin["readme"],
            "tags": [{"tag": CATEGORIES[one][0], "tag_key": one} for one in plugin["categories"] if one in CATEGORIES],
            "close": len(close) > 0,
            "cards": [{**for_card(other), "delay": at * 70} for at, other in enumerate(close[:3])],
        }
        software = {
            "@context": "https://schema.org",
            "@type": "SoftwareApplication",
            "name": plugin["name"],
            "description": plugin["description"],
            "url": SITE + path,
            "applicationCategory": "DeveloperApplication",
            "applicationSubCategory": "floon plugin",
            "operatingSystem": "Linux, macOS",
            "softwareVersion": plugin["version"],
            "softwareRequirements": "floon",
            "dateModified": plugin["updated"],
            "author": {"@type": "Person" if not plugin["official"] else "Organization", "name": plugin["author"]},
            "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
            **({"license": f"https://spdx.org/licenses/{plugin['license']}"} if re.fullmatch(r"[\w.+-]+", plugin["license"]) else {}),
            **({"image": SITE + images[0]["src"]} if images else {}),
        }
        facts = {
            # What is cut off in a result is what floon is.
            "title": f"{plugin['name']} plugin for floon · Terminal for coding agents",
            "description": for_results(plugin),
            # The title beside it says what floon is.
            "shared": plugin["description"] + ".",
            "path": path.strip("/") + "/", "on": "plugins",
            "head": data(trail(("floon", "/"), ("Plugins", "/plugins/"), (plugin["name"], path))) + data(software),
            **({"image": f"{path}{link['file']}", "image_size": listed.LINK_SIZE,
                "image_alt": f"{plugin['name']}, a plugin for floon: {plugin['description']}" if link["own"] else images[0]["called"]}
               if (link := plugin["link_image"]) else {}),
        }
        put(plugin["id"], framed(fill(alone, values), facts))
        known.append((facts["path"], plugin["updated"]))
        for name in [plugin["icon"], link and link["file"], *(image["file"] for image in plugin["images"])]:
            if name:
                shutil.copy(plugin["folder"] / name, new / plugin["id"] / name)

    # Which list this is, for pages.yml to tell when there is a newer one.
    (new / "list.txt").write_text(listed.commit_of(Path(wanted)) if wanted and wanted != "demo" else "")
    (new / "all.json").write_text(json.dumps([for_search(plugin) for plugin in plugins], ensure_ascii=False, separators=(",", ":")))
    shutil.rmtree(OUT, ignore_errors=True)
    new.rename(OUT)
    # Those to start with come first, then what changed last.
    first = [by_id[one] for one in featured if one in by_id]
    return known, for_llms(first + [plugin for plugin in plugins if plugin["id"] not in featured])
