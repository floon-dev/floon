#!/usr/bin/env bash
# Installs the latest release:
#
#   curl -fsSL https://jamsouf.github.io/floon/install | bash
#
# Environment:
#   FLOON_VERSION       version to install, e.g. 0.2.0 (default: latest)
#   FLOON_INSTALL_DIR   target folder (default: ~/.local/bin)
#   FLOON_DOWNLOAD_URL  folder holding the release files, instead of GitHub
#                       (https:// or, for local tests, file://)
#   FLOON_INSTALL_FONT  yes or no: whether to install the icon font, instead
#                       of asking (without a terminal to ask, it is skipped)
#   FLOON_ADD_LAUNCHER  yes or no: whether to add floon to the desktop's apps
#                       (app grid, Applications), instead of asking
#   FLOON_PIN_DOCK      yes or no: whether to pin it to the GNOME dock too
#
# Everything runs inside main(), so a partially downloaded script does nothing.

set -eu

# Product identity; keep in sync with crates/meta and crates/cli/Cargo.toml.
APP="floon"
REPO="jamsouf/floon"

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

agreed() { # answer
    case "$1" in
        "" | [Yy] | [Yy][Ee][Ss]) return 0 ;;
        *) return 1 ;;
    esac
}

# Asks a yes-or-no question on the terminal; the answer is in $answer.
# Without a terminal the answer is "no".
ask() { # question
    if ! (: </dev/tty) 2>/dev/null; then
        answer="no"
        return
    fi
    printf '%s [Y/n] ' "$1"
    read -r answer </dev/tty || answer=""
}

# Whether this machine has a desktop to add an app to: not over SSH, and
# on Linux a graphical session.
has_desktop() {
    [ -z "${SSH_CONNECTION:-}" ] || return 1
    case "$(uname -s)" in
        Darwin) return 0 ;;
    esac
    [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}${XDG_CURRENT_DESKTOP:-}" ]
}

# Whether the desktop has a GNOME dock (Ubuntu's dock is GNOME's).
has_dock() {
    command -v gsettings >/dev/null 2>&1 \
        && gsettings get org.gnome.shell favorite-apps >/dev/null 2>&1
}

# Offers an entry among the desktop's apps, with the app icon, and on GNOME
# a place in the dock. It opens floon in the default terminal.
install_launcher() { # executable launcher-answer pin-answer
    has_desktop || return 0
    answer=$2
    if [ -z "$answer" ]; then
        say ""
        ask "Add $APP to your apps, to start it from the app grid?"
    fi
    if ! agreed "$answer"; then
        say "Skipped; add it later with: $APP launcher install"
        return
    fi
    pin=""
    if has_dock; then
        answer=$3
        [ -n "$answer" ] || ask "Pin $APP to the dock as well?"
        agreed "$answer" && pin="--pin"
    fi
    # shellcheck disable=SC2086
    "$1" launcher install $pin || say "The launcher could not be added; try: $APP launcher install"
}

main() {
    prefix=$(printf '%s' "$APP" | tr '[:lower:]' '[:upper:]')
    eval "version=\${${prefix}_VERSION:-}"
    eval "install_dir=\${${prefix}_INSTALL_DIR:-$HOME/.local/bin}"
    eval "base=\${${prefix}_DOWNLOAD_URL:-}"
    eval "font=\${${prefix}_INSTALL_FONT:-}"
    eval "launcher=\${${prefix}_ADD_LAUNCHER:-}"
    eval "dock=\${${prefix}_PIN_DOCK:-}"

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
    install_launcher "$install_dir/$APP" "$launcher" "$dock"
    say ""
    case ":$PATH:" in
        *":$install_dir:"*) say "Run '$APP' to start." ;;
        *) say "Add $install_dir to your PATH, e.g.:" \
            && say "  echo 'export PATH=\"$install_dir:\$PATH\"' >> ~/.profile" ;;
    esac
}

main "$@"
