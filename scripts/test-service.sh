#!/usr/bin/env bash
# Installs `floon service` for real, with the system's own service manager,
# and removes it again. For CI, on a computer that is thrown away:
#
#   scripts/test-service.sh target/debug/floon
set -euo pipefail

floon=$1
[ -n "${CI:-}" ] || { echo "only for CI: it would use your own floon" >&2; exit 1; }

runs() { "$floon" service status --json | grep -q '"running": true'; }
until_it() { # what command...
    local what=$1
    shift
    for _ in $(seq 60); do
        if "$@"; then echo "ok  $what"; return; fi
        sleep 0.5
    done
    echo "FAILED  $what" >&2
    "$floon" service logs >&2 || true
    exit 1
}
pid() { pgrep -f "floon serve" | head -1; }
another() { [ -n "$(pid)" ] && [ "$(pid)" != "$before" ] && runs; }
stopped() { ! runs; }

"$floon" service install
until_it "installed" runs
before=$(pid)
kill -9 "$before"
until_it "started again once killed" another
before=$(pid)
"$floon" service restart --force
until_it "restarted" another
"$floon" service stop --force
sleep 3
until_it "stopped, and stays so" stopped
"$floon" service start
until_it "started" runs
"$floon" service remove --force
until_it "removed" stopped
"$floon" service status --json | grep -q '"installed": false'
