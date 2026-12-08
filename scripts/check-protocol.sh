#!/usr/bin/env bash
# Fails a release whose protocol changed since the previous release while
# neither PROTOCOL_VERSION nor PROTOCOL_REVISION was raised: the apps, in
# repositories of their own, decide by these numbers what floon understands.
#
#   scripts/check-protocol.sh v0.2.0
set -euo pipefail

tag="${1:?usage: $0 <tag>}"
previous=$(git describe --tags --abbrev=0 "$tag^" 2>/dev/null || true)
if [ -z "$previous" ]; then
  exit 0
fi
if git diff --quiet "$previous" "$tag" -- crates/protocol/schema; then
  exit 0
fi
numbers() {
  git show "$1:crates/protocol/src/wire.rs" | grep -E '^pub const PROTOCOL_(VERSION|REVISION):' || true
}
if [ "$(numbers "$previous")" = "$(numbers "$tag")" ]; then
  echo "::error::the protocol changed since $previous: raise PROTOCOL_REVISION (an addition) or PROTOCOL_VERSION (a change that breaks clients) in crates/protocol/src/wire.rs"
  exit 1
fi
