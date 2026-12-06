# Where things are, for the screenshot scripts: source this.
SHOTS="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
STAGE="$SHOTS/stage"
REPO="$(cd "$SHOTS/../.." && pwd)"
# The hidden display everything is drawn on.
SHOTS_DISPLAY=:97
# The floon under test: the one built from this repository.
FLOON="$REPO/target/debug/floon"
