# floon

The terminal workspace for coding agents, in Rust: a service that runs
terminals, agents, files, git, databases and plugins, and the interfaces
that connect to it. This file is for whoever changes floon itself; the
guide to making a plugin is `docs/develop/plugins.md`.

Read before a larger change:

| What you change | Read |
|---|---|
| Anything across crates | `docs/develop/architecture.md` |
| Commands, events, rights | `docs/develop/protocol.md` |
| A feature with a page in `docs/design/` | that page: how it works, and why that way |
| The end-to-end tests | `tests/e2e/README.md` |
| What users read: floon.dev/docs | `docs/guide/` |
| A release and its notes | `docs/develop/release-notes.md` |

The Android app is a repository of its own, `floon-mobile`, checked out
next to this one.

## Rules

- **Features live in the service.** What another interface could ever use
  goes into `engine` and `protocol`, even if only one interface uses it
  today. An interface shows what the service does and sends it commands.
- **A new feature is core or a plugin**, and the user confirms which before
  you build it: [Core or plugin](#core-or-plugin).
- **Interfaces know `client` and plain data only**, never the service's
  crates: `scripts/check-layers.sh` checks it.
- **Who may use a feature is a right** (`crates/protocol/src/rights.rs`),
  closed at first for phones, guests and plugins, and opened on purpose.
- **Databases** are not shared with phones or guests, are read only until
  the user allows writing, and are written to only when the user submits.
- **All four agents:** Claude Code, Codex, OpenCode and Antigravity. What
  one agent does differently stays in its folder in
  `crates/engine/src/agents/`.
- **Linux and macOS:** what only one of them has goes behind `cfg`, with an
  answer for the other.
- **Performance first.** Send what changed, not everything; use events, not
  polling; never block drawing on the disk, the network or a process.
  Measure before and after with `tests/e2e/speed.py`.
- **Texts in the interface are short and clear:** what happens, with the
  real names of buttons and places.
- **One place for each thing.** Look for what exists before you write it
  again: `crates/tui/src/views/` has the dialogs, forms, menus and lists,
  `meta` the product's name, paths and addresses.

## Core or plugin

The core has what floon would feel incomplete without. The rest is a
plugin.

| Core | Plugin |
|---|---|
| Nearly everyone needs it, every day | Only some people want it, or it is a matter of taste |
| Works on its own | Needs someone else's service or account: GitHub, ClickUp, Slack |
| Has to work at both ends: on the phone, or for the people a session is shared with | Works on the user's own computer alone |
| A fact only floon can know well, such as what an agent does, for each of the four | What is made of such facts: statistics, reports, rules |
| Reacts to every key, or draws what plugins cannot: a diff, an SQL editor | Lists, tables, forms, marks, or a terminal program in a tab |

- **Split it where both columns fit.** The core offers the fact to every
  interface and plugin; a plugin makes something of it. Agent statistics:
  how long an agent worked, the tokens it used and what they cost at list
  prices are core, reports by task and charts a plugin.
- **When a plugin cannot do it yet,** extend what plugins can do, in a way
  others can use too, instead of building that one feature into the core.
- **In doubt, a plugin.** Moving it into the core later is easy, taking it
  out is not.

Before building a new feature, tell the user which of the two you suggest
and why, in a sentence or two, and wait for their answer. Fixing or
improving what exists needs no such question.

## Commands

Needs Rust and Zig (`mise install` gets Zig).

```sh
cargo build                     # target/debug/floon
cargo test -p engine            # one crate, while working on it
```

Before a change is done, as CI runs it:

```sh
cargo fmt --all --check
scripts/check-layers.sh
python3 website/docs_pages.py   # the guide
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Clippy runs with `pedantic`, and `unsafe` is forbidden. Fix what it finds.
Where it is wrong, use `#[expect(…, reason = "…")]`.

## Generated files

Never edit these by hand. Tests fail when they are out of date.

| File | Written by |
|---|---|
| `crates/protocol/schema/openrpc.json`, `docs/develop/protocol-reference.md`, the types plugins get | `mise run protocol-schema` |
| `docs/guide/shortcuts.md`, `settings.md` and `commands.md` | `mise run guide` |
| `crates/protocol/tests/rights.txt` | `FLOON_WRITE_RIGHTS=1 cargo test -p protocol --test rights` |

Read the diff of `rights.txt`: it says who may do what now.

## Changing the protocol

1. Raise the number in `crates/protocol/src/wire.rs`, once per release:
   `PROTOCOL_REVISION` for an addition, `PROTOCOL_VERSION` for anything an
   existing client would not understand. A release fails without it.
2. Give a new command or event its right.
3. Write the generated files again.
4. If the app needs it, run `npm run protocol` in `floon-mobile`.

## Testing it for real

Unit tests do not show how floon behaves in a terminal. After a change that
can be seen or used, run its end-to-end tests:

```sh
cargo build --release --workspace --bins --example over_socket
python3 tests/e2e/run.py
FLOON_BIN=target/release/examples/over_socket python3 tests/e2e/run.py
```

- `tests/e2e/README.md` lists the others: databases, agents, plugins, the
  service, the phone.
- A change to how floon works with agents is tested with all four
  (`agents.py`). That uses the user's sign-ins and quota: keep prompts
  small.
- Look at a changed dialog as it is drawn, in a small window too.

**Never touch the floon the user works in.** You may be running inside it.
Do not stop it, and do not run `floon` or its commands against its folders.
The end-to-end tests give each floon folders of its own; to start one by
hand, set all of these to a new folder:

```sh
d=$(mktemp -d /tmp/floon.XXXX)
HOME=$d XDG_CONFIG_HOME=$d/config XDG_DATA_HOME=$d/data XDG_STATE_HOME=$d/state target/debug/floon
```

Leave the user's agent sessions, their settings and `~/.ssh` alone. Delete
only sessions your test made.

## Docs

- `docs/guide/` is for users, and becomes floon.dev/docs. `docs/develop/` is
  for building on floon, `docs/design/` says how a feature works and why,
  `docs/roadmap.md` lists what is not built yet.
- The guide says what someone can do with floon and why, in words that stay
  true when a dialog changes: no positions, colors, lists of buttons or
  click-by-click steps, which floon shows itself. Numbers, defaults and
  options stay in the generated pages. One picture a page at most, taken
  along with the website's. A small change to the interface should need no
  change here.
- `docs/guide/README.md` lists the guide's pages: a new one goes in there, and
  is then in the menu, the search and `llms.txt`. The shortcuts, commands,
  settings and names in bold are checked against floon's.
- A change to what a page describes changes the page, in the same commit.
  Pages describe what is, not how it came to be.
- Comments say why, or what the code cannot: not what the next line does.

## Website

The sources are in `website/src`; `mise run website` builds the pages and
CSS, `mise run website-dev` serves them. A push to `main` that changes
`website/`, `install.sh` or `mise.toml` puts it online.

The pictures of floon, here, in the READMEs and on the plugins' pages, are
made by scripts, with invented data: `website/screenshots/README.md` says
how, `.claude/skills/update-pictures/SKILL.md` in which order.

## Git and releases

- Commit, push and release only when the user asks for it: "commit" does
  not mean push.
- Messages are plain sentences: a subject that says what is different now,
  then what matters about it. No attribution to an AI.
- Split a change into commits where it separates cleanly, else make one.
- The repository is public: no names, addresses, keys or paths of anyone's
  computer.
- A release is the version in `Cargo.toml`, committed to `main` with CI
  green on Linux and macOS, and then its tag `vX.Y.Z`: GitHub builds and
  publishes it.
- Every release gets written notes, never only the list of commits: they are
  what floon.dev/changelog shows. `docs/develop/release-notes.md` says how.
  They are `docs/release-notes/X.Y.Z.md`, committed with the version; without
  them the release fails. Show them to the user before the tag.
