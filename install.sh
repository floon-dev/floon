#!/usr/bin/env bash
# Installs the latest release:
#
#   curl -fsSL https://jamsouf.github.io/nestr/install | bash
#
# Environment:
#   NESTR_VERSION       version to install, e.g. 0.2.0 (default: latest)
#   NESTR_INSTALL_DIR   target folder (default: ~/.local/bin)
#   NESTR_DOWNLOAD_URL  folder holding the release files, instead of GitHub
#                       (https:// or, for local tests, file://)
#   NESTR_INSTALL_FONT  yes or no: whether to install the icon font, instead
#                       of asking (without a terminal to ask, it is skipped)
#
# Everything runs inside main(), so a partially downloaded script does nothing.

set -eu

# Product identity; keep in sync with crates/meta and crates/cli/Cargo.toml.
APP="nestr"
REPO="jamsouf/nestr"

say() { printf '%s\n' "$*"; }
fail() { printf 'error: %s\n' "$*" >&2; exit 1; }

target() {
    os=$(uname -s)
    arch=$(uname -m)
    case "$arch" in
        x86_64 | amd64) arch="x86_64" ;;
        aarch64 | arm64) arch="aarch64" ;;
        *) fail "unsupported processor: $arch" ;;
    esac
    case "$os" in
        Linux) echo "$arch-unknown-linux-musl" ;;
        Darwin) echo "$arch-apple-darwin" ;;
        *) fail "unsupported system: $os (Linux and macOS are supported)" ;;
    esac
}

download() { # url file
    case "$1" in
        file://*) cp "${1#file://}" "$2" && return ;;
    esac
    if command -v curl >/dev/null 2>&1; then
        curl --proto '=https' --tlsv1.2 -fsSL "$1" -o "$2"
    elif command -v wget >/dev/null 2>&1; then
        wget -q --https-only "$1" -O "$2"
    else
        fail "curl or wget is required"
    fi
}

sha256() { # file
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | cut -d ' ' -f 1
    else
        fail "sha256sum or shasum is required to verify the download"
    fi
}

# Offers the icon font, which gives the buttons sharp icons. The script's
# input is the download, so the answer is read from the terminal itself.
install_font() { # executable answer
    answer=$2
    if [ -z "$answer" ]; then
        if ! (: </dev/tty) 2>/dev/null; then
            say "For sharp icons, install the icon font: $APP font install"
            return
        fi
        say ""
        say "$APP draws its buttons with a small icon font (70 KB). It only adds"
        say "icons; your terminal keeps its own font for everything else."
        printf 'Install the icon font? (recommended) [Y/n] '
        read -r answer </dev/tty || answer=""
    fi
    case "$answer" in
        "" | [Yy] | [Yy][Ee][Ss])
            "$1" font install || say "The icon font could not be installed; try: $APP font install"
            ;;
        *) say "Skipped; install it later with: $APP font install" ;;
    esac
}

main() {
    prefix=$(printf '%s' "$APP" | tr '[:lower:]' '[:upper:]')
    eval "version=\${${prefix}_VERSION:-}"
    eval "install_dir=\${${prefix}_INSTALL_DIR:-$HOME/.local/bin}"
    eval "base=\${${prefix}_DOWNLOAD_URL:-}"
    eval "font=\${${prefix}_INSTALL_FONT:-}"

    archive="$APP-$(target).tar.gz"
    if [ -n "$base" ]; then
        base="${base%/}"
    elif [ -n "$version" ]; then
        base="https://github.com/$REPO/releases/download/v${version#v}"
    else
        base="https://github.com/$REPO/releases/latest/download"
    fi

    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT INT TERM

    say "Downloading $archive"
    download "$base/$archive" "$tmp/$archive" || fail "download failed: $base/$archive"
    download "$base/$archive.sha256" "$tmp/$archive.sha256" || fail "checksum download failed"

    expected=$(cut -d ' ' -f 1 <"$tmp/$archive.sha256")
    actual=$(sha256 "$tmp/$archive")
    [ "$expected" = "$actual" ] || fail "checksum mismatch; the download is corrupt"

    tar -xzf "$tmp/$archive" -C "$tmp" "$APP"
    mkdir -p "$install_dir"
    # Replace atomically, so a running instance keeps working.
    mv -f "$tmp/$APP" "$install_dir/$APP.new"
    chmod 755 "$install_dir/$APP.new"
    mv -f "$install_dir/$APP.new" "$install_dir/$APP"

    say "Installed $("$install_dir/$APP" --version) to $install_dir/$APP"
    install_font "$install_dir/$APP" "$font"
    say ""
    case ":$PATH:" in
        *":$install_dir:"*) say "Run '$APP' to start." ;;
        *) say "Add $install_dir to your PATH, e.g.:" \
            && say "  echo 'export PATH=\"$install_dir:\$PATH\"' >> ~/.profile" ;;
    esac
}

main "$@"
