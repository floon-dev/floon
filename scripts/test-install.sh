#!/usr/bin/env bash
# Tests install.sh end to end without a published release: builds a release
# executable, packages it exactly like the release workflow and pipes the
# installer into bash, as users do.
#
#   scripts/test-install.sh [install-dir]   (default: a temporary folder)
#
# The icon font and the launcher are skipped unless FLOON_INSTALL_FONT and
# FLOON_ADD_LAUNCHER say otherwise; "ask" asks, as for users. Nothing is
# counted, unless FLOON_NO_STATS is set to nothing. With FLOON_BIN, that
# release executable is taken instead of building one.

set -euo pipefail
cd "$(dirname "$0")/.."

app=$(cargo metadata --no-deps --format-version 1 \
    | jq -r '.packages[] | select(.name == "cli") | .targets[] | select(.kind[] == "bin") | .name')
case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) target=x86_64-unknown-linux-musl ;;
    Linux-aarch64) target=aarch64-unknown-linux-musl ;;
    Darwin-x86_64) target=x86_64-apple-darwin ;;
    Darwin-arm64) target=aarch64-apple-darwin ;;
    *) echo "unsupported platform" >&2; exit 1 ;;
esac

# Linux releases are static musl builds; build the same where cargo-zigbuild exists.
if [ -n "${FLOON_BIN:-}" ]; then
    exe=$FLOON_BIN
elif [[ $target == *musl ]] && command -v cargo-zigbuild >/dev/null; then
    cargo zigbuild --release --locked --target "$target"
    exe="target/$target/release/$app"
else
    cargo build --release --locked
    exe="target/release/$app"
fi

release=$(mktemp -d)
archive="$app-$target.tar.gz"
tar -C "$(dirname "$exe")" -czf "$release/$archive" "$app"
(cd "$release" && shasum -a 256 "$archive" >"$archive.sha256")

install_dir=${1:-$(mktemp -d)}
prefix=$(tr '[:lower:]' '[:upper:]' <<<"$app")
font_var="${prefix}_INSTALL_FONT"
launcher_var="${prefix}_ADD_LAUNCHER"
answer() { [ "${1:-no}" = ask ] && echo "" || echo "${1:-no}"; }
cat install.sh | env "${prefix}_DOWNLOAD_URL=file://$release" "${prefix}_INSTALL_DIR=$install_dir" \
    "${prefix}_NO_STATS=${FLOON_NO_STATS-1}" "$font_var=$(answer "${!font_var:-}")" "$launcher_var=$(answer "${!launcher_var:-}")" bash
rm -rf "$release"
