#!/usr/bin/env python3
"""cut.py from.png to.png column1 row1 column2 row2: cuts cells out of a
picture shot.py took, both corners included, counted from 1 as its ruler does."""
import sys
from PIL import Image

CELL_W, CELL_H = 16, 36
source, to, *cells = sys.argv[1:]
column1, row1, column2, row2 = map(int, cells)
image = Image.open(source).convert("RGB")
image = image.crop(((column1 - 1) * CELL_W, (row1 - 1) * CELL_H, min(image.width, column2 * CELL_W), min(image.height, row2 * CELL_H)))
image.save(to, optimize=True)
print(to, image.size)
