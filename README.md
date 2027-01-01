<h1 align="center">floon</h1>

<p align="center"><b>The terminal workspace for coding agents.</b></p>

<p align="center">
  <a href="https://floon.dev">Website</a> ·
  <a href="https://floon.dev/docs/">Docs</a> ·
  <a href="https://github.com/floon-dev/floon/releases">Releases</a> ·
  Linux and macOS · MIT licensed
</p>

<p align="center">
  <img src="assets/readme/floon.webp" alt="A balloon carries floon in a terminal window: the projects and the state of each agent, an agent session above a dev server, and the file tree">
</p>

A terminal with a new way to organize your projects, made for working with
several coding agents side by side. floon works with Claude Code, Codex,
Antigravity and OpenCode.

- **See what every agent is doing.** Each tab shows whether its agent is
  working, needs you or is done. Desktop notifications tell you when one
  needs you or has finished, and your agents' sessions come back on the next
  start.
- **Carry on from anywhere.** The
  [Android app](https://github.com/floon-dev/floon-mobile) brings your agents
  to your phone. Share a live session with a colleague, or continue it on
  your other computer. End-to-end encrypted, no account.
- **Your everyday terminal, too.** Projects, tabs and split terminals in one
  window, with your files, git and your project's database beside them.
  Everything can be clicked, and what you do all day has a keyboard shortcut.
- **Make floon yours.** [Plugins](docs/develop/plugins.md) put everything you
  work with right beside your agents, and do only what you allow. Your agent
  can build one for you.

## Install

```sh
curl -fsSL https://floon.dev/install | bash
```

Then run `floon`. It keeps itself up to date. What to do next is in
[Get started](https://floon.dev/docs/get-started).

## Without a window

```sh
floon service install   # run it in the background, on a server from boot on
floon device add        # pair a phone
floon                   # open its window; closing it leaves everything running
```

`floon service --help` tells the rest; `floon serve` runs it until Ctrl+C.

## Documentation

How to use floon: [floon.dev/docs](https://floon.dev/docs/). How it works inside,
its protocol for other interfaces, and what comes next: [docs](docs/README.md).

## Build from source

Needs Rust and Zig 0.15; [mise](https://mise.jdx.dev) installs Zig.

```sh
mise install
cargo build --release
```

## License

MIT, see [LICENSE](LICENSE).
