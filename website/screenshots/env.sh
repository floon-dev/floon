# Where things are, for the screenshot scripts: source this.
#
# Each set of pictures has a stage of its own: a home folder, a display and
# a folder for sockets, so that sets can be taken side by side, and none
# meets the floon you work in. SET names it. STAND_IN is the port of the
# stand-in for the agents' API, see stand-in.py.
SHOTS="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$SHOTS/../.." && pwd)"
export SET="${SET:-website}"
case "$SET" in
website) SHOTS_STAGE="$SHOTS/stage/sets/$SET"; SHOTS_DISPLAY=:87 STAND_IN=18787 ;;
phone) SHOTS_STAGE="$SHOTS/stage/sets/$SET"; SHOTS_DISPLAY=:88 STAND_IN=18788 ;;
github-actions) SHOTS_STAGE="$SHOTS/stage/sets/$SET"; SHOTS_DISPLAY=:89 STAND_IN=18789 ;;
logbook) SHOTS_STAGE="$SHOTS/stage/sets/$SET"; SHOTS_DISPLAY=:90 STAND_IN=18790 ;;
prompt-history) SHOTS_STAGE="$SHOTS/stage/sets/$SET"; SHOTS_DISPLAY=:91 STAND_IN=18791 ;;
high-floon) SHOTS_STAGE="$SHOTS/stage/sets/$SET"; SHOTS_DISPLAY=:92 STAND_IN=18792 ;;
notes) SHOTS_STAGE="$SHOTS/stage/sets/$SET"; SHOTS_DISPLAY=:93 STAND_IN=18793 ;;
*) echo "no set of pictures is called $SET" >&2; exit 2 ;;
esac
STAGE="$SHOTS_STAGE"
# A staged home is only itself: a link out of it could lead what is invented
# here into your own sessions and settings.
if [ -n "$(find "$STAGE/home" -type l -lname "$HOME/*" ! -lname "$STAGE/*" -not -path '*/node_modules/*' -print -quit 2>/dev/null)" ]; then
  echo "$STAGE/home has a link into $HOME: not touching it" >&2; exit 1
fi
export SHOTS SHOTS_STAGE SHOTS_DISPLAY STAND_IN
# In the pictures it is always the afternoon, about four: prepare.sh says
# which time zone that takes.
STAGE_TZ="${STAGE_TZ:-$(cat "$STAGE/tz" 2>/dev/null)}"
export STAGE_TZ
# The floon that is shown: the released one, as visitors get it. It is
# copied to the stage, so an update of yours does not change it halfway.
FLOON="${FLOON:-$HOME/.local/bin/floon}"
# The plugins, checked out beside each other.
export PLUGINS_AT="${PLUGINS_AT:-$REPO/../floon-plugins}"

# Runs something as the staged floon's user, apart from yours. Its folder
# for sockets is its own: in yours it would find the floon you work in.
staged() {
  env -i \
    HOME="$STAGE/home" SHELL=/bin/bash LANG=C.UTF-8 TERM=xterm-256color COLORTERM=truecolor \
    PATH="$STAGE/bin:$(dirname "$(command -v node)"):/usr/local/bin:/usr/bin:/bin" \
    XDG_RUNTIME_DIR="$STAGE/rt" DISPLAY="$SHOTS_DISPLAY" ${STAGE_TZ:+TZ="$STAGE_TZ"} \
    FLOON_NO_SELF_UPDATE=1 GIT_CEILING_DIRECTORIES="$STAGE" "$@"
}
