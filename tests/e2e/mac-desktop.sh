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
in_dock() { defaults read com.apple.dock persistent-apps | grep -c 'floon\.app'; }
once_in_dock() { [ "$(in_dock)" = 1 ]; }
not_in_dock() { [ "$(in_dock)" = 0 ]; }
running() { pgrep -x floon; }
started() { for _ in $(seq 1 20); do running >/dev/null && break; sleep 1; done; sleep 5; }
ended() { pkill -x floon; sleep 2; }
# Which font the system would take for an icon that Terminal's own lacks.
icons_from() {
    cat > /tmp/icons.swift <<'SWIFT'
import AppKit
let known = NSFontManager.shared.availableFontFamilies.filter { $0.lowercased().contains("floon") }
let icon = "\u{f418}" as CFString
for name in ["Menlo", "SFMono-Regular", "Monaco"] {
    guard let base = NSFont(name: name, size: 12) else { continue }
    let taken = CTFontCreateForString(base, icon, CFRange(location: 0, length: 1))
    print("       icons beside \(name): \(CTFontCopyPostScriptName(taken))")
}
print("       fonts of floon the system knows: \(known)")
SWIFT
    swift /tmp/icons.swift
}

picture 0-before
"$floon" font install
check "the font is in the user's folder" test -f "$font"
icons_from | tee /tmp/icons.txt
check "the system knows the font" grep -qi "knows: .*floon" /tmp/icons.txt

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
# AppleScript may not control Terminal here, so the shells do it: the window
# takes its size, and a shell in floon starts the agent once there is a turn.
cat > "$HOME/.bash_profile" <<PROFILE
export BASH_SILENCE_DEPRECATION_WARNING=1
PS1='\W\$ '
[ "\$TERM_PROGRAM" != Apple_Terminal ] || printf '\033[8;44;138t'
turn() { [ "\$TERM_PROGRAM" = floon ] && [ -f "$project/go" ] && rm "$project/go" && cd "$project" && ./claude turn.sh; }
PROMPT_COMMAND=turn
PROFILE
"$floon" project add "$project"

open "$app"
started
check "the entry starts floon" running
picture 2-opened
ended

touch "$project/go"
open "$app"
started
picture 3-agent
open -a Finder
for n in 1 2 3 4; do sleep 1; picture "4-needs-you-$n"; done
sleep 18
picture 5-done
log show --last 1m --style compact --predicate 'process == "usernoted" OR process == "NotificationCenter"' 2>/dev/null \
    | grep -iE "terminal|floon" | cut -c1-220 | head -12
echo "--- floon's own log"
grep -iE "notif|warn|error" "$HOME/Library/Application Support/floon/logs/"* | tail -8

ended
killall Terminal

# With the font's icons in every terminal, also where floon would not.
settings="$HOME/Library/Application Support/floon/config.toml"
printf '[ui]\nicons = "icons"\n' > "$settings"
open -a Terminal "$floon"
started
picture 6-icons-in-terminal
ended
killall Terminal
rm "$settings"
for one in iterm2 ghostty; do brew install --quiet --cask "$one" 2>&1 | tail -3 & done
wait
# Else the system asks first whether to open what came from the internet.
xattr -dr com.apple.quarantine /Applications/iTerm.app /Applications/Ghostty.app
# iTerm2 asks before it opens a program, but not for one of a profile.
profiles="$HOME/Library/Application Support/iTerm2/DynamicProfiles"
mkdir -p "$profiles"
printf '{"Profiles": [{"Name": "floon", "Guid": "floon-e2e", "Custom Command": "Yes", "Command": "%s"}]}\n' \
    "$floon" > "$profiles/floon.json"
defaults write com.googlecode.iterm2 "Default Bookmark Guid" -string floon-e2e
defaults write com.googlecode.iterm2 SUEnableAutomaticChecks -bool false
defaults write com.googlecode.iterm2 NoSyncTipsDisabled -bool true
open -a iTerm
started
picture 7-iterm2
ended
killall iTerm2
open -na Ghostty --args -e "$floon"
started
picture 8-ghostty
ended

"$floon" launcher remove
sleep 3
check "removed, the entry is gone" test ! -e "$app"
check "removed, it is not in the Dock" not_in_dock
"$floon" font remove
check "removed, the font is gone" test ! -e "$font"
exit "$failed"
