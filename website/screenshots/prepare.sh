#!/bin/bash
# Builds a set's stage from nothing and starts floon in it:
#   SET=website ./prepare.sh 160 45
# Then use it with keys.py and look with shot.py; the sets/*.sh do all of it.
source "$(dirname "$0")/env.sh"
cd "$SHOTS" && set -e
./stage.sh stop
rm -rf --one-file-system "$STAGE/home" "$STAGE/remotes" "$STAGE/rt"
mkdir -p "$STAGE"
west=$((10#$(date -u +%H) - 16)); [ $west -lt -14 ] && west=-14
STAGE_TZ="Etc/GMT$(printf %+d $west)"; echo "$STAGE_TZ" > "$STAGE/tz"
export TZ="$STAGE_TZ"
./make-home.sh
./make-repos.py
# What the agents did: a set has its own, or the usual one.
if [ -f "sets/$SET-work.py" ]; then python3 "sets/$SET-work.py"; else ./make-sessions.py; fi
./make-state.py
# It looked for an update just now, and has the latest: no need to ask.
version=$("$STAGE/bin/floon" --version 2>/dev/null | cut -d' ' -f2)
echo "{\"checked_at\": $(date +%s), \"latest\": \"$version\", \"latest_tag\": \"v$version\"}" > "$STAGE/home/.local/state/floon/update.json"
[ -n "$1" ] || exit 0
./stage.sh start "$1" "$2"
for _ in $(seq 60); do [ -s "$STAGE/run/keys.size" ] && break; sleep .25; done
[ -s "$STAGE/run/keys.size" ] || { echo "floon did not start: see $STAGE/run/ptyxis.log" >&2; exit 1; }
sleep 2.5
