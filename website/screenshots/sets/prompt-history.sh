#!/bin/bash
# Prompt History's pictures: an answer with its headings, a prompt with what
# came of it, and a search.
export SET=prompt-history; source "$(dirname "$0")/../env.sh"; cd "$SHOTS" || exit 1
k() { ./keys.py "$@"; }
./prepare.sh 156 39 || exit 1
./cli.sh plugin add "$PLUGINS_AT/floon-plugin-prompt-history" --yes; sleep .5
k click 60 10 , text "claude --resume 5b0f3c1e-7a52-4c1b-9d6e-0a4d1f2e8c77" , key enter , wait 6
k click 122 14 , wait 1.5 , move 70 38 , wait .5; ./shot.py window --ruler
k click 122 12 , wait 1.5 , move 70 38 , wait .5; ./shot.py step --ruler
k click 118 3 , text test , wait 1.2 , move 70 38 , wait .5; ./shot.py search --ruler
