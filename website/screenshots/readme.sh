#!/usr/bin/env bash
# Draws the pictures of the READMEs, 1200 wide at twice that:
#
#     ./readme.sh                    # floon's, into assets/readme/floon.webp
#     ./readme.sh ~/floon-mobile     # that of floon-mobile, into that checkout
#
# Needs google-chrome and Pillow.
set -euo pipefail
target=${1:+$(realpath "$1")}
cd "$(dirname "$0")"
if [ -n "$target" ]; then name=mobile height=760; else name=floon height=1052 target=$(realpath ../..); fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
google-chrome --headless=new --disable-gpu --hide-scrollbars --no-first-run \
  --user-data-dir="$work/profile" --window-size=1200,$height --force-device-scale-factor=2 \
  --default-background-color=00000000 --virtual-time-budget=4000 \
  --screenshot="$work/picture.png" "file://$PWD/readme-$name.html" 2>/dev/null
mkdir -p "$target/assets/readme"
python3 - "$work/picture.png" "$target/assets/readme/floon.webp" <<'PY'
import sys

from PIL import Image

Image.open(sys.argv[1]).convert("RGBA").save(sys.argv[2], "WEBP", quality=86, alpha_quality=90, method=6)
PY
echo "$target/assets/readme/floon.webp written"
