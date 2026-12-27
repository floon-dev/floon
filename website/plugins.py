"""The plugins of the public list, for the website's pages about them.

The list is a folder with `plugins/<id>.json` (github.com/floon-dev/plugins).
A file there says what a plugin is and asks for; its icon, pictures, README
and what it adds are read from its repository, at the commit that is listed.
None of it was written by us, so nothing of it may run on floon.dev or load
something from elsewhere: icons are read shape by shape, pictures are drawn
again, and the README is text with a few marks.

What was fetched is kept in .cache/plugins, by commit, and so is fetched once.
"""

import datetime
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path
from urllib.parse import urljoin, urlsplit
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parent
CACHE = ROOT / ".cache" / "plugins"
CRATES = ROOT.parent / "crates"
# Raised when what is kept of a plugin changes.
KEPT = 2

OURS = "https://github.com/floon-dev/"
MOST_IMAGES = 8
MOST_BYTES = 5 * 1024 * 1024
# The widest a picture is shown, twice as fine.
IMAGE_WIDTH = 1600
# What links to a plugin's page show, and its size there.
LINK_IMAGE = "og-image.png"
LINK_SIZE = (1200, 630)


class Folder:
    """The files of a plugin in a folder, as demo.py makes them."""

    def __init__(self, path):
        self.path = path

    def read(self, name):
        file = self.path / name
        return file.read_bytes() if file.is_file() else None


class Commit:
    """The files of a plugin in a commit of its repository. They are read
    out of git and never written as files, so no hook runs and no link
    leads anywhere."""

    def __init__(self, repository, commit, into):
        self.commit, self.into = commit, into
        self.git("init", "--quiet", "--bare")
        self.git("fetch", "--quiet", "--depth=1", "--no-tags", repository, commit)

    def git(self, *command):
        quiet = {
            "PATH": os.environ["PATH"],
            "HOME": str(self.into),
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_TERMINAL_PROMPT": "0",
            "GIT_ALLOW_PROTOCOL": "https",
        }
        ran = subprocess.run(["git", *command], cwd=self.into, env=quiet, capture_output=True, timeout=120)
        if ran.returncode:
            raise OSError(ran.stderr.decode(errors="replace").strip() or "git failed")
        return ran.stdout

    def read(self, name):
        name = re.sub(r"^(\./)+", "", str(name))
        entry = self.git("ls-tree", "-l", self.commit, "--", f":(literal){name}").split()
        # Mode, kind, hash, size: a plain file, not a link.
        if len(entry) < 4 or entry[0] not in (b"100644", b"100755") or int(entry[3]) > MOST_BYTES:
            return None
        return self.git("cat-file", "blob", entry[2].decode())


# --- What strangers wrote, made safe ---------------------------------------

SVG = "http://www.w3.org/2000/svg"
SHAPES = set("svg g defs title path rect circle ellipse line polyline polygon linearGradient radialGradient stop clipPath mask".split())
LOOKS = set(
    "viewBox width height x y x1 y1 x2 y2 cx cy r rx ry fx fy d points transform offset id fill stroke color opacity "
    "fill-opacity fill-rule clip-rule clip-path mask stroke-width stroke-linecap stroke-linejoin stroke-miterlimit "
    "stroke-dasharray stroke-dashoffset stroke-opacity stop-color stop-opacity gradientUnits gradientTransform "
    "spreadMethod clipPathUnits maskUnits preserveAspectRatio".split()
)


def safe_svg(data):
    """The drawing in `data` with shapes and their looks alone; None if it
    is no drawing. A file with a script would run it for who opens it."""
    if b"<!DOCTYPE" in data or b"<!ENTITY" in data:
        return None
    try:
        root = ElementTree.fromstring(data)
    except ElementTree.ParseError:
        return None
    if root.tag != f"{{{SVG}}}svg":
        return None

    def clean(element):
        # `style="fill: red"` says the same as `fill="red"`.
        for rule in element.attrib.pop("style", "").split(";"):
            key, _, value = rule.partition(":")
            element.attrib.setdefault(key.strip(), value.strip())
        for key, value in list(element.attrib.items()):
            leads_away = "url(" in value and not re.fullmatch(r"url\(#[\w-]+\)", value)
            if key not in LOOKS or leads_away:
                del element.attrib[key]
        for child in list(element):
            if isinstance(child.tag, str) and child.tag.removeprefix(f"{{{SVG}}}") in SHAPES:
                clean(child)
            else:
                element.remove(child)

    clean(root)
    if "viewBox" not in root.attrib:
        size = [re.match(r"[\d.]+", root.get(side, "")) for side in ("width", "height")]
        if not all(size):
            return None
        root.set("viewBox", f"0 0 {size[0][0]} {size[1][0]}")
    root.attrib.pop("width", None)
    root.attrib.pop("height", None)
    ElementTree.register_namespace("", SVG)
    return ElementTree.tostring(root)


def opened(data):
    """The picture in `data`; None if it is none."""
    from PIL import Image

    Image.MAX_IMAGE_PIXELS = 40_000_000
    try:
        with Image.open(io.BytesIO(data), formats=("PNG", "JPEG", "WEBP", "GIF")) as image:
            image.load()
            return image.convert("RGBA" if "A" in image.getbands() or "transparency" in image.info else "RGB")
    except (OSError, ValueError, SyntaxError, Image.DecompressionBombError, Image.DecompressionBombWarning):
        return None


def picture_for_links(data):
    """The picture in `data` as links show it: a JPEG, which every chat and
    network knows, unlike WebP. One of another shape loses its right and
    its lower edge. None if it is none."""
    from PIL import Image, ImageOps

    image = opened(data)
    if image is None:
        return None
    whole = Image.new("RGB", image.size, "white")
    whole.paste(image, mask=image.getchannel("A") if image.mode == "RGBA" else None)
    out = io.BytesIO()
    fitted = ImageOps.fit(whole, LINK_SIZE, Image.LANCZOS, centering=(0, 0))
    fitted.save(out, "JPEG", quality=88, optimize=True, progressive=True, subsampling=0)
    return out.getvalue()


def safe_picture(data, width):
    """The picture in `data` drawn again as WebP, at most `width` wide, and
    its size; None if it is none."""
    from PIL import Image

    image = opened(data)
    if image is None:
        return None
    if image.width > width:
        image = image.resize((width, max(1, round(image.height * width / image.width))), Image.LANCZOS)
    out = io.BytesIO()
    image.save(out, "WEBP", quality=84, method=6)
    return out.getvalue(), image.size


def safe_text(markdown, base):
    """A README as HTML. HTML in it is left out, pictures too, which would
    load from elsewhere; its links are followed at who wrote it."""
    from markdown_it import MarkdownIt

    read = MarkdownIt("commonmark", {"html": True}).enable(["table", "strikethrough"])
    tokens = read.parse(markdown)
    # The page has the name already.
    first = next((at for at, token in enumerate(tokens) if token.type != "html_block"), None)
    if first is not None and tokens[first].type == "heading_open" and tokens[first].tag == "h1":
        del tokens[first:first + 3]
    kept = []
    for token in tokens:
        if token.type == "html_block":
            continue
        if token.type in ("heading_open", "heading_close"):
            token.tag = f"h{max(2, int(token.tag[1]))}"
        if token.type == "inline":
            inside, open_links = [], []
            for child in token.children:
                if child.type in ("image", "html_inline"):
                    continue
                if child.type == "link_open":
                    href = urljoin(base, child.attrs.get("href", ""))
                    open_links.append(urlsplit(href).scheme in ("https", "http"))
                    if not open_links[-1]:
                        continue
                    child.attrs = {"href": href, "rel": "nofollow ugc noopener"}
                if child.type == "link_close" and not open_links.pop():
                    continue
                inside.append(child)
            token.children = inside
        kept.append(token)
    text = read.renderer.render(kept, read.options, {})
    # Links and paragraphs that held nothing but a badge.
    text = re.sub(r"<a [^>]*>\s*</a>", "", text)
    return re.sub(r"<p>\s*</p>\n?", "", text)


# --- What floon says of a plugin -------------------------------------------


def words_of_rights():
    """What each right lets a plugin do, and which of them reach beyond any
    limit: as floon says it, read from where it does."""
    text = (CRATES / "protocol/src/rights.rs").read_text()
    said = re.search(r"pub const fn for_people\(self\).*?\n    \}\n", text, re.S)
    full = re.search(r"const REACH_OUT.*?\];", (CRATES / "plugins/src/access.rs").read_text(), re.S)
    name = lambda right: re.sub(r"Read$", ".read", right).lower()
    words = {name(right): line for right, line in re.findall(r'Self::(\w+) => "([^"]+)"', said[0] if said else "")}
    reach = {name(right) for right in re.findall(r"Right::(\w+)", full[0] if full else "")}
    if not words or not reach:
        sys.exit("plugins.py: what rights are called is not where it was in crates/protocol or crates/plugins")
    return words, reach


def said_access(access, words, reach):
    """What a plugin may do, a line for each, as PluginAccess::for_people
    has it, each with the kind of thing it is; and whether that is all the
    user may."""
    rights = access.get("rights", [])
    lines = [("floon", words.get(right, right)) for right in rights if not (right.endswith(".read") and right[:-5] in rights)]
    for host in access.get("accounts", []):
        lines.append(("account", f"Read {host} with your sign-in, and ask you before changing something there"))
    full = bool(access.get("unlimited") or access.get("write") or set(rights) & reach or {"~", "/"} & set(access.get("read", [])))
    if access.get("unlimited"):
        lines.append(("all", "Run any program, with all your files and the internet"))
        return lines, full
    hosts = access.get("net", [])
    if hosts:
        lines.append(("net", "Reach " + ("any website" if "*" in hosts else ", ".join(hosts))))
    if access.get("read_projects"):
        lines.append(("files", "Read the files of your projects"))
    lines += [("files", f"Read {path}") for path in access.get("read", [])]
    lines += [("files", f"Read and change {path}") for path in access.get("write", [])]
    return lines, full


def said_adds(manifest):
    """What a plugin's manifest names, for people."""
    adds = []
    for view in manifest.get("views", []):
        adds.append(("page" if view.get("place") == "tab" else "panel", str(view.get("title", ""))))
    adds += [("command", str(command.get("title", ""))) for command in manifest.get("commands", [])]
    return [(kind, title.rstrip("….")) for kind, title in adds if title]


# --- Reading them ----------------------------------------------------------


def collect(files, entry, into):
    """Writes what a page shows of the plugin whose `files` these are into
    the folder `into`."""
    about = entry["about"]
    kept = {"icon": None, "images": [], "link_image": None, "readme": "", "adds": [], "settings": []}
    try:
        manifest = tomllib.loads((files.read("plugin.toml") or b"").decode())
        kept["adds"] = said_adds(manifest)
        kept["settings"] = [str(setting["title"]) for setting in manifest.get("settings", []) if setting.get("title")]
    except (tomllib.TOMLDecodeError, UnicodeDecodeError, AttributeError):
        pass
    icon = about.get("icon")
    data = files.read(icon) if icon else None
    if data and str(icon).lower().endswith(".svg"):
        if drawing := safe_svg(data):
            kept["icon"] = "icon.svg"
            (into / "icon.svg").write_bytes(drawing)
    elif data and (picture := safe_picture(data, 256)):
        kept["icon"] = "icon.webp"
        (into / "icon.webp").write_bytes(picture[0])
    for path in about.get("images", [])[:MOST_IMAGES]:
        data = files.read(path)
        if data and (picture := safe_picture(data, IMAGE_WIDTH)):
            name = f"{len(kept['images']) + 1}.webp"
            (into / name).write_bytes(picture[0])
            kept["images"].append({"file": name, "width": picture[1][0], "height": picture[1][1]})
    # Those listed before it was asked for show their first picture.
    for path in [LINK_IMAGE, *about.get("images", [])[:1]]:
        data = files.read(path)
        if data and (drawn := picture_for_links(data)):
            kept["link_image"] = {"file": "og.jpg", "own": path == LINK_IMAGE}
            (into / "og.jpg").write_bytes(drawn)
            break
    if readme := files.read("README.md"):
        repository = entry["repository"].removesuffix(".git").rstrip("/")
        kept["readme"] = safe_text(readme[:200_000].decode(errors="replace"), f"{repository}/blob/{entry['commit']}/")
    (into / "kept.json").write_text(json.dumps(kept))


def fetched(entry, files_of):
    """The folder with what a page shows of `entry`, fetched unless it is
    kept. One that cannot be fetched has a page all the same, of what the
    list says."""
    place = CACHE / f"{entry['id']}-{entry['commit']}-{KEPT}"
    if (place / "kept.json").is_file():
        return place
    work = CACHE / f".{entry['id']}"
    shutil.rmtree(work, ignore_errors=True)
    (work / "git").mkdir(parents=True)
    (work / "out").mkdir()
    try:
        collect(files_of(entry, work / "git"), entry, work / "out")
        shutil.rmtree(place, ignore_errors=True)
        (work / "out").rename(place)
        return place
    except (OSError, subprocess.TimeoutExpired) as why:
        print(f"plugins.py: {entry['id']} was not fetched: {why}", file=sys.stderr)
        return None
    finally:
        shutil.rmtree(work, ignore_errors=True)


def commit_of(folder):
    """The commit of the list in `folder`; empty where it is in no git."""
    said = subprocess.run(["git", "rev-parse", "HEAD"], cwd=folder, capture_output=True, text=True)
    return said.stdout.strip()


def dates(folder):
    """When each file of the list came to it and changed last, by git."""
    log = subprocess.run(
        ["git", "log", "--format=@%cs", "--name-only", "--", "plugins"], cwd=folder, capture_output=True, text=True
    )
    found, day = {}, None
    for line in log.stdout.splitlines():
        if line.startswith("@"):
            day = line[1:]
        elif line.endswith(".json"):
            changed, _ = found.get(Path(line).stem, (day, day))
            found[Path(line).stem] = (changed, day)
    return found


def read_list(folder, files_of=lambda entry, into: Commit(entry["repository"], entry["commit"], into)):
    """The plugins of the list in `folder`, the one that changed last first."""
    words, reach = words_of_rights()
    when = dates(folder)
    today = datetime.date.today().isoformat()
    plugins = []
    for file in sorted((folder / "plugins").glob("*.json")):
        try:
            entry = json.loads(file.read_text())
            identity, about = entry["id"], entry["about"]
            right = (
                identity == file.stem
                and re.fullmatch(r"[a-z0-9][a-z0-9-]*", identity)
                and re.fullmatch(r"[0-9a-f]{40}", entry["commit"])
                and entry["repository"].startswith("https://")
                and about["name"] and about["description"] and about["version"]
            )
        except (ValueError, KeyError, TypeError, AttributeError):
            right = False
        if not right:
            print(f"plugins.py: {file.name} is not right, and left out", file=sys.stderr)
            continue
        place = fetched(entry, files_of)
        kept = json.loads((place / "kept.json").read_text()) if place else {}
        lines, full = said_access(entry["access"], words, reach)
        repository = entry["repository"].removesuffix(".git").rstrip("/")
        updated, added = entry.get("demo_dates") or when.get(identity, (today, today))
        homepage = about.get("homepage") or ""
        plugins.append({
            "id": identity,
            "name": about["name"],
            "description": about["description"].rstrip("."),
            "version": about["version"],
            "author": about.get("author") or urlsplit(repository).path.strip("/").split("/")[0],
            "license": about.get("license") or "",
            "homepage": homepage if homepage.startswith(("https://", "http://")) and homepage.rstrip("/") != repository else "",
            "repository": repository,
            "commit": entry["commit"],
            "official": repository.startswith(OURS),
            "categories": about.get("categories") or ["other"],
            "access": lines,
            "full": full,
            "updated": updated,
            "added": added,
            "folder": place,
            "icon": kept.get("icon"),
            "images": kept.get("images", []),
            "link_image": kept.get("link_image"),
            "readme": kept.get("readme", ""),
            "adds": kept.get("adds", []),
            "settings": kept.get("settings", []),
        })
    plugins.sort(key=lambda plugin: plugin["name"].lower())
    plugins.sort(key=lambda plugin: plugin["updated"], reverse=True)
    return plugins
