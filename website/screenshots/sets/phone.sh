#!/bin/bash
# The stage for the phone app's pictures: floon with agents for the app to
# show. The pictures are taken in an Android emulator, see README.md.
#   sets/phone.sh            starts it
#   sets/phone.sh agents     three agents and one that asks, for the list
#   sets/phone.sh app        opens the app afresh in the running emulator, on a
#                            development build; Metro serves it on 8082
#   sets/phone.sh pair       pairs the app: it is open on its start page
#   sets/phone.sh shot agents        the picture phone/phone-agents.png
#   sets/phone.sh total      the conversation about the cart's total
export SET=phone; source "$(dirname "$0")/../env.sh"; cd "$SHOTS" || exit 1
k() { ./keys.py "$@"; }
session() { python3 -c "import json;print(json.load(open('$STAGE/run/sessions.json'))['$1'])"; }

case "$1" in
"")
  # The relay, unless one runs: floon and the app meet there.
  if ! (exec 3<>/dev/tcp/127.0.0.1/8797) 2>/dev/null; then
    RELAY="$REPO/target/release/floon-relay"
    [ -x "$RELAY" ] || { echo "first: cargo build --release -p relay" >&2; exit 1; }
    mkdir -p "$STAGE/run"; setsid "$RELAY" --listen 127.0.0.1:8797 > "$STAGE/relay.log" 2>&1 < /dev/null &
    echo $! > "$STAGE/relay.pid"
  fi
  ./prepare.sh 160 42 ;;
app)
  ADB="${ANDROID_HOME:-$HOME/Android/Sdk}/platform-tools/adb"; APP=dev.floon.app
  "$ADB" reverse tcp:8082 tcp:8082 >/dev/null; "$ADB" reverse tcp:8797 tcp:8797 >/dev/null
  "$ADB" shell pm clear $APP >/dev/null
  for right in CAMERA POST_NOTIFICATIONS; do "$ADB" shell pm grant $APP android.permission.$right; done
  # Without this it asks for its code on 8081, often another project's.
  "$ADB" shell "run-as $APP sh -c 'mkdir -p shared_prefs; echo \"<map><string name=\\\"debug_http_host\\\">localhost:8082</string></map>\" > shared_prefs/${APP}_preferences.xml'"
  ./phone.py demo
  "$ADB" shell am start -n $APP/.MainActivity >/dev/null
  ./phone.py wait "Pair with your computer" ;;
pair)
  LOG="$STAGE/pair.log"; : > "$LOG"
  (for _ in $(seq 200); do grep -q 'Its code' "$LOG" && break; sleep .3; done; echo y) | ./cli.sh device add > "$LOG" 2>&1 &
  for _ in $(seq 40); do grep -q 'pair#' "$LOG" && break; sleep .25; done
  # The camera's scanner opens on its own: BACK closes it.
  ./phone.py tap "Pair with your computer" , sleep 3 , key BACK , sleep 1 , tap "Paste a pairing link instead" , sleep 1 \
    , type "$(grep -o 'https://floon.dev/pair#[^ ]*' "$LOG")" , key ENTER
  wait
  # The computer's name, as the app shows it.
  ./phone.py tap Done , sleep 1 , tap "Agents" , sleep 1.5 , tap Settings , sleep 1 , tap ", Connected" , sleep 1 , tap Name , sleep 1 \
    , key MOVE_END $(printf ', key DEL %.0s' $(seq 24)) , type laptop , key ENTER , sleep .5 , key BACK , sleep .5 , key BACK ;;
agents)
  k click 60 10 , text "claude -n 'Cart page discount code field' --resume $(session form)" , key enter \
    , click 14 8 , wait 1 , text "claude -n 'Orders route rate limiting' --resume $(session limit)" , key enter \
    , click 14 10 , wait 1 , text "claude -n 'Discount codes in orders guide' --resume $(session guide)" , key enter \
    , click 14 5 , wait 1 , text "claude -n 'Checkout delivery choice'" , key enter , wait 4
  k text "Add a delivery choice to the checkout. Ask me what is not clear." , wait .3 , key enter \
    , click 14 8 , wait .8 , text "Now limit each API key to 60 requests a minute." , wait .3 , key enter , wait .8 ;;
total) k click 14 4 , wait .6 , click 14 6 , wait 1 , text "claude --resume $(session total)" , key enter , wait 4 ;;
shot)
  # Some of each: the dot of a working agent fades in and out, and the
  # clearest is kept.
  for i in 1 2 3 4 5; do ./phone.py shot "$STAGE/raw/$i.png"; sleep .25; done
  python3 - "$STAGE/raw" "phone/phone-$2.png" <<'PY'
import sys
from PIL import Image, ImageStat
raw, out = sys.argv[1:]
shots = [Image.open(f"{raw}/{i}.png").convert("RGB") for i in range(1, 6)]
min(shots, key=lambda shot: sum(ImageStat.Stat(shot.crop((900, 2100, 1080, 2340))).sum)).save(out)
PY
  ;;
esac
