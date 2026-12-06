<p align="center">
  <img src="assets/icon/floon.svg" width="128" height="128" alt="floon">
</p>

<h1 align="center">floon</h1>

<p align="center"><i>Keep all your agents afloat.</i></p>

Terminal workspace for coding agents: projects, tabs and split terminals in
one window, restored exactly as you left them. Everything works with the
mouse; keyboard shortcuts are optional.

## Install

Linux and macOS (x86_64 and ARM):

```sh
curl -fsSL https://floon.dev/install | bash
```

The script verifies the download's SHA-256 checksum and installs to
`~/.local/bin` (change with `FLOON_INSTALL_DIR`; pick a version with
`FLOON_VERSION`). It then offers floon's icon font (70 KB of Octicons), which
gives the buttons sharp icons; your terminal keeps its own font for all text.
On Linux it also adds a small fontconfig rule (`~/.config/fontconfig/conf.d/50-floon-icons.conf`)
so these icons win over other fonts with symbols at the same code points.
Answer ahead with `FLOON_INSTALL_FONT=yes` or `no`, or later run
`floon font install` (`floon font remove` takes it away).

On a desktop the script also offers to add floon to your apps, with its
icon, so it starts from the app grid in your default terminal; on GNOME
(e.g. Ubuntu) it can pin it to the dock as well. Answer ahead with
`FLOON_ADD_LAUNCHER` and `FLOON_PIN_DOCK`, or later run
`floon launcher install [--pin]` (`floon launcher remove` takes it away).
Release archives also carry build provenance attestations:
`gh attestation verify <archive> --repo floon-dev/floon`.

floon was called nestr before. Its first start under the new name takes
over nestr's configuration, saved workspace, icon font and launcher entry.

## Use

Run `floon`. Then:

- **Split** a terminal with the buttons in its header, **resize** by dragging
  any divider or panel edge.
- **Tabs and projects**: `+` creates one, double-click renames, right-click
  opens a menu (color, collapse, close, remove; for a project also the
  folder, e.g. after you renamed it). Hover a project to see its folder.
- **Files** of the tab's folders are in the panel on the right: double-click
  opens a file in the editor, right-click creates, renames or deletes (to the
  trash). With the tree clicked, the arrows move, `F2` renames and `Del`
  deletes. Typing there (or in the search field above it) finds files by
  name in all folders, folded or not: `vfi` finds `src/views/files.rs`;
  Enter opens the best match, Esc goes back to the tree.
- **Git** is the panel's second tab: what changed in the tab's repositories,
  grouped into merge conflicts, changes and unversioned files, with the branch
  on top and its commits to pull (↓) and to push (↑); repositories are fetched
  every few minutes. Double-click or Enter shows a file's diff, with the
  changed words lit up and unchanged runs folded; F7 jumps from change to
  change. F4 opens it.
  Tick files (Space) and type a message to **commit** them (Alt+Enter);
  **Update** fetches and brings in incoming commits; **Push** shows the
  commits and their diffs before sending them. floon only does what is safe:
  it never forces, stashes or discards anything, refuses an update that would
  conflict or overwrite your changes, and leaves detached heads and merges or
  rebases in progress to your git tool.
- **Select** text with the mouse to copy it. In programs that use the mouse
  themselves, hold Shift to select.
- **Open tabs** with `alt+n` or "+". **Split** the active terminal with
  `alt+r` (to the right) or `alt+d` (downwards), and **close** it with
  `alt+w`; closing the last one closes its tab. Closing asks first while
  something still runs. **Move** between split terminals with `alt` and
  the arrow keys; where there is no terminal that way, the key goes to the
  terminal, e.g. to jump between words.
- **Switch tabs** with `ctrl+space`: it goes back to the tab shown before in
  the same project, so pressing it again goes back and forth. Press it again
  quickly to go further back through a list of the tabs, latest first; the
  tab is chosen after a short pause or with Enter, and Esc goes back.
- **Show or hide the side panels** with the arrow at the top of each, or
  `ctrl+shift+left` (projects), `ctrl+shift+right` (files and git) and
  `ctrl+shift+up` (both). Plain `ctrl+left` and `ctrl+right` stay with your
  terminals, to jump between words.
- **Screenshots** you take while floon runs show as small pictures at the
  bottom right: a click pastes one into the active terminal, as dropping its
  file there would, so Claude Code attaches it as an image. Click several to
  paste them all. The list opens by itself when you take a screenshot and
  never takes the keyboard; hide or show it with `alt+s` or the button in
  the status bar, right-click one to open or remove it. floon finds the
  screenshot folder by itself: your pictures folder and the folders in it
  on Linux (e.g. `~/Pictures/Screenshots`), the folder set in the
  Screenshot app on macOS. Pictures are sharp in terminals that show images
  (kitty, Ghostty, WezTerm, iTerm2, sixel terminals), and drawn with blocks
  elsewhere.
- **Shortcuts** in the status bar lists every keyboard shortcut.
- **Quit** with the button in the status bar or `ctrl+q`. Layout, folders and
  names are saved and restored on the next start.

## Update

floon looks for a new version each time it starts and installs it in the
background; the status bar at the bottom shows how far it got, and once it
is installed, that a restart brings it in. `floon update` installs the
latest release by hand.

## Configuration

`floon config path` prints where the configuration file lives;
`floon config schema` prints its JSON schema. Changes apply immediately.

```toml
[ui]
animations = true        # always off over SSH
icons = "auto"           # "auto": the icon font if installed; "icons"; "unicode"
notifications = true     # desktop notification when an agent needs you or is done
editor = "nano"          # opens files from the file browser, e.g. "micro"

[keys]
quit = "ctrl+q"          # "" disables the shortcut
switch_tab = "ctrl+space" # back to the tab shown before
new_tab = "alt+n"        # a new tab, like "+"
split_right = "alt+r"    # split the active terminal to the right
split_down = "alt+d"     # split the active terminal downwards
close_terminal = "alt+w" # close the active terminal; the last one closes its tab
focus_left = "alt+left"  # move to the split terminal on the left (likewise
focus_right = "alt+right" # right, up and down); without one there, the key
focus_up = "alt+up"      # goes to the terminal
focus_down = "alt+down"
toggle_left = "ctrl+shift+left"   # show or hide the left panel
toggle_right = "ctrl+shift+right" # show or hide the right panel
toggle_sides = "ctrl+shift+up"    # hide both side panels, or show them again
screenshots = "alt+s"    # show or hide the screenshots to paste

[screenshots]
folder = ""              # where screenshots are saved; "" finds it by itself

[updates]
check = true             # look for a new version on every start
auto_install = true      # install it in the background (runs from the next start)
```

`FLOON_NO_SELF_UPDATE=1` disables self-updates.

## Build from source

Requires Rust (pinned in `rust-toolchain.toml`) and Zig 0.15 for the
terminal emulation core ([mise](https://mise.jdx.dev) installs it from
`mise.toml`):

```sh
mise install
cargo build --release
```

## Other interfaces

A mobile and a desktop app are planned, in repositories of their own.
They talk to floon through its protocol: see
[docs/protocol.md](docs/protocol.md).

## License

MIT — see [LICENSE](LICENSE).
