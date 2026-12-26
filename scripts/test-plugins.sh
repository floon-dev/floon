#!/usr/bin/env bash
# Runs a plugin that tries all it was not allowed, in a floon of its own in
# a new folder: whether the system's sandbox holds. In CI on every system;
# tests/e2e/plugins.py tests more, on Linux.
#
#   scripts/test-plugins.sh target/debug/floon
set -euo pipefail
cd "$(dirname "$0")/.."

floon=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
# Not the system's folder for these: a socket's path has to be short.
dir=$(mktemp -d /tmp/floon-plugins.XXXXXX)
trap 'kill "$serving" 2>/dev/null; wait; rm -rf "$dir"' EXIT
serving=
export HOME=$dir XDG_CONFIG_HOME=$dir/config XDG_DATA_HOME=$dir/data XDG_STATE_HOME=$dir/state

config=$("$floon" config path)
mkdir -p "$(dirname "$config")"
printf '[updates]\ncheck = false\n\n[remote]\nrelay = "ws://127.0.0.1:9"\n' > "$config"
"$floon" serve > "$dir/serve.log" 2>&1 &
serving=$!
for _ in $(seq 60); do
    "$floon" plugin list > /dev/null 2>&1 && break
    sleep 0.5
done

plugin=$dir/troublemaker
cp -r tests/plugins/troublemaker "$plugin"
echo "not for plugins" > "$dir/secret"
failed() {
    echo "FAILED  $1" >&2
    "$floon" plugin log troublemaker >&2 || cat "$dir/serve.log" >&2
    exit 1
}
# Where the system has floon keep it.
state=$(dirname "$(find "$dir" -name state.sock)")
[ -S "$state/state.sock" ] || failed "floon has no socket to try"
jq -n --arg dir "$dir" --arg state "$state" \
    '{does: "try", project: $dir, secret: "\($dir)/secret", state: $state, port: 22}' > "$plugin/does.json"
"$floon" plugin add "$plugin" --yes || failed "it does not run"
"$floon" plugin list --json | jq -e '.[0].full_access == false' > /dev/null \
    || failed "this system does not limit plugins"
for _ in $(seq 60); do
    came=$(find "$dir" -name came.json 2>/dev/null)
    [ -n "$came" ] && jq -e . "$came" > /dev/null 2>&1 && break
    sleep 0.5
done
[ -n "$came" ] || failed "it did not finish"
jq . "$came"
jq -e '.data == "ok" and .web == "ok" and .own == "ok"' "$came" > /dev/null \
    || failed "it did not reach what it was allowed"
jq -e 'del(.data, .web, .own, .told, .rights) | all(. != "ok")' "$came" > /dev/null \
    || failed "it reached what it was not allowed"
"$floon" plugin check "$plugin"
echo "ok  plugins are limited"
