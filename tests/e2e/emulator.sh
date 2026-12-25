#!/usr/bin/env bash
# The phone for `phone.py`: the emulator, without a window and thrown away
# when it stops, and Metro serving the app's code from `floon-mobile`.
#
#   emulator.sh up | down
#
# The emulator `floon_pixel` must hold a development build of the app:
# `floon-mobile/scripts/dev.sh` installs it.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
out=$here/../../target/e2e
app=${FLOON_MOBILE:-$here/../../../floon-mobile}
export ANDROID_HOME=${ANDROID_HOME:-$HOME/Android/Sdk}
export PATH=$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH
mkdir -p "$out"

reader() {
  local platform tools made
  platform=$(ls -d "$ANDROID_HOME"/platforms/*/ | tail -n 1)
  tools=$(ls -d "$ANDROID_HOME"/build-tools/*/ | tail -n 1)
  made=$(mktemp -d)
  java -m jdk.compiler/com.sun.tools.javac.Main -source 11 -target 11 -nowarn \
    -cp "$platform/android.jar" -d "$made" "$here/ReadScreen.java" 2>/dev/null
  "$tools/d8" --output "$out/read.jar" --lib "$platform/android.jar" "$made/ReadScreen.class"
  rm -r "$made"
}

case ${1:-} in
  up)
    [[ $out/read.jar -nt $here/ReadScreen.java ]] || reader
    if ! adb devices | grep -q '^emulator-.*device$'; then
      setsid nohup emulator -avd floon_pixel -read-only -no-snapshot -no-window -no-audio -no-boot-anim \
        > "$out/emulator.log" 2>&1 &
      adb wait-for-device
      until [[ $(adb shell getprop sys.boot_completed 2>/dev/null) == 1* ]]; do sleep 1; done
    fi
    if ! curl -s localhost:8082/status | grep -q running; then
      (cd "$app" && setsid nohup bash -c 'echo $$ > "$1"; exec npx expo start --port 8082' _ "$out/metro.pid" \
        > "$out/metro.log" 2>&1 < /dev/null &)
      until curl -s localhost:8082/status | grep -q running; do sleep 1; done
    fi
    # The app's code, put together once before a test waits for it.
    curl -s --max-time 120 -o /dev/null "localhost:8082/index.ts.bundle?platform=android&dev=true&minify=false"
    ;;
  down)
    adb emu kill > /dev/null 2>&1 || true
    if [[ -f $out/metro.pid ]]; then
      kill -- "-$(cat "$out/metro.pid")" 2>/dev/null || true
      rm "$out/metro.pid"
    fi
    ;;
  *)
    echo "usage: emulator.sh up | down" >&2
    exit 1
    ;;
esac
