#!/bin/bash
# Logbook's pictures: window and search, and a task's page on its own.
export SET=logbook; source "$(dirname "$0")/../env.sh"; cd "$SHOTS" || exit 1
k() { ./keys.py "$@"; }
logbook() {  # columns rows: the stage with Logbook open, on all projects
  ./prepare.sh "$1" "$2" || exit 1
  ./cli.sh plugin add "$PLUGINS_AT/floon-plugin-logbook" --yes; sleep .5
  k key alt+x , wait 0.8 , text logbook , wait 0.8 , key enter , wait 3.5 , click 64 6 , wait .8 , click 64 8 , wait 1.5
}
logbook 144 36
k click 60 4 , wait .4 , key esc , wait .4 , move 60 27 , wait .6; ./shot.py window --ruler
k click 60 4 , text search , wait 1.5 , move 60 34 , wait .5; ./shot.py search --ruler
logbook 110 53
./shot.py list --ruler
k click 60 30 , wait 2 , move 60 40 , wait .5; ./shot.py task --ruler
for name in window search task; do sets/logbook-clean.py "$STAGE/raw/$name.png" "$STAGE/raw/$name.png"; done
