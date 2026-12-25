#!/usr/bin/env bash
# Draws the pictures of the READMEs at twice their size:
#
#     ./readme.sh                    # floon's, into assets/readme/floon.webp
#     ./readme.sh ~/floon-mobile     # that of floon-mobile, into that checkout,
#                                    # and social.jpg, for links to its repo
#
# Needs google-chrome and Pillow. GitHub takes social.jpg only by hand:
# the repo's settings, Social preview. floon's own is ../img/og.jpg.
set -euo pipefail
target=${1:+$(realpath "$1")}
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# draw <page> <width> <height> <picture>
draw() {
  google-chrome --headless=new --disable-gpu --hide-scrollbars --no-first-run \
    --user-data-dir="$work/profile" --window-size="$2,$3" --force-device-scale-factor=2 \
    --default-background-color=00000000 --virtual-time-budget=4000 \
    --screenshot="$work/picture.png" "file://$PWD/$1.html" 2>/dev/null
  mkdir -p "$(dirname "$4")"
  python3 - "$work/picture.png" "$4" <<'PY'
import sys

from PIL import Image

picture, to = Image.open(sys.argv[1]).convert("RGBA"), sys.argv[2]
if to.endswith(".jpg"):
    picture.convert("RGB").save(to, quality=88, optimize=True, progressive=True, subsampling=0)
else:
    picture.save(to, "WEBP", quality=86, alpha_quality=90, method=6)
PY
  echo "$4 written"
}

if [ -n "$target" ]; then
  draw readme-mobile 1200 760 "$target/assets/readme/floon.webp"
  draw social-mobile 1280 640 "$target/assets/readme/social.jpg"
else
  draw readme-floon 1200 1052 "$(realpath ../..)/assets/readme/floon.webp"
fi
