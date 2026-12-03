# nestr

Terminal workspace for coding agents: projects, tabs and split terminals in
one window, restored exactly as you left them. Everything works with the
mouse; keyboard shortcuts are optional.

## Install

Linux and macOS (x86_64 and ARM):

```sh
curl -fsSL https://jamsouf.github.io/nestr/install | bash
```

The script verifies the download's SHA-256 checksum and installs to
`~/.local/bin` (change with `NESTR_INSTALL_DIR`; pick a version with
`NESTR_VERSION`). It then offers nestr's icon font (70 KB of Octicons), which
gives the buttons sharp icons; your terminal keeps its own font for all text.
On Linux it also adds a small fontconfig rule (`~/.config/fontconfig/conf.d/50-nestr-icons.conf`)
so these icons win over other fonts with symbols at the same code points.
Answer ahead with `NESTR_INSTALL_FONT=yes` or `no`, or later run
`nestr font install` (`nestr font remove` takes it away). Release archives also carry build provenance attestations:
`gh attestation verify <archive> --repo jamsouf/nestr`.

## Use

Run `nestr`. Then:

- **Split** a terminal with the buttons in its header, **resize** by dragging
  any divider or panel edge.
- **Tabs and projects**: `+` creates one, double-click renames, right-click
  opens a menu (color, collapse, close, remove).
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
  commits and their diffs before sending them. nestr only does what is safe:
  it never forces, stashes or discards anything, refuses an update that would
  conflict or overwrite your changes, and leaves detached heads and merges or
  rebases in progress to your git tool.
- **Select** text with the mouse to copy it. In programs that use the mouse
  themselves, hold Shift to select.
- **Quit** with the button at the top right or `ctrl+q`. Layout, folders and
  names are saved and restored on the next start.

`nestr launcher install` adds an entry to the desktop's application launcher.

## Update

`nestr update` installs the latest release. nestr also checks for new
versions once a day in the background and shows them in the top bar.

## Configuration

`nestr config path` prints where the configuration file lives;
`nestr config schema` prints its JSON schema. Changes apply immediately.

```toml
[ui]
animations = true        # always off over SSH
icons = "auto"           # "auto": the icon font if installed; "icons"; "unicode"
notifications = true     # desktop notification when an agent needs you or is done
editor = "nano"          # opens files from the file browser, e.g. "micro"

[keys]
quit = "ctrl+q"          # "" disables the shortcut

[updates]
check = true             # daily background check
auto_install = false     # install updates automatically (used from the next start)
```

`NESTR_NO_SELF_UPDATE=1` disables self-updates.

## Build from source

Requires Rust (pinned in `rust-toolchain.toml`) and Zig 0.15 for the
terminal emulation core ([mise](https://mise.jdx.dev) installs it from
`mise.toml`):

```sh
mise install
cargo build --release
```

## License

MIT — see [LICENSE](LICENSE).
