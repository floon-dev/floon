#!/usr/bin/env bash
# Fails a release whose protocol changed since the previous release while
# neither PROTOCOL_VERSION nor PROTOCOL_REVISION was raised: the apps, in
# repositories of their own, decide by these numbers what floon understands.
#
# Changed descriptions alone do not count. Needs jq.
#
#   scripts/check-protocol.sh v0.2.0
set -euo pipefail

tag="${1:?usage: $0 <tag>}"
previous=$(git describe --tags --abbrev=0 "$tag^" 2>/dev/null || true)
if [ -z "$previous" ]; then
  exit 0
fi
# The schemas at a tag, without their descriptions and summaries: a comment
# put right changes nothing apps rely on. A field with such a name is an
# object there, not text, and stays.
schemas() {
  local file files
  files=$(git ls-tree -r --name-only "$1" -- crates/protocol/schema)
  for file in $files; do
    echo "$file"
    git show "$1:$file" | jq -S 'walk(if type == "object" then with_entries(select((.key | IN("description", "summary") | not) or (.value | type) != "string")) else . end)'
  done
}
before=$(schemas "$previous")
after=$(schemas "$tag")
if [ "$before" = "$after" ]; then
  exit 0
fi
numbers() {
  git show "$1:crates/protocol/src/wire.rs" | grep -E '^pub const PROTOCOL_(VERSION|REVISION):' || true
}
if [ "$(numbers "$previous")" = "$(numbers "$tag")" ]; then
  echo "::error::the protocol changed since $previous: raise PROTOCOL_REVISION (an addition) or PROTOCOL_VERSION (a change that breaks clients) in crates/protocol/src/wire.rs"
  exit 1
fi
