#!/bin/bash
# GitHub Actions' pictures: the window with its panel, and the panel alone.
export SET=github-actions; source "$(dirname "$0")/../env.sh"; cd "$SHOTS" || exit 1
k() { ./keys.py "$@"; }
./prepare.sh 160 40 || exit 1
./cli.sh plugin add "$STAGE/plugin" --yes; sleep .5
k click 60 6 , text "npm test" , key enter , click 60 30 , text "npm run dev" , key enter , wait 2
for path in / /cart / /cart; do curl -s -o /dev/null "http://127.0.0.1:3001$path"; done
k wait 2 , move 134 5 , wait .8; ./shot.py window --ruler
