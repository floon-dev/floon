#!/usr/bin/env bash
# Prints the release notes of a version tag: the commits since the tag
# before it. Used by the release workflow; needs the full history and tags.
# They stand in until they are replaced by written ones, and the website's
# changelog knows them by "## Changes": see docs/develop/release-notes.md.
#
#   scripts/release-notes.sh v0.2.0
set -euo pipefail

tag=${1:?usage: release-notes.sh <tag>}
repository=${GITHUB_REPOSITORY:-floon-dev/floon}
previous=$(git describe --tags --abbrev=0 --match 'v*.*.*' "$tag^" 2>/dev/null || true)

if [ -z "$previous" ]; then
  echo "The first release."
  exit 0
fi

echo "## Changes"
echo
git log --no-merges --format='- %s' "$previous..$tag"
echo
echo "**Full changelog**: https://github.com/$repository/compare/$previous...$tag"
