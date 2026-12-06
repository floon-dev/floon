#!/usr/bin/env bash
# Draws og.html into ../img/og.png: the picture that links to floon.dev
# show, 1200 × 630 drawn at twice that. Needs google-chrome and Pillow.
set -euo pipefail
cd "$(dirname "$0")"
profile=$(mktemp -d)
trap 'rm -rf "$profile"' EXIT
google-chrome --headless=new --disable-gpu --hide-scrollbars --no-first-run \
  --user-data-dir="$profile" --window-size=1200,630 --force-device-scale-factor=2 \
  --virtual-time-budget=4000 --screenshot="$PWD/../img/og.png" \
  "file://$PWD/og.html" 2>/dev/null
# Fewer colors make the file small enough for every chat app's preview.
python3 - <<'PY'
from PIL import Image

path = "../img/og.png"
Image.open(path).convert("RGB").quantize(256, method=Image.MEDIANCUT, dither=Image.NONE).save(path, optimize=True)
PY
echo "img/og.png written"
