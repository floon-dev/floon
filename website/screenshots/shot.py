#!/usr/bin/env python3
"""Takes a picture of the terminal on the hidden display.

    shot.py <name>            saves stage/raw/<name>.png, at full size
    shot.py <name> --ruler    also saves stage/raw/<name>.ruler.png: half
                              size with column and row numbers, to find
                              where to click

Only the terminal's own area is kept: the window's header bar and border
are cut off (--whole keeps the whole display).
"""
import os
import sys

from PIL import Image, ImageDraw, ImageGrab

HERE = os.path.dirname(os.path.abspath(__file__))
STAGE = os.environ["SHOTS_STAGE"]
RAW = os.path.join(STAGE, "raw")
DISPLAY = os.environ["SHOTS_DISPLAY"]


# The window sits at the top left of the display. Around the terminal's
# cells it has a border and the header bar, in pixels of the display, which
# draws at twice the size:
LEFT, TOP = 12, 104
CELL_W, CELL_H = 16, 36


def terminal_area(columns, rows):
    return LEFT, TOP, LEFT + columns * CELL_W, TOP + rows * CELL_H


def size():
    with open(os.path.join(STAGE, "run", "keys.size")) as file:
        rows, columns = file.read().split()
    return int(columns), int(rows)


def main():
    name = sys.argv[1]
    image = ImageGrab.grab(xdisplay=DISPLAY).convert("RGB")
    columns, rows = size()
    if "--whole" not in sys.argv:
        image = image.crop(terminal_area(columns, rows))
    os.makedirs(RAW, exist_ok=True)
    path = os.path.join(RAW, name + ".png")
    image.save(path)
    print(path, image.size)
    if "--ruler" in sys.argv:
        cell_w, cell_h = image.width / columns, image.height / rows
        small = image.resize((image.width // 2, image.height // 2), Image.LANCZOS).convert("RGBA")
        lines = Image.new("RGBA", small.size, (0, 0, 0, 0))
        draw = ImageDraw.Draw(lines)
        for column in range(0, columns, 10):
            x = column * cell_w / 2
            draw.line([(x, 0), (x, small.height)], fill=(255, 0, 255, 70), width=1)
            draw.text((x + 2, 0), str(column + 1), fill=(255, 255, 0, 255))
        for row in range(0, rows, 5):
            y = row * cell_h / 2
            draw.line([(0, y), (small.width, y)], fill=(255, 0, 255, 70), width=1)
            draw.text((0, y + 1), str(row + 1), fill=(255, 255, 0, 255))
        small = Image.alpha_composite(small, lines).convert("RGB")
        ruler = os.path.join(RAW, name + ".ruler.png")
        small.save(ruler)
        print(ruler, small.size, f"cell {cell_w:.2f}x{cell_h:.2f}", f"{columns}x{rows}")


main()
