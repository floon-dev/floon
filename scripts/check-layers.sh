#!/usr/bin/env bash
# Fails when an interface reaches into the service: it knows floon by
# `client` and the crates of plain data alone, also through another crate.
# So it works the same in the service's process and in one of its own.
#
#   scripts/check-layers.sh
set -euo pipefail
cd "$(dirname "$0")/.."

interfaces="client tui"
core="database engine guest plugins remote service stats store sync term update"
failed=0
for interface in $interfaces; do
  reached=$(cargo tree --locked -p "$interface" -e normal --target all --prefix none --format '{p}' |
    cut -d' ' -f1 | sort -u)
  for crate in $core; do
    if grep -qx "$crate" <<<"$reached"; then
      echo "$interface must not depend on $crate:"
      cargo tree --locked -p "$interface" -e normal --target all -i "$crate" --depth 3
      failed=1
    fi
  done
done
exit $failed
