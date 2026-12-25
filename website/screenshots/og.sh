#!/usr/bin/env bash
# Draws og.html into ../img/og.jpg: the picture that links to floon.dev
# show, 1200 × 630 drawn at twice that. Needs google-chrome and Pillow.
set -euo pipefail
cd "$(dirname "$0")"
profile=$(mktemp -d)
trap 'rm -rf "$profile"' EXIT
google-chrome --headless=new --disable-gpu --hide-scrollbars --no-first-run \
  --user-data-dir="$profile" --window-size=1200,630 --force-device-scale-factor=2 \
  --virtual-time-budget=4000 --screenshot="$PWD/../img/og.png" \
  "file://$PWD/og.html" 2>/dev/null
# A JPEG: the sky needs all its colors, and as a PNG it would be too large
# for some chat apps' previews.
python3 - <<'PY'
import os

from PIL import Image

Image.open("../img/og.png").convert("RGB").save("../img/og.jpg", quality=88, optimize=True, progressive=True, subsampling=0)
os.remove("../img/og.png")
PY
echo "img/og.jpg written"
