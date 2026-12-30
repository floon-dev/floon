#!/usr/bin/env python3
"""high-floon-clean.py name [alone]: the hidden terminal draws thin seams where blocks
meet. Each pixel of the game, 8 x 9, gets one colour again: the one in its
middle. Cells with text stay as they are; the staged game says which."""
import json, os, sys
import numpy as np
from PIL import Image
RAW = os.environ["SHOTS_STAGE"] + "/raw"
name = sys.argv[1]; im = np.array(Image.open(f"{RAW}/{name}.png").convert("RGB")); mask = json.load(open(f"{RAW}/{name}.json")); wide, rows = mask["columns"], mask["rows"]
# The game is in the middle of the window, below the row of tabs and a line.
left = (im.shape[1] - wide * 16) // 2; top = 72
for n, text in enumerate(mask["text"]):
    # Hearts and stars in the row at the top are wider than their cell.
    if text or n < wide: continue
    x, y = left + n % wide * 16, top + n // wide * 36
    for down in range(4):
        for across in (0, 8):
            a, b = y + down * 9, x + across; im[a:a + 9, b:b + 8] = im[a + 4, b + 4]
if "alone" in sys.argv: im = im[top:top + rows * 36, left:left + wide * 16]
Image.fromarray(im).save(f"{RAW}/{name}.png", optimize=True); print(name, im.shape)
