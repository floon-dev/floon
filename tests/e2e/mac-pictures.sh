#!/usr/bin/env bash
# Opens floon from its entry among the apps, in Apple's Terminal, and takes
# pictures of the screen. For CI, on a Mac that is thrown away:
#
#   tests/e2e/mac-pictures.sh target/release/floon pictures
set -uo pipefail

[ -n "${CI:-}" ] || { echo "only for CI: it would use your own floon" >&2; exit 1; }
floon=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
mkdir -p "$2"
to=$(cd "$2" && pwd)
export FLOON_NO_STATS=1
picture() { screencapture -x "$to/$1.png" && echo "took $1"; }

picture 0-before
"$floon" font install
"$floon" launcher install
open "$HOME/Applications/floon.app"
sleep 8
picture 1-opened
osascript -e 'tell application "Terminal" to set bounds of front window to {20, 40, 1260, 760}'
sleep 3
picture 2-larger
pgrep -fl floon
"$floon" project list
