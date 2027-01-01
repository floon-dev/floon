#!/usr/bin/env bash
# Prints the notes of a release: docs/release-notes/X.Y.Z.md, and a link to
# its commits. Fails where they are missing or not written as
# docs/develop/release-notes.md says: the release workflow runs it before it
# builds. Works before the tag is made, too; needs the tags of before.
#
#   scripts/release-notes.sh v0.2.0
set -euo pipefail

tag=${1:?usage: release-notes.sh <tag>}
repository=${GITHUB_REPOSITORY:-floon-dev/floon}
cd "$(dirname "$0")/.."
notes="docs/release-notes/${tag#v}.md"

fail() {
  echo "${GITHUB_ACTIONS:+::error::}$1 See docs/develop/release-notes.md." >&2
  exit 1
}

[ -f "$notes" ] || fail "$tag has no notes: write them into $notes."
grep -q '^- ' "$notes" || fail "$notes says nothing: each thing that is new is a line that begins with \"- \"."
if other=$(grep -n -v -e '^- ' -e '^[[:space:]]*$' "$notes"); then
  fail "$notes has more than lines that begin with \"- \": ${other%%$'\n'*}."
fi

before=HEAD
if git rev-parse --quiet --verify "refs/tags/$tag" >/dev/null; then
  before="$tag^"
fi
previous=$(git describe --tags --abbrev=0 --match 'v*.*.*' "$before" 2>/dev/null || true)

cat "$notes"
if [ -n "$previous" ]; then
  echo
  echo "**Full changelog**: https://github.com/$repository/compare/$previous...$tag"
fi
