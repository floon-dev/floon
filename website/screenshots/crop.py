#!/usr/bin/env python3
"""Cuts the website's pictures out of the captures in captures/ and writes
them to website/img, as WebP.

captures/ keeps the whole terminal of every capture worth keeping, at full
size, so that a picture can be cut differently later without taking it
again. shot.py writes PNG files to stage/raw; to keep one, save it here
as lossless WebP, which is a third of the size:

    crop.py --keep <name>   saves stage/raw/<name>.png as captures/<name>.webp

A cut is given in cells of the terminal, counted from 1 as shot.py's ruler
shows them: first column, first row, last column, last row. The captures
are drawn at twice the size, so a picture is shown at half its pixels.

The screenshots panel is the one picture that is put together: the
terminal the captures are taken in shows no images, so floon draws the
small pictures there in rough blocks. PASTE puts the screenshots
themselves (shots/*.png, see make-shots.py) where those are, as a terminal
that shows images does.

    crop.py            writes all pictures
    crop.py --sheet    also writes stage/raw/sheet.png, all of them on one
                       page, to check the cuts
"""
import os
import sys

from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
CAPTURES = os.path.join(HERE, "captures")
RAW = os.path.join(HERE, "stage", "raw")
OUT = os.path.join(HERE, "..", "img")

CELL_W, CELL_H = 16, 36

# name: (capture, first column, first row, last column, last row);
# None for the whole capture.
CUTS = {
    # Two agents work, one waits: the picture below the pitch.
    "hero": ("hero-14", None),

    # 01 Watch. Where a state shows: on the tab, in the projects panel, in
    # the terminal's header; the three states as the panel shows them; the
    # count in the top bar.
    "watch": ("hero-14", 1, 1, 62, 13),
    "state-working": ("hero-14", 5, 8, 31, 8),
    "state-needs-you": ("hero-14", 5, 5, 31, 5),
    "state-done": ("hero-14", 5, 11, 31, 11),

    # 02 Answer. Claude Code asks; the list of everyone who waits; a
    # screenshot pasted into the prompt with a click.
    "question": ("needs-you", 34, 20, 125, 44),
    "screenshots": ("shots-prompt", 4, 10, 107, 29),

    # 03 Review. A file's changes, the git panel and its commit box.
    "diff": ("diff-total", 40, 1, 129, 30),
    "git-panel": ("git-commit", 112, 2, 156, 13),
    "commit": ("git-commit", 112, 35, 156, 43),

    # 04 Resume. The new-tab picker with the saved sessions.
    "sessions": ("picker4", 38, 9, 123, 28),

    # 05 Workspace. Cards that show a part of a wider picture cut it off
    # themselves, so these are wider than what shows on a big screen.
    "colors": ("menu-color", 1, 2, 77, 16),
    "scheme-light": ("theme-light", 1, 2, 32, 5),
    "scheme-gruvbox": ("theme-gruvbox", 1, 2, 32, 5),
    "scheme-nord": ("theme-nord", 1, 2, 32, 5),
    # Three terminals in one tab, the side panels folded away.
    "splits": ("splits", None),
    "menu": ("menu-project", 5, 3, 41, 14),
    # The files panel alone, as a tree and with a search; the left part of
    # the tab switcher's box, without the terminal behind it.
    "tree": ("files-tree", 124, 2, 156, 15),
    "search": ("q-ctt", 124, 2, 156, 15),
    "switcher": ("switcher", 49, 13, 85, 19),
}

# name: the screenshots put into the capture before it is cut, the newest
# first: (file in shots/, first column, first row). Each fills the place
# floon keeps for a small picture.
PASTE = {
    "screenshots": [("1", 28, 20), ("2", 54, 20), ("3", 80, 20)],
}
PICTURE_COLUMNS, PICTURE_ROWS = 24, 7

# Parts of a capture taken from others of the same run, before anything is
# cut from it: capture: [(other capture, first column, first row, last
# column, last row, column and row it goes to)]. While Claude Code edits,
# its pane shows little but code; the hero keeps the conversation of a few
# seconds before (hero-01) above one short edit, so the agent shows.
SPLICES = {
    "hero-14": [
        ("hero-01", 35, 12, 86, 33, 35, 4),
        ("hero-14", 35, 24, 86, 32, 35, 26),
        ("hero-14", 35, 35, 86, 35, 35, 35),
    ],
}

# Whole windows shown small: saved smaller, name: (capture, width in pixels).
SMALL = {}


def load(capture):
    image = Image.open(os.path.join(CAPTURES, capture + ".webp")).convert("RGB")
    parts = []
    for other, column1, row1, column2, row2, column, row in SPLICES.get(capture, []):
        source = image if other == capture else load(other)
        box = ((column1 - 1) * CELL_W, (row1 - 1) * CELL_H, column2 * CELL_W, row2 * CELL_H)
        parts.append((source.crop(box), ((column - 1) * CELL_W, (row - 1) * CELL_H)))
    # All parts are taken before any is put, so none reads another's.
    for part, place in parts:
        image.paste(part, place)
    return image


def cut(name):
    capture, *cells = CUTS[name]
    image = load(capture)
    size = (PICTURE_COLUMNS * CELL_W, PICTURE_ROWS * CELL_H)
    for shot, column, row in PASTE.get(name, []):
        picture = Image.open(os.path.join(HERE, "shots", shot + ".png")).convert("RGB")
        if picture.width * size[1] != picture.height * size[0]:
            sys.exit(f"shots/{shot}.png does not have the shape of {PICTURE_COLUMNS} x {PICTURE_ROWS} cells")
        x, y = (column - 1) * CELL_W, (row - 1) * CELL_H
        # The terminal draws blocks a pixel over their cells, above and
        # below: that goes too, in the color beside the picture.
        image.paste(image.getpixel((x - 4, y)), (x, y - 1, x + size[0], y + size[1] + 1))
        image.paste(picture.resize(size, Image.BOX), (x, y))
    if cells[0] is None:
        return image
    column1, row1, column2, row2 = cells
    return image.crop(((column1 - 1) * CELL_W, (row1 - 1) * CELL_H, column2 * CELL_W, row2 * CELL_H))


def keep(name):
    image = Image.open(os.path.join(RAW, name + ".png")).convert("RGB")
    image.save(os.path.join(CAPTURES, name + ".webp"), lossless=True, method=6)


def main():
    if "--keep" in sys.argv:
        for name in sys.argv[sys.argv.index("--keep") + 1:]:
            keep(name)
        return
    os.makedirs(OUT, exist_ok=True)
    os.makedirs(RAW, exist_ok=True)
    # A picture that is no longer in the lists must not stay behind.
    for file in os.listdir(OUT):
        if file.endswith(".webp") and file[:-5] not in CUTS and file[:-5] not in SMALL:
            os.remove(os.path.join(OUT, file))
    made = {}
    for name in CUTS:
        made[name] = cut(name)
        made[name].save(os.path.join(OUT, name + ".webp"), lossless=True, method=6)
    for name, (capture, width) in SMALL.items():
        image = load(capture)
        image = image.resize((width, round(image.height * width / image.width)), Image.LANCZOS)
        image.save(os.path.join(OUT, name + ".webp"), quality=82, method=6)
        made[name] = image
    for name, image in made.items():
        size = os.path.getsize(os.path.join(OUT, name + ".webp"))
        corner = "#%02X%02X%02X" % image.getpixel((2, 2))
        print(f"{name:16} {image.width:5}x{image.height:<5} shown {image.width // 2}x{image.height // 2:<4} {size // 1024:4} KB  corner {corner}")
    if "--sheet" in sys.argv:
        names = [name for name in made if name != "hero"]
        width = 1400
        y, rows = 10, []
        for name in names:
            image = made[name]
            scale = min(1, width / image.width) * 0.5
            small = image.resize((max(1, round(image.width * scale)), max(1, round(image.height * scale))), Image.LANCZOS)
            rows.append((y, small))
            y += small.height + 14
        sheet = Image.new("RGB", (width // 2 + 20, y), "#ff00ff")
        for top, small in rows:
            sheet.paste(small, (10, top))
        sheet.save(os.path.join(RAW, "sheet.png"))


main()
