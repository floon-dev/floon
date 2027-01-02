#!/usr/bin/env bash
# floon on a Mac's desktop: the icon font, the entry among the apps and in
# the Dock, floon in Apple's Terminal, and its notifications, with pictures
# of the screen. For CI, on a Mac that is thrown away:
#
#   tests/e2e/mac-desktop.sh target/release/floon pictures
set -uo pipefail

[ -n "${CI:-}" ] || { echo "only for CI: it would use your own floon" >&2; exit 1; }
floon=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
mkdir -p "$2"
to=$(cd "$2" && pwd)
export FLOON_NO_STATS=1
app=$HOME/Applications/floon.app
font=$HOME/Library/Fonts/floon-icons.ttf
failed=0

picture() { screencapture -x "$to/$1.png" && echo "       picture $1"; }
check() { # what, command…
    local what=$1
    shift
    if "$@" >/dev/null 2>&1; then echo "ok     $what"; else echo "FAILED $what"; failed=1; fi
}
# What is typed into the front window of Terminal, with Return.
typed() { osascript -e "tell application \"Terminal\" to do script \"$1\" in front window" >/dev/null; }
in_dock() { defaults read com.apple.dock persistent-apps | grep -c 'floon\.app'; }
once_in_dock() { [ "$(in_dock)" = 1 ]; }
not_in_dock() { [ "$(in_dock)" = 0 ]; }
known_font() { system_profiler SPFontsDataType | grep -q floon-icons.ttf; }
running() { pgrep -x floon; }

picture 0-before
"$floon" font install
check "the font is in the user's folder" test -f "$font"
check "the system knows the font" known_font

"$floon" launcher install --pin
check "the entry is there" test -x "$app/Contents/MacOS/launch"
check "its description is valid" plutil -lint "$app/Contents/Info.plist"
check "its icon is a picture" sips -g pixelWidth "$app/Contents/Resources/icon.icns"
sleep 3
check "it is in the Dock" once_in_dock
"$floon" launcher install --pin
sleep 3
check "pinned twice, it is there once" once_in_dock
picture 1-dock

# A shell floon takes for Claude Code: it asks, works for a while, is done.
project=$HOME/e2e-desktop
mkdir -p "$project"
cp /bin/bash "$project/claude"
cat > "$project/turn.sh" <<'TURN'
state() { printf '\033]7501;state=%s:app=claude\033\\' "$1"; echo "$1"; }
state working; sleep 6
state blocked; sleep 8
state working; sleep 14
state done; sleep 600
TURN
"$floon" project add "$project"

open "$app"
for _ in $(seq 1 20); do running >/dev/null && break; sleep 1; done
check "the entry starts floon" running
sleep 4
osascript -e 'tell application "Terminal" to set bounds of front window to {20, 40, 1260, 760}'
sleep 2
picture 2-opened
typed "./claude turn.sh"
sleep 3
picture 3-agent
osascript -e 'tell application "Finder" to activate'
sleep 5
picture 4-needs-you
sleep 19
picture 5-done
log show --last 1m --style compact --predicate 'process == "usernoted" OR process == "NotificationCenter"' 2>/dev/null \
    | grep -iE "terminal|floon" | cut -c1-220 | head -12
echo "--- floon's own log"
grep -iE "notif|warn|error" "$HOME/Library/Application Support/floon/logs/"* | tail -8

"$floon" launcher remove
sleep 3
check "removed, the entry is gone" test ! -e "$app"
check "removed, it is not in the Dock" not_in_dock
"$floon" font remove
check "removed, the font is gone" test ! -e "$font"
exit "$failed"
