#!/usr/bin/env bash
# Draws ../favicon.svg as ../favicon.ico (16, 32 and 48 pixels), for browsers
# that do not take an SVG. The home screen icon, apple-touch-icon.png, comes
# from ../art/render.mjs. Needs google-chrome and Pillow.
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
PY
echo "favicon.ico written"
