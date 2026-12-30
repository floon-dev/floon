#!/usr/bin/env python3
"""clean.py in out: the hidden terminal blurs the edges of coloured
backgrounds; in the columns of a chart they are made sharp again."""
import sys
from PIL import Image
AGENTS, YOU = (129, 138, 219), (185, 104, 59)
def main(source, to):
    im = Image.open(source).convert("RGB"); px = im.load(); w, h = im.size
    near = lambda a, b: all(abs(x - y) < 4 for x, y in zip(a, b))
    known = lambda c: near(c, AGENTS) or near(c, YOU)
    between = lambda c, ground: ground[0] + 3 < c[0] < YOU[0] - 3 and c[0] > c[1] + 5 and c[1] >= c[2]
    changed = 0
    for x0 in range(0, w - 15, 16):
        mid = x0 + 8
        for y in range(1, h - 1):
            c = px[mid, y]
            if known(c) or not between(c, (17, 18, 23)): continue
            above, below = px[mid, y - 1], px[mid, y + 1]
            if near(above, YOU) and near(below, YOU) or near(above, YOU) and near(px[mid, min(y + 2, h - 1)], YOU):
                px[mid, y] = YOU
        for y in range(h):
            if not known(px[mid, y]): continue
            # A run of it, as columns are: not a letter.
            if not all(known(px[x0 + i, y]) or px[mid, y] == YOU for i in (4, 8, 12)): continue
            if not (y > 2 and (known(px[mid, y - 2]) or known(px[mid, min(y + 2, h - 1)]))): continue
            for x in range(x0, x0 + 16):
                if px[x, y] != px[mid, y] and not known(px[x, y]): px[x, y] = px[mid, y]; changed += 1
            for x, out in ((x0 - 1, x0 - 6), (x0 + 16, x0 + 21)):
                if 0 <= out < w and not known(px[x, y]) and between(px[x, y], px[out, y]): px[x, y] = px[out, y]; changed += 1
    im.save(to, optimize=True); print(to, im.size, changed, "pixels")
main(*sys.argv[1:])
