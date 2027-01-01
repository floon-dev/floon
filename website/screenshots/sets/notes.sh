#!/bin/bash
# The pictures of Notes: an agent beside the note it works with, lines about
# to be sent to an agent, and all notes.
export SET=notes; source "$(dirname "$0")/../env.sh"; cd "$SHOTS" || exit 1
k() { ./keys.py "$@"; }
note() { AT="$STAGE/home/shop" ./cli.sh plugin run notes "$@"; }
./prepare.sh 150 38 || exit 1
./cli.sh plugin add "$PLUGINS_AT/floon-plugin-notes" --yes; sleep 1
k click 60 10 , text "claude --resume 7d2c9a4e-31b5-4f0a-8c6d-5e1f0b9a2d73" , key enter , wait 6
k click 105 6 , wait 1 , drag 104 10 143 11 , wait .5 , key alt+enter , wait 1; ./shot.py send --ruler
k key esc , wait .4 , click 102 14 , wait .4 , click 70 34 , wait .4
note "done" Checkout "Free shipping from 50 €"
note "done" Checkout "Keep the discount code after a reload"
note add Checkout "- [ ] Show the delivery date in the cart
- [ ] Test an order with two addresses"
k move 70 37 , wait 1; ./shot.py window --ruler
k click 105 3 , wait .8 , click 70 34 , wait .4
note add Newsletter "- [ ] A line about free shipping"
k move 70 37 , wait 1; ./shot.py list --ruler
