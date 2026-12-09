<p align="center">
  <img src="assets/icon/floon.svg" width="128" height="128" alt="floon">
</p>

<h1 align="center">floon</h1>

<p align="center"><b>The terminal workspace for coding agents.</b></p>

<p align="center">
  <a href="https://floon.dev">Website</a> ·
  <a href="https://github.com/floon-dev/floon/releases">Releases</a> ·
  Linux and macOS · MIT licensed
</p>

<p align="center">
  <img src="website/img/hero.webp" alt="floon with projects, tabs and split terminals, the state of each agent and the git panel">
</p>

A terminal with a new way to organize your projects, made for working with
several coding agents side by side. floon works with Claude Code, Codex,
Antigravity and OpenCode (2 or later).

- **See what every agent is doing.** Each tab shows whether its agent is
  working, needs you or is done. Desktop notifications tell you when one is
  waiting or has finished.
- **See at a glance who needs you.** The Needs you list collects every agent
  waiting for an answer, across all projects. Paste screenshots into the
  agent's terminal with a click.
- **Check their work before it ships.** The git panel shows the changes,
  with a diff view for each file, and lets you commit, push and update.
  floon never forces, stashes or discards anything.
- **Pick up exactly where you left off.** Your projects, tabs and splits come
  back on the next start. A new tab lists your agents' saved sessions, ready
  to resume.
- **Your everyday terminal, too.** Projects with colors, tabs, split
  terminals, a file tree with fast search, and your own color scheme.
  Everything can be clicked, and what you do all day has a keyboard shortcut.

## Install

```sh
curl -fsSL https://floon.dev/install | bash
```

The script downloads floon, verifies its checksum and installs it to
`~/.local/bin`, without sudo. It offers an icon font for sharp icons and a
launcher in your apps. Then run `floon`. The shortcuts button in the status
bar lists every keyboard shortcut.

floon keeps itself up to date; `floon update` updates by hand, and
`FLOON_NO_SELF_UPDATE=1` turns it off.

## Configuration

`floon config path` prints where the configuration file is, and
`floon config schema` prints every option. Changes apply right away. For
example:

```toml
[ui]
editor = "micro"         # opens files from the file tree

[keys]
new_tab = "alt+n"        # "" turns a shortcut off
```

## Build from source

Requires Rust (pinned in `rust-toolchain.toml`) and Zig 0.15 for the terminal
core; [mise](https://mise.jdx.dev) installs it from `mise.toml`.

```sh
mise install
cargo build --release
```

Other interfaces talk to floon through its [protocol](docs/protocol.md).

## License

MIT, see [LICENSE](LICENSE).
