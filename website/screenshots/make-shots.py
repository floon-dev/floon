#!/usr/bin/env python3
"""Draws the screenshots for the screenshots panel: plain grey stand-ins
with the usual sign for a picture, so that the panel shows where the
screenshots go without showing a foreign app.

    make-shots.py            writes shots/1.png … shots/6.png
    make-shots.py <folder>   also "takes" them: copies them into <folder>
                             one by one, the first last, as screenshots
                             that appear while floon runs

They have the shape of the place floon keeps for a small picture, 24 × 7
cells. crop.py puts them into the capture of the panel, where the terminal
of the stage, which shows no images, has them drawn in rough blocks.
"""
import os
import shutil
import sys
import time

from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "shots")

# Twice the pixels the panel shows them at; drawn larger still and shrunk,
# for smooth edges.
WIDTH, HEIGHT = 768, 504
SMOOTH = 4
COUNT = 6

# Greys between the panel's surface and its dim text.
TILE, SIGN = "#2B2D33", "#474A51"


def placeholder():
    """A grey tile with a sun over two hills in its middle."""
    image = Image.new("RGB", (WIDTH * SMOOTH, HEIGHT * SMOOTH), TILE)
    draw = ImageDraw.Draw(image)
    unit = HEIGHT * SMOOTH / 100
    x, y = WIDTH * SMOOTH / 2, HEIGHT * SMOOTH / 2
    at = lambda dx, dy: (x + dx * unit, y + dy * unit)
    draw.polygon([at(-36, 20), at(-10, -14), at(16, 20)], fill=SIGN)
    draw.polygon([at(2, 20), at(20, -2), at(38, 20)], fill=SIGN)
    draw.ellipse([at(14, -24), at(28, -10)], fill=SIGN)
    return image.resize((WIDTH, HEIGHT), Image.LANCZOS)


def main():
    os.makedirs(OUT, exist_ok=True)
    for number in range(1, COUNT + 1):
        placeholder().save(os.path.join(OUT, f"{number}.png"))
    if len(sys.argv) > 1:
        folder = sys.argv[1]
        os.makedirs(folder, exist_ok=True)
        for number in range(COUNT, 0, -1):
            name = time.strftime("Screenshot from %Y-%m-%d %H-%M-%S.png")
            shutil.copyfile(os.path.join(OUT, f"{number}.png"), os.path.join(folder, name))
            time.sleep(1.2)


main()
