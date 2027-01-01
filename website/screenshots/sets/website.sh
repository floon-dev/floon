#!/bin/bash
# The website's pictures of floon: the first picture, and those in the cards.
#   sets/website.sh [hero cards workspace splits sessions]    all of them without a name
export SET=website; source "$(dirname "$0")/../env.sh"; cd "$SHOTS" || exit 1
k() { ./keys.py "$@"; }
session() { python3 -c "import json;print(json.load(open('$STAGE/run/sessions.json'))['$1'])"; }

hero() {
  ./prepare.sh 160 45 || exit 1
  # One after the other: an agent, a server, an agent that asks, and so on.
  k click 60 40 , text "npm run dev" , key enter \
    , click 14 8 , wait 1 , text "claude --resume $(session limit)" , key enter \
    , click 14 9 , wait 1 , text "npm run dev" , key enter \
    , click 14 11 , wait 1 , text "claude --resume $(session guide)" , key enter \
    , click 14 5 , wait 1 , text "claude -n 'delivery options'" , key enter \
    , click 14 4 , wait 1 , click 60 10 , text "claude --resume $(session form)" , key enter , wait 4.5
  k click 14 8 , wait .6 , text "Now limit each API key to 60 requests a minute." , wait .3 , key enter , wait .6 \
    , click 14 5 , wait .6 , text "Customers should be able to choose a delivery option at checkout. Which ones?" , wait .3 , key enter , wait .6
  for path in / /cart / /cart /; do curl -s -o /dev/null "http://127.0.0.1:3001$path"; done
  k click 14 4 , wait .6 , click 60 31 , text "Sounds good, go ahead." , wait .3 , key enter , wait 2.4
  ./shot.py hero-now --ruler
}

# From the same stage as the first picture: what is opened over it.
cards() {
  k click 112 3 , wait 2 , move 80 44 , wait .3; ./shot.py share --ruler
  k key esc , wait .5 , click 109 1 , wait .8 , click 131 2 , wait .6 , click 149 2 , wait 1.5 , key down down down , wait .8
  ./shot.py git-history --ruler
  k key esc , wait .4 , click 142 2 , wait .8 , click 130 4 right , wait .5 , click 134 5 , wait 1.2 \
    , text "SELECT o.reference, p.name, i.quantity, o.status" , key esc enter \
    , text "FROM order_items i" , key esc enter \
    , text "JOIN orders o ON o.id = i.order_id" , key esc enter \
    , text "JOIN products p ON p.id = i.product_id" , key esc enter \
    , text "WHERE o.status <> 'shipped';" , key esc , wait .3 , key alt+enter , wait 1.2
  # The line above the result, up to below the statement.
  k drag 80 20 80 11 , wait .3 , move 80 35 , wait .6
  ./shot.py database-console --ruler
}

# Two shells beside the projects, and the files searched.
workspace() {
  ./prepare.sh || exit 1
  ./make-state.py small; ./make-devices.py
  ./stage.sh start 110 42; sleep 6
  k click 50 6 , text "git status --short" , key enter , click 50 30 , wait .4 , text "npm run dev" , key enter , wait 1.5
  for path in / /cart / /cart /; do curl -s -o /dev/null "http://127.0.0.1:3001$path"; done
  k click 82 2 , wait .8 , click 80 38 , text "Take the discount off before tax" , wait .4 , click 50 34 , wait .5
  ./shot.py workspace-small --ruler
  k click 75 2 , wait .5 , click 85 3 , text ctt , wait 1; ./shot.py q-ctt --ruler
  k key esc esc , wait .4 , click 57 42 , wait 1.2; ./shot.py devices --ruler
}

# Three terminals in one tab, beside three panels, of which one is being
# dragged. The window is small, and the sidebar with the projects folded: the
# picture shows most of it.
splits() {
  ./prepare.sh || exit 1
  ./make-state.py splits
  ./stage.sh start 76 28; sleep 5
  k click 20 20 , wait .4 , text "npm run dev" , key enter , wait 1.2 \
    , click 35 6 , wait .4 , text "clear; ls" , key enter , wait .4 \
    , click 12 6 , wait .4 , text "clear; npm test 2>&1 | grep -v ms | tail -n 7" , key enter , wait 2.5
  for path in / /cart / /cart /; do curl -s -o /dev/null "http://127.0.0.1:3001$path"; done
  k press 48 18 , wait .2 , pull 50 17 , pull 54 14 , pull 59 13 , wait .6; ./shot.py splits --ruler
  k key esc
}

# The list a new tab begins with.
sessions() {
  ./prepare.sh 95 45 || exit 1
  k click 91 1 , wait 1.5 , key down down down down down , wait .5; ./shot.py picker5 --ruler
}

case "$1" in
"") hero; cards; workspace; splits; sessions ;;
*) for part in "$@"; do $part; done ;;
esac
