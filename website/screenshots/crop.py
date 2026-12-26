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

A picture of the screenshots panel has to be put together: the terminal
the captures are taken in shows no images, so floon draws the small
pictures there in rough blocks. PASTE puts the screenshots themselves
(shots/*.png, see make-shots.py) where those are, as a terminal that shows
images does. No picture on the site shows that panel at present.

The Devices dialog is the one picture whose content is changed: the
staged floon's phone and computer are made up (make-devices.py), so none
is connected and the dialog shows them as away. RETYPE draws them as
connected, as floon does: the filled dot in place of the ring, and
"Connected" in the accent color at the end of the row not chosen. Its
glyphs are the terminal's own, taken from cells of the captures and given
the color.

The phone app's screenshots (PHONE) are not cut: they are saved smaller.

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
    "hero": ("hero-now", None),

    # Agents. The lead: the projects panel with the states beside an
    # agent's session. The card: the new-tab picker with the saved
    # sessions.
    "pitch-agents": ("hero-now", 1, 1, 70, 24),
    "sessions": ("picker5", 4, 9, 92, 28),

    # Anywhere. The Share dialog of an agent's session, and the Devices
    # dialog with a phone and a computer (make-devices.py stages them).
    # The QR code is a real invite of the staged floon, long run out.
    "share": ("share", 31, 4, 129, 39),
    "devices": ("devices", 45, 10, 116, 25),

    # Workspace. The lead: the projects panel beside two shells, one above
    # the other. The cards: the files panel with a search, the commits of
    # the History dialog, and the query console of the Database tool. A
    # card cuts a wider picture off itself.
    "pitch-workspace": ("workspace-small", 1, 1, 70, 26),
    "git-history": ("git-history", 21, 5, 84, 16),
    "search": ("q-ctt", 72, 2, 110, 18),
    "database": ("database-console", 35, 3, 98, 19),
}

# name: the screenshots put into the capture before it is cut, the newest
# first: (file in shots/, first column, first row). Each fills the place
# floon keeps for a small picture.
PASTE = {}
PICTURE_COLUMNS, PICTURE_ROWS = 24, 7

# Parts of a capture moved before anything is cut from it: capture:
# [(capture to take from, first column, first row, last column, last row,
# column and row it goes to)]. The hero was taken with 0.1.28, and nothing
# on it looks different in 0.2.0: its version is set from its own digits.
SPLICES = {
    "hero-now": [
        ("hero-now", 16, 45, 16, 45, 14, 45),  # the 2
        ("hero-now", 12, 45, 12, 45, 16, 45),  # the 0
        ("hero-now", 18, 45, 33, 45, 17, 45),  # "Up to date", a column on
    ],
}

# Cells typed again before anything is cut: capture: [(column, row, color,
# [the cell each glyph comes from, as (capture, column, row), or None for
# an empty cell])], one cell after the other from that column on.
ACCENT = (168, 179, 255)     # the theme's accent, as the Share dialog's dot has it
CHOSEN = (201, 205, 212)     # text on the chosen row, which takes the row's color
DOT = ("share", 36, 33)
RETYPE = {
    "devices": [
        (50, 16, CHOSEN, [DOT]),
        (50, 19, ACCENT, [DOT]),
        (100, 19, ACCENT, [None, None, None] + [("devices", column, row) for column, row in (
            (71, 23), (54, 21), (50, 21), (57, 21), (56, 21), (62, 21), (53, 21), (67, 21), (68, 21),
        )]),  # "Connected", from "Close" and "End-to-end encrypted"
    ],
}

# Whole windows shown small: saved smaller, name: (capture, width in pixels).
SMALL = {}

# Screenshots of the phone app, kept whole in phone/ as the emulator took
# them: name: width in pixels they are saved at, twice the width the
# drawn phone on the pages shows them at.
PHONE = {
    "phone-agents": 540,
    "phone-conversation": 540,
    "phone-webapp": 540,
}


# Pictures in website/img that website/art draws: not made here, and kept.
ART = {"balloon", "lantern", "icon", "cloud-1", "cloud-2", "cloud-bank", "cloud-night"}


def cell_box(column, row):
    return ((column - 1) * CELL_W, (row - 1) * CELL_H, column * CELL_W, row * CELL_H)


def ground(cell):
    """The background of a cell: its most frequent color."""
    return max(cell.getcolors(CELL_W * CELL_H), key=lambda entry: entry[0])[1]


def retype(image, entries):
    """Draws the glyphs of other cells into cells of `image`, in a color."""
    drawn = []
    for column, row, color, sources in entries:
        for offset, source in enumerate(sources):
            box = cell_box(column + offset, row)
            back = ground(image.crop(box))
            cell = Image.new("RGB", (CELL_W, CELL_H), back)
            if source:
                capture, source_column, source_row = source
                glyph = Image.open(os.path.join(CAPTURES, capture + ".webp")).convert("RGB")
                glyph = glyph.crop(cell_box(source_column, source_row))
                under = ground(glyph)
                pixels = [glyph.getpixel((x, y)) for y in range(CELL_H) for x in range(CELL_W)]
                # How much of the glyph's ink a pixel holds: its distance
                # from the background, as a share of the farthest pixel's.
                far = max(sum(abs(a - b) for a, b in zip(pixel, under)) for pixel in pixels) or 1
                for index, pixel in enumerate(pixels):
                    ink = min(1, sum(abs(a - b) for a, b in zip(pixel, under)) / far)
                    mixed = tuple(round(b + ink * (c - b)) for b, c in zip(back, color))
                    cell.putpixel((index % CELL_W, index // CELL_W), mixed)
            drawn.append((cell, box[:2]))
    for cell, place in drawn:
        image.paste(cell, place)


def load(capture):
    image = Image.open(os.path.join(CAPTURES, capture + ".webp")).convert("RGB")
    retype(image, RETYPE.get(capture, []))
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
        if file.endswith(".webp") and not any(file[:-5] in table for table in (CUTS, SMALL, PHONE, ART)):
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
    for name, width in PHONE.items():
        image = Image.open(os.path.join(HERE, "phone", name + ".png")).convert("RGB")
        image = image.resize((width, round(image.height * width / image.width)), Image.LANCZOS)
        image.save(os.path.join(OUT, name + ".webp"), quality=90, method=6)
        made[name] = image
    for name, image in made.items():
        size = os.path.getsize(os.path.join(OUT, name + ".webp"))
        corner = "#%02X%02X%02X" % image.getpixel((2, 2))
        print(f"{name:16} {image.width:5}x{image.height:<5} shown {image.width // 2}x{image.height // 2:<4} {size // 1024:4} KB  corner {corner}")
    if "--sheet" in sys.argv:
        names = [name for name in made if name != "hero" and name not in PHONE]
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
