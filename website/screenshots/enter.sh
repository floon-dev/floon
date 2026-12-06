#!/bin/bash
# What the terminal window runs: floon from this repository, in the staged
# home, behind the relay that types for us. Nothing of the real session's
# environment comes along, and git never looks above the stage for a
# repository: the stage lies inside this one.
source "$(dirname "$0")/env.sh"
exec env -i \
  HOME="$STAGE/home" SHELL=/bin/bash LANG=C.UTF-8 TERM=xterm-256color COLORTERM=truecolor \
  PATH="$STAGE/bin:$(dirname "$(command -v node)"):/usr/local/bin:/usr/bin:/bin" \
  XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" DISPLAY="$SHOTS_DISPLAY" \
  FLOON_NO_SELF_UPDATE=1 GIT_CEILING_DIRECTORIES="$STAGE" \
  bash -c 'cd "$HOME" && exec python3 "$0" "$1" "$2"' "$SHOTS/relay.py" "$STAGE/run/keys" "$STAGE/bin/floon"
