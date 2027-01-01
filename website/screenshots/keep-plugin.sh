#!/bin/bash
# Puts the pictures a plugin's set took into the plugin's folder, cut as its
# page shows them, and draws the picture that links to it show:
#   ./keep-plugin.sh github-actions|logbook|prompt-history|notes|high-floon ...
# Look at the pictures in stage/sets/<name>/raw first.
source "$(dirname "$0")/env.sh"; cd "$SHOTS" || exit 1
for name; do
  raw="$SHOTS/stage/sets/$name/raw"; to="$PLUGINS_AT/floon-plugin-$name"
  whole() { for one; do python3 cut.py "$raw/$one.png" "$to/images/$one.png" 1 1 1000 1000; done; }
  case "$name" in
  github-actions)
    whole window
    ./cut.py "$raw/window.png" "$to/images/panel.png" 112 2 159 32
    ./plugin-og.py "$to" --picture images/panel.png --width 554 ;;
  logbook)
    whole window search
    ./cut.py "$raw/task.png" "$to/images/task.png" 35 1 106 52
    ./plugin-og.py "$to" --part 580,72 --width 1440 ;;
  prompt-history)
    whole window step search
    ./cut.py "$raw/window.png" "$to/images/panel.png" 108 2 155 28
    ./plugin-og.py "$to" --picture images/step.png --part 1712,36 --width 1783 ;;
  notes)
    whole window send
    ./cut.py "$raw/send.png" "$to/images/panel.png" 100 2 149 37
    ./cut.py "$raw/list.png" "$to/images/list.png" 100 2 149 37
    ./cut.py "$raw/window.png" "$raw/note.png" 100 2 149 37
    ./cut.py "$raw/window.png" "$raw/answer.png" 32 22 97 30
    ./plugin-og.py "$to" --picture "$raw/note.png" --width 560 --card "$raw/answer.png" ;;
  high-floon)
    whole window needs-you levels tokio friday title
    ./plugin-og.py "$to" --picture "$raw/square.png" --part "${PART:-0,290}" --width "${WIDTH:-560}" ;;
  *) echo "no pictures for $name" >&2; exit 1 ;;
  esac
done
