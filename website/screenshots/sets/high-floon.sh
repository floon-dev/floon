#!/bin/bash
# High Floon's pictures: scenes of the game, held still, with two agents.
#   sets/high-floon.sh [wide title square]    all without a name
export SET=high-floon; source "$(dirname "$0")/../env.sh"; cd "$SHOTS" || exit 1
k() { ./keys.py "$@"; }
kit='"upgrades":{"shield":1,"magnet":1,"flares":1,"cups":1}'
all='"upgrades":{"shield":1,"magnet":1,"flares":2,"cups":1,"heart":1,"bags":1}'
show() { echo "$1" > "$STAGE/home/scene.json"; }

begin() {  # columns rows scene: the game open over it, two agents at work
  ./prepare.sh || exit 1
  show "$3"; ./stage.sh start "$1" "$2"; sleep 4
  ./cli.sh plugin add "$STAGE/plugin" --yes; sleep .5
  k text 'claude ~/../bin/work.sh ask1 "Discount codes at checkout"' , key enter , click 10 7 , wait .8 \
    , text 'codex ~/../bin/work.sh ask2 "Try webhooks again"' , key enter , wait .8 , click 10 4 , wait .6 \
    , key alt+x , wait .8 , text "play high" , wait .8 , key enter , wait 3
}
take() { sleep "${3:-1.6}"; ./shot.py "$1" --ruler; cp "$STAGE/home/mask.json" "$STAGE/raw/$1.json"; sets/high-floon-clean.py "$1" $2; }

wide() {
  begin 160 40 "{\"mode\":\"fly\",\"level\":4,\"seed\":6,\"at\":7.9,\"boss\":true,$kit}"
  take window
  show '{"mode":"map","level":8,"marked":5}'; take levels
  show "{\"mode\":\"fly\",\"level\":11,\"seed\":14,\"at\":16.8,$all}"; take friday
  show "{\"mode\":\"fly\",\"level\":8,\"seed\":3,\"at\":21.5,$kit}"; take tokio
  show "{\"mode\":\"fly\",\"level\":9,\"seed\":24,\"at\":4,$kit}"; sleep 1; touch "$STAGE/home/ask1"; take needs-you "" 5
}
title() { begin 100 42 '{"mode":"title","level":5,"seed":4,"at":4}'; take title alone; }

# A squarer window, for the picture that links show.
square() { begin 104 52 "{\"mode\":\"fly\",\"level\":4,\"seed\":6,\"at\":7.9,\"boss\":true,$kit}"; take square alone; }

if [ $# = 0 ]; then wide; title; square; else for part; do $part; done; fi
