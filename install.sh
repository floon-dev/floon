#!/usr/bin/env bash
# Installs the latest release:
#
#   curl -fsSL https://floon.dev/install | bash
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
#   FLOON_PIN_DOCK      yes or no: whether to pin it to the dock too
#   FLOON_NO_STATS      1: do not count this install, nor anything later
#                       while it is set (https://floon.dev/privacy)
#   NO_COLOR            plain output without colors
#
# Everything runs inside main(), so a partially downloaded script does nothing.

set -eu

# Product identity; keep in sync with crates/meta and crates/cli/Cargo.toml.
APP="floon"
REPO="floon-dev/floon"
TAGLINE="The terminal workspace for coding agents"

# ── Output ───────────────────────────────────────────────────────────────
# Colors and the progress bar only on a terminal; plain lines in a log.

setup_output() {
    if [ -t 1 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-dumb}" != "dumb" ]; then
        styled=1
        esc=$(printf '\033')
        bold="$esc[1m" dim="$esc[2m" reset="$esc[0m"
        green="$esc[32m" red="$esc[31m" yellow="$esc[33m"
        case "${COLORTERM:-}" in
            truecolor | 24bit) accent="$esc[38;2;255;122;92m" ;;
            *) accent="$esc[38;5;209m" ;;
        esac
    else
        styled=0
        bold="" dim="" reset="" green="" red="" yellow="" accent=""
    fi
    case "${LC_ALL:-${LC_CTYPE:-${LANG:-}}}" in
        *UTF-8* | *utf-8* | *UTF8* | *utf8*)
            tick="✓" cross="✗" arrow="↓" ask_mark="?" bullet="◆" skip="○" full="━" empty="─"
            tl="╭" tr="╮" bl="╰" br="╯" side="│" line="─"
            spinner=(⠋ ⠙ ⠹ ⠸ ⠼ ⠴ ⠦ ⠧ ⠇ ⠏)
            ;;
        *)
            tick="+" cross="x" arrow="v" ask_mark="?" bullet="*" skip="-" full="=" empty="-"
            tl="+" tr="+" bl="+" br="+" side="|" line="-"
            spinner=('|' '/' '-' '\\')
            ;;
    esac
}

say() { printf '%s\n' "$*"; }

# A finished step: "  ✓ Label       detail".
step() { # label detail
    printf '\r%s  %s%s%s %-11s %s%s%s\n' "$(clear_line)" "$green" "$tick" "$reset" "$1" "$dim" "$2" "$reset"
}

# A step that was left out.
note() { # label detail
    printf '  %s%s%s %-11s %s%s%s\n' "$dim" "$skip" "$reset" "$1" "$dim" "$2" "$reset"
}

# A step that went wrong in a way that is not fatal.
warn() { # label detail
    printf '  %s%s%s %-11s %s\n' "$yellow" "$cross" "$reset" "$1" "$2"
}

fail() {
    if [ "${styled:-0}" = 1 ]; then clear_line >&2; fi
    printf '\n  %s%s error%s  %s\n\n' "${red:-}" "${cross:-x}" "${reset:-}" "$*" >&2
    exit 1
}

clear_line() {
    if [ "$styled" = 1 ]; then printf '\r\033[2K'; fi
}

# Text without colors, to measure it.
plain() { # text
    if [ "$styled" = 1 ]; then
        printf '%s' "$1" | sed "s/$esc\[[0-9;]*m//g"
    else
        printf '%s' "$1"
    fi
}

# Sizes in kB or MB, as people read them.
human() { # bytes
    LC_ALL=C awk -v b="$1" 'BEGIN {
        if (b >= 1048576) printf "%.1f MB", b / 1048576
        else printf "%d kB", (b + 1023) / 1024
    }'
}

# "  ↓ Downloading ━━━━━━━━━━━━━━──────────  57%  2.9 MB / 5.1 MB"
draw_progress() { # done total frame
    width=30
    if [ "$2" -gt 0 ] 2>/dev/null; then
        percent=$(($1 * 100 / $2))
        if [ "$percent" -gt 100 ]; then percent=100; fi
        filled=$((percent * width / 100))
        bar_full=$(repeat "$full" "$filled")
        bar_empty=$(repeat "$empty" $((width - filled)))
        printf '\r%s  %s%s%s Downloading %s%s%s%s%s%s %3d%%  %s%s / %s%s' "$(clear_line)" \
            "$accent" "$arrow" "$reset" "$accent" "$bar_full" "$reset" "$dim" "$bar_empty" "$reset" \
            "$percent" "$dim" "$(human "$1")" "$(human "$2")" "$reset"
    else
        frame=${spinner[$(($3 % ${#spinner[@]}))]}
        printf '\r%s  %s%s%s Downloading %s%s%s' "$(clear_line)" \
            "$accent" "$frame" "$reset" "$dim" "$(human "$1")" "$reset"
    fi
}

repeat() { # text count
    i=0 out=""
    while [ "$i" -lt "$2" ]; do out="$out$1"; i=$((i + 1)); done
    printf '%s' "$out"
}

banner() {
    say ""
    printf '  %s%s%s%s  %s·  installer%s\n' "$bold" "$accent" "$APP" "$reset" "$dim" "$reset"
    printf '  %s%s%s\n' "$dim" "$TAGLINE" "$reset"
    say ""
}

# A box around the closing lines; its width follows the longest.
box() { # lines...
    width=0
    for text in "$@"; do
        bare=$(plain "$text")
        if [ ${#bare} -gt "$width" ]; then width=${#bare}; fi
    done
    rule=$(repeat "$line" $((width + 4)))
    printf '  %s%s%s%s%s\n' "$dim" "$tl" "$rule" "$tr" "$reset"
    for text in "$@"; do
        bare=$(plain "$text")
        pad=$(repeat " " $((width - ${#bare})))
        printf '  %s%s%s  %s%s  %s%s%s\n' "$dim" "$side" "$reset" "$text" "$pad" "$dim" "$side" "$reset"
    done
    printf '  %s%s%s%s%s\n' "$dim" "$bl" "$rule" "$br" "$reset"
}

# ── Questions ────────────────────────────────────────────────────────────
# The script's input is the download, so answers come from the terminal.

agreed() { # answer
    case "$1" in
        "" | [Yy] | [Yy][Ee][Ss]) return 0 ;;
        *) return 1 ;;
    esac
}

can_ask() { (: </dev/tty) 2>/dev/null; }

# Asks a yes-or-no question; the answer is in $answer, "no" without a
# terminal to ask.
ask() { # question hint
    if ! can_ask; then
        answer="no"
        return
    fi
    printf '    %s%s%s %s %s%s%s%s[Y/n]%s ' "$accent" "$ask_mark" "$reset" "$1" "$dim" "${2:+$2 }" "$reset" "$bold" "$reset"
    read -r answer </dev/tty || answer=""
}

# A titled group of questions: "  ◆ Icon font" and lines about it.
topic() { # title description...
    say ""
    printf '  %s%s%s %s%s%s\n' "$accent" "$bullet" "$reset" "$bold" "$1" "$reset"
    shift
    for text in "$@"; do printf '    %s%s%s\n' "$dim" "$text" "$reset"; done
}

# ── Platform and download ────────────────────────────────────────────────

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

platform_name() {
    case "$(uname -s)" in
        Darwin) os="macOS" ;;
        *) os="Linux" ;;
    esac
    printf '%s · %s' "$os" "$(uname -m)"
}

fetch() { # url file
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

# What the server says about a download, after redirects: its size, and the
# version a "latest" link points to. Sets $size and $tag; empty if unknown.
probe() { # url
    size="" tag=""
    case "$1" in
        file://*)
            size=$(wc -c <"${1#file://}" | tr -d ' ')
            return
            ;;
    esac
    command -v curl >/dev/null 2>&1 || return 0
    headers=$(curl --proto '=https' --tlsv1.2 -fsSLI "$1" 2>/dev/null | tr -d '\r') || return 0
    size=$(printf '%s\n' "$headers" | awk 'tolower($1) == "content-length:" { v = $2 } END { print v }')
    tag=$(printf '%s\n' "$headers" | sed -n 's|.*/releases/download/\(v[^/]*\)/.*|\1|p' | tail -n 1)
}

# Downloads with a progress bar on a terminal.
download() { # url file label
    probe "$1"
    if [ "$styled" = 0 ]; then
        fetch "$1" "$2"
        return
    fi
    printf '\033[?25l'
    fetch "$1" "$2" &
    pid=$!
    frame=0
    while kill -0 "$pid" 2>/dev/null; do
        done_bytes=0
        if [ -f "$2" ]; then done_bytes=$(wc -c <"$2" | tr -d ' '); fi
        draw_progress "${done_bytes:-0}" "${size:-0}" "$frame"
        frame=$((frame + 1))
        sleep 0.08
    done
    status=0
    wait "$pid" || status=$?
    if [ "$status" = 0 ]; then draw_progress "${size:-0}" "${size:-0}" 0; fi
    printf '\033[?25h'
    clear_line
    return "$status"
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

# ── Extras ───────────────────────────────────────────────────────────────

# Offers the icon font, which gives the buttons sharp icons.
install_font() { # executable answer
    answer=$2
    if [ -z "$answer" ]; then
        if ! can_ask; then
            note "Icon font" "skipped · install it later with: $APP font install"
            return
        fi
        topic "Icon font" "Sharp icons for $APP's buttons, 70 KB." \
            "Your terminal keeps its own font for all text."
        ask "Install the icon font?" "(recommended)"
    fi
    if ! agreed "$answer"; then
        note "Icon font" "skipped · install it later with: $APP font install"
        return
    fi
    if output=$("$1" font install 2>&1); then
        step "Icon font" "installed · reopen your terminal to see the icons"
        font_installed=1
    else
        warn "Icon font" "could not be installed · try: $APP font install"
        printf '%s\n' "$output" | sed 's/^/      /'
    fi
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

# Whether the desktop has a dock to pin to: the Mac's, or GNOME's (Ubuntu's
# dock is GNOME's).
has_dock() {
    [ "$(uname -s)" != Darwin ] || return 0
    command -v gsettings >/dev/null 2>&1 \
        && gsettings get org.gnome.shell favorite-apps >/dev/null 2>&1
}

# Offers an entry among the desktop's apps, with the app icon, and a place in
# the dock where there is one.
install_launcher() { # executable launcher-answer pin-answer
    has_desktop || return 0
    answer=$2
    if [ -z "$answer" ] && can_ask; then
        case "$(uname -s)" in
            Darwin) topic "Apps & Dock" "Start $APP from your apps, in a window of Terminal." ;;
            *) topic "App grid & dock" "Start $APP from your apps, in its own window with its icon." ;;
        esac
        ask "Add $APP to your apps?" ""
    fi
    if ! agreed "$answer"; then
        note "Launcher" "skipped · add it later with: $APP launcher install"
        return
    fi
    pin=""
    if has_dock; then
        answer=$3
        [ -n "$answer" ] || ask "Pin it to the dock as well?" ""
        agreed "$answer" && pin="--pin"
    fi
    # shellcheck disable=SC2086
    if output=$("$1" launcher install $pin 2>&1); then
        if [ -n "$pin" ]; then
            step "Launcher" "added to your apps · pinned to the dock"
        else
            step "Launcher" "added to your apps"
        fi
    else
        warn "Launcher" "could not be added · try: $APP launcher install"
        printf '%s\n' "$output" | sed 's/^/      /'
    fi
}

# Says in a line that floon counts installs, anonymously; floon reports this
# one once it is opened. Without a terminal nobody would read it, and nothing is noted.
count_install() { # executable
    can_ask || return 0
    notice=$("$1" stats installed 2>/dev/null) || return 0
    [ -n "$notice" ] || return 0
    say ""
    say "  $dim$notice$reset"
}

# ── Main ─────────────────────────────────────────────────────────────────

main() {
    setup_output
    prefix=$(printf '%s' "$APP" | tr '[:lower:]' '[:upper:]')
    eval "version=\${${prefix}_VERSION:-}"
    eval "install_dir=\${${prefix}_INSTALL_DIR:-$HOME/.local/bin}"
    eval "base=\${${prefix}_DOWNLOAD_URL:-}"
    eval "font=\${${prefix}_INSTALL_FONT:-}"
    eval "launcher=\${${prefix}_ADD_LAUNCHER:-}"
    eval "dock=\${${prefix}_PIN_DOCK:-}"

    banner
    archive="$APP-$(target).tar.gz"
    step "Platform" "$(platform_name)"
    if [ -n "$base" ]; then
        base="${base%/}"
    elif [ -n "$version" ]; then
        base="https://github.com/$REPO/releases/download/v${version#v}"
    else
        base="https://github.com/$REPO/releases/latest/download"
    fi

    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"; if [ "${styled:-0}" = 1 ]; then printf "\033[?25h"; fi' EXIT
    trap 'exit 130' INT TERM

    download "$base/$archive" "$tmp/$archive" || fail "download failed: $base/$archive"
    fetch "$base/$archive.sha256" "$tmp/$archive.sha256" || fail "checksum download failed"
    release=${tag:-$version}
    release=${release#v}
    step "Downloaded" "${release:+$APP $release · }$(human "$(wc -c <"$tmp/$archive" | tr -d ' ')")"

    expected=$(cut -d ' ' -f 1 <"$tmp/$archive.sha256")
    actual=$(sha256 "$tmp/$archive")
    [ "$expected" = "$actual" ] || fail "checksum mismatch: the download is corrupt, nothing was installed"
    step "Verified" "SHA-256 checksum"

    tar -xzf "$tmp/$archive" -C "$tmp" "$APP"
    mkdir -p "$install_dir"
    # Replace atomically, so a running instance keeps working.
    mv -f "$tmp/$APP" "$install_dir/$APP.new"
    chmod 755 "$install_dir/$APP.new"
    mv -f "$install_dir/$APP.new" "$install_dir/$APP"
    installed=$("$install_dir/$APP" --version)
    step "Installed" "$(printf '%s' "$install_dir/$APP" | sed "s|^$HOME|~|")"

    font_installed=0
    install_font "$install_dir/$APP" "$font"
    install_launcher "$install_dir/$APP" "$launcher" "$dock"

    say ""
    run="${accent}${bold}$APP${reset}"
    case ":$PATH:" in
        *":$install_dir:"*)
            lines="$bold$installed is ready$reset|Run $run to start."
            ;;
        *)
            short=$(printf '%s' "$install_dir" | sed "s|^$HOME|\$HOME|")
            lines="$bold$installed is ready$reset|Add it to your PATH, then run $run:|${dim}echo 'export PATH=\"$short:\$PATH\"' >> ~/.profile$reset"
            ;;
    esac
    if [ "$font_installed" = 1 ]; then
        lines="$lines|${dim}Reopen your terminal for the icons.$reset"
    fi
    old_ifs=$IFS
    IFS='|'
    # shellcheck disable=SC2086
    box $lines
    IFS=$old_ifs
    count_install "$install_dir/$APP"
    say ""
}

main "$@"
