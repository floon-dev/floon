"""Makes floon's icon font, assets/fonts/floon-icons.ttf.

It holds:
- all Octicons, cut from Symbols Nerd Font (NerdFontsSymbolsOnly.zip of a
  Nerd Fonts release, the proportional SymbolsNerdFont-Regular.ttf); the whole
  set ships, so new icons need no new font;
- letter tiles for project badges: a rounded square with the letter cut out,
  for 0-9 and A-Z at U+E100 plus the character's distance from "0" (a range
  no Nerd Font uses), letters taken from DejaVu Sans Bold.

Every icon's drawn part is centred on a cell and on the middle of capital
letters, which is also the middle of a terminal's row, and scaled
so its drawn part (at most 14 of Octicons' 16 px grid) is as tall as
capital letters: a little wider than a cell, so it spills slightly into the
blank cells floon always puts beside an icon.

The font is renamed, so it never stands in for a full Nerd Font, and has only
private-use code points, so it never changes how an ordinary character looks.
A test in crates/tui checks that it has every icon floon uses.

usage: python3 scripts/icon-font.py SymbolsNerdFont-Regular.ttf DejaVuSans-Bold.ttf assets/fonts/floon-icons.ttf
(needs fontTools: pip install fonttools)
"""

import sys

from fontTools import subset
from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.reverseContourPen import ReverseContourPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

OCTICONS = range(0xF400, 0xF534)
TILE_BASE = 0xE100
TILE_LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
NAMES = [(1, "floon Icons"), (2, "Regular"), (3, "floon Icons Regular"),
         (4, "floon Icons"), (5, "Version 3.0"), (6, "floonIcons-Regular")]
# In em: an icon's grid, a cell's width in the narrowest common terminal
# fonts, and the middle of capitals above the baseline in common ones
# (DejaVu Sans Mono 0.36, Ubuntu Sans Mono 0.35, JetBrains Mono 0.37).
GRID = 0.8
CELL = 0.5
MIDDLE = 0.36


def octicons(path):
    """All Octicons, scaled to capital height and centred on a cell."""
    font = TTFont(path)
    options = subset.Options()
    options.name_IDs = []
    options.notdef_outline = True
    options.layout_features = []
    options.hinting = False
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=list(OCTICONS))
    subsetter.subset(font)
    upm = font["head"].unitsPerEm
    glyphs = font.getGlyphSet()
    scale = GRID
    scaled = {}
    for name in set(font.getBestCmap().values()):
        bounds = BoundsPen(glyphs)
        glyphs[name].draw(bounds)
        if bounds.bounds is None:
            continue
        x0, y0, x1, y1 = bounds.bounds
        dx = upm * CELL / 2 - (x0 + x1) / 2 * scale
        dy = upm * MIDDLE - (y0 + y1) / 2 * scale
        pen = TTGlyphPen(None)
        glyphs[name].draw(TransformPen(pen, (scale, 0, 0, scale, dx, dy)))
        scaled[name] = pen.glyph()
    for name, glyph in scaled.items():
        font["glyf"][name] = glyph
        font["hmtx"][name] = (round(upm * CELL), 0)
    return font


def rounded_rect(pen, x0, y0, x1, y1, r):
    """A clockwise rounded rectangle: filled in TrueType."""
    pen = ReverseContourPen(pen)
    pen.moveTo((x0 + r, y0))
    pen.lineTo((x1 - r, y0))
    pen.qCurveTo((x1, y0), (x1, y0 + r))
    pen.lineTo((x1, y1 - r))
    pen.qCurveTo((x1, y1), (x1 - r, y1))
    pen.lineTo((x0 + r, y1))
    pen.qCurveTo((x0, y1), (x0, y1 - r))
    pen.lineTo((x0, y0 + r))
    pen.qCurveTo((x0, y0), (x0 + r, y0))
    pen.closePath()


def add_tiles(font, letters_path):
    upm = font["head"].unitsPerEm
    letters = TTFont(letters_path)
    glyphs, cmap = letters.getGlyphSet(), letters.getBestCmap()
    # The tile: as tall as most fonts' capitals plus some room, centred on
    # the middle of the line; wider than a cell, overlapping the blank cells
    # beside it.
    width, height, radius, bottom = upm * 1.25, upm * 0.92, upm * 0.2, -upm * 0.19
    caps = BoundsPen(glyphs)
    glyphs[cmap[ord("H")]].draw(caps)
    cap_height = caps.bounds[3]
    scale = height * 0.62 / cap_height

    tiles = {}
    for char in TILE_LETTERS:
        glyph = glyphs[cmap[ord(char)]]
        bounds = BoundsPen(glyphs)
        glyph.draw(bounds)
        x0, _, x1, _ = bounds.bounds
        dx = width / 2 - (x0 + x1) / 2 * scale
        dy = bottom + height / 2 - cap_height / 2 * scale
        pen = TTGlyphPen(None)
        rounded_rect(pen, 0, bottom, width, bottom + height, radius)
        # The letter turns the other way round, cutting it out of the tile.
        cut = TransformPen(Cu2QuPen(ReverseContourPen(pen), 1.0), (scale, 0, 0, scale, dx, dy))
        glyph.draw(cut)
        name = f"tile.{char}"
        font["glyf"][name] = pen.glyph()
        font["hmtx"][name] = (round(width), 0)
        tiles[TILE_BASE + ord(char) - ord("0")] = name
    font.setGlyphOrder(list(font["glyf"].glyphOrder))
    for table in font["cmap"].tables:
        if table.isUnicode():
            table.cmap.update(tiles)


def main(nerd, letters, out):
    font = octicons(nerd)
    add_tiles(font, letters)
    for name_id, value in NAMES:
        font["name"].setName(value, name_id, 3, 1, 0x409)
        font["name"].setName(value, name_id, 1, 0, 0)
    font.save(out)


if __name__ == "__main__":
    main(*sys.argv[1:4])
