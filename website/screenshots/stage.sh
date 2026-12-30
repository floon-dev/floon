#!/bin/bash
# Starts or stops the hidden display with the terminal that runs floon.
#   stage.sh start [columns rows]   stage.sh stop   stage.sh status
# SET says which set of pictures it is for: see env.sh.
source "$(dirname "$0")/env.sh"
RUN="$STAGE/run"
mkdir -p "$RUN" "$STAGE/rt" "$STAGE/bin" "$STAGE/raw" && chmod 700 "$RUN" "$STAGE/rt"

look() {  # Settings of the terminal, kept in the staged home.
  env -i HOME="$STAGE/home" PATH=/usr/bin:/bin GSETTINGS_BACKEND=keyfile gsettings "$@"
}

case "$1" in
start)
  if ! kill -0 "$(cat "$RUN/xvfb.pid" 2>/dev/null)" 2>/dev/null; then
    Xvfb "$SHOTS_DISPLAY" -screen 0 3600x2400x24 -nolisten tcp >/dev/null 2>&1 &
    echo $! > "$RUN/xvfb.pid"
    sleep 1
  fi
  look set org.gnome.Ptyxis default-columns "${2:-156}"
  look set org.gnome.Ptyxis default-rows "${3:-44}"
  if ! cmp -s "$FLOON" "$STAGE/bin/floon" || [ -L "$STAGE/bin/floon" ]; then rm -f "$STAGE/bin/floon"; cp "$FLOON" "$STAGE/bin/floon"; fi
  if ! kill -0 "$(cat "$RUN/stand-in.pid" 2>/dev/null)" 2>/dev/null; then
    "$SHOTS/stand-in.py" "$STAND_IN" > "$RUN/stand-in.log" 2>&1 &
    echo $! > "$RUN/stand-in.pid"
  fi
  # The terminal has your own folder for sockets, which it needs to start;
  # floon in it has the stage's, see env.sh.
  rm -f "$RUN/keys" "$RUN/keys.size"; mkfifo "$RUN/keys"
  env -i HOME="$STAGE/home" PATH="$PATH" LANG=C.UTF-8 DISPLAY="$SHOTS_DISPLAY" SET="$SET" ${STAGE_TZ:+STAGE_TZ="$STAGE_TZ"} \
    GDK_BACKEND=x11 GDK_SCALE=2 GSETTINGS_BACKEND=keyfile GSK_RENDERER="${RENDER:-gl}" \
    XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
    dbus-run-session -- ptyxis -s -- "$SHOTS/enter.sh" > "$RUN/ptyxis.log" 2>&1 &
  echo $! > "$RUN/ptyxis.pid"
  ;;
stop)
  for name in ptyxis stand-in xvfb; do
    kill "$(cat "$RUN/$name.pid" 2>/dev/null)" 2>/dev/null
    rm -f "$RUN/$name.pid"
  done
  # The terminal's own D-Bus session starts helpers that outlive it, and
  # each holds file watchers: left behind, they use up the system's limit
  # after a few starts, and floon can no longer watch folders. Everything
  # that runs with the staged home belongs to the stage, so it ends here.
  sleep 1
  for environ in /proc/[0-9]*/environ; do
    if grep -qzxF "HOME=$STAGE/home" "$environ" 2>/dev/null; then
      pid=${environ#/proc/}
      kill "${pid%/environ}" 2>/dev/null
    fi
  done
  ;;
status)
  for name in ptyxis xvfb; do
    kill -0 "$(cat "$RUN/$name.pid" 2>/dev/null)" 2>/dev/null && echo "$name runs" || echo "$name is down"
  done
  ;;
look) shift; look "$@" ;;
*) echo "usage: stage.sh start [columns rows] | stop | status | look <gsettings arguments>"; exit 2 ;;
esac
