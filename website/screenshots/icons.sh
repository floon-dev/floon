#!/usr/bin/env bash
# Draws ../favicon.svg as the pictures for browsers and phones that do not
# take an SVG: ../favicon.ico (16, 32 and 48 pixels) and
# ../apple-touch-icon.png (180 pixels, on the page's background, since iOS
# fills what is see-through with black). Needs google-chrome and Pillow.
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
google-chrome --headless=new --disable-gpu --hide-scrollbars --no-first-run \
  --user-data-dir="$work/profile" --window-size=512,512 \
  --default-background-color=00000000 --screenshot="$work/icon.png" \
  "file://$PWD/../favicon.svg" 2>/dev/null
python3 - "$work/icon.png" <<'PY'
import sys
from PIL import Image

icon = Image.open(sys.argv[1]).convert("RGBA")
icon.save("../favicon.ico", sizes=[(16, 16), (32, 32), (48, 48)])
touch = Image.new("RGB", (180, 180), "#F7F5F1")
small = icon.resize((132, 132), Image.LANCZOS)
touch.paste(small, (24, 24), small)
touch.save("../apple-touch-icon.png", optimize=True)
PY
echo "favicon.ico and apple-touch-icon.png written"
