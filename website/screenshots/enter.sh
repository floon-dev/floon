#!/bin/bash
# What the terminal window runs: floon in the staged home, behind the relay
# that types for us. Nothing of the real session's environment comes along,
# and git never looks above the stage for a repository: the stage lies
# inside this one.
source "$(dirname "$0")/env.sh"
staged bash -c 'cd "$HOME" && exec python3 "$0" "$1" "$2"' "$SHOTS/relay.py" "$STAGE/run/keys" "$STAGE/bin/floon"
