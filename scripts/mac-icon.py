#!/usr/bin/env python3
"""Draws assets/icon/floon.icns, the icon of floon's entry on a Mac, from
assets/icon/floon.svg, with the margin macOS leaves around icons.

    python3 scripts/mac-icon.py      needs Google Chrome and Pillow
"""

import io
import struct
import subprocess
import tempfile
from pathlib import Path

from PIL import Image

ICON = Path(__file__).resolve().parent.parent / "assets/icon"
SIZE, DRAWN = 1024, 880
# The kinds of an .icns file that hold a PNG, and their sizes in pixels.
KINDS = {b"ic11": 32, b"ic12": 64, b"ic07": 128, b"ic13": 256, b"ic08": 256, b"ic14": 512, b"ic09": 512}


def drawn():
    with tempfile.TemporaryDirectory() as folder:
        page, picture = Path(folder) / "icon.html", Path(folder) / "icon.png"
        page.write_text(f"<body style='margin:0'><img src='{(ICON / 'floon.svg').as_uri()}' width={SIZE}>")
        subprocess.run(
            ["google-chrome", "--headless=new", "--hide-scrollbars", "--allow-file-access-from-files",
             "--default-background-color=00000000", f"--user-data-dir={folder}/profile",
             f"--window-size={SIZE},{SIZE}", f"--screenshot={picture}", page.as_uri()],
            check=True, capture_output=True)
        return Image.open(picture).convert("RGBA")


def main():
    icon = Image.new("RGBA", (SIZE, SIZE))
    margin = (SIZE - DRAWN) // 2
    icon.alpha_composite(drawn().resize((DRAWN, DRAWN), Image.LANCZOS), (margin, margin))
    parts = b""
    for kind, size in KINDS.items():
        png = io.BytesIO()
        icon.resize((size, size), Image.LANCZOS).save(png, "PNG", optimize=True)
        parts += kind + struct.pack(">I", png.tell() + 8) + png.getvalue()
    (ICON / "floon.icns").write_bytes(b"icns" + struct.pack(">I", len(parts) + 8) + parts)


if __name__ == "__main__":
    main()
