# What lives where

floon is a service that any interface connects to: the terminal interface,
the phone, later a desktop or web app, and plugins. This is where each part
is, and what is still to build. The protocol itself is in
[`protocol.md`](protocol.md).

## The rule

Whatever another interface could ever use belongs in the service, even if
only one interface uses it today. An interface shows it and sends
commands. Who may use it is a permission (`crates/protocol/src/rights.rs`),
closed at first for phones and guests, and opened on purpose.

Every command needs one `Right`. A client has a `Permit`: whose it is, and
its rights. The engine asks for the permit and nothing else about a
client, so a new kind of client is a new set of rights. Who may send what
is kept in `crates/protocol/tests/rights.txt`: a test fails when it
changes. Every event needs a right as well (`Event::right`), and one place
in the engine lets it through or not (`Outbox`): a client hears nothing it
has no right to.

## The layers

| Crate | What it is |
|---|---|
| `cli` | The program: its arguments, the log, and which interface to open |
| `tui` | The terminal interface |
| `client` | All an interface knows of floon: a connection for commands, the events, the screens |
| `service` | floon without an interface: claims the workspace, starts the parts below |
| `engine`, `remote`, `guest` | The work: the workspace and agents; the user's devices; sessions joined |
| `protocol`, `model` | What they say to each other, and the workspace |
| `screen`, `sql`, `config`, `e2e` | Plain data and rules both sides share: screens, SQL, `config.toml`, links and encryption |

An interface never reaches into the service, not even through another
crate: `scripts/check-layers.sh` fails CI if it does. In one process,
`client` hands over the commands, events and screens as they are, nothing
serialized; what carries them is a `client::Transport`.

An interface in another process of the same user connects to floon's
socket (`client::connect`, `service::listen`) and speaks the protocol of
[protocol.md](protocol.md), as phones do, with the rights of floon's own
interface. Only that user can: the socket's file is theirs alone, and both
ends check whose process the other is. Screens go out as they change, only
their changed rows, without the pause phones have between them; an
interface slow to read is sent the newest, not all.

`floon serve` runs the service without a window and listens; it holds the
first window's workspace, whose floon serves the user's devices. `floon`
opens its window on it, and closing that leaves all running. Without a
service, `floon` runs one in its own process, which ends with the window
and does not listen. One window at a time shows a workspace
(`Refusal::WindowOpen`): a further `floon` has a workspace of its own.
`floon device` and `floon project` connect, ask and go
(`cli/src/running.rs`). A window or command whose protocol revision is not
the service's says so and does not go on.

`floon service` has the system run `floon serve` in the background
(`cli/src/background`): systemd on Linux, launchd on macOS.

- It starts at login; on a computer without a desktop, or with `--boot`,
  at boot, and goes on while no one is logged in. macOS has login only.
- It gets the `PATH`, the language and floon's folders of the shell that
  installed it: installed again after they changed, it gets the new ones.
- Ended badly, it is started again. A program in it that runs out of memory
  ends alone, not floon and its other terminals (`OOMPolicy=continue`).
- `stop`, `restart` and `remove` refuse while programs run in it, unless
  forced. An update installed waits for a restart; nothing restarts it by
  itself.

## In the core, open to other interfaces

- **Workspace:** projects, tabs, splits, names, colors, order; saved and
  restored
- **Terminals:** running them, input, screens, scrolling
- **Agents:** detection, status, conversations, prompts, answers,
  interrupting, saved sessions
- **Files:** the folder tree, search, create, rename, trash
- **Git:** status, diff, commit, push, update, branches, history
- **Sharing sessions:** invites, guests, who writes, web apps
- **Screenshots:** listing and dismissing them
- **Views:** each client's own active tab, panels and open folders

## In the core, for floon's own interface

Phones and guests have no right to these (`Rights::DEVICE`,
`Rights::GUEST`); opened to them, they would work as they are.

- **Databases:** connections, queries, tables, and the changes to a table
  held until they are submitted (`engine/src/table_edits.rs`), in memory:
  they last as long as the service runs. An interface makes each edit to
  its own copy at once and asks for the same; both follow
  `protocol::edits`
- **Session sync** between the user's computers
- **Devices, joined sessions, updates:** parts beside the engine, each
  served by its own crate through a `PartServer`
  (`engine/src/parts.rs`); the engine passes on what they are asked and
  how they are. New versions are looked for on start and every hour
- **The service's settings:** its part of `config.toml` (the screenshots
  folder, the relay, updates), followed as the file changes
- **The disk** as the service sees it: whether a folder is there, whether
  a file is text, a screenshot's picture
- **Whether the user is at the computer:** each interface says how its
  window is used; phones are not notified meanwhile

## Plugins, later

A plugin is to be a program of its own that floon starts, in any language,
speaking the protocol like every other client: `WireClient::limited` gives
it just the rights it was granted. `crates/engine/tests/plugin.rs` proves
that with a small one in Python. Still to design: how plugins are
installed, asked for their rights and started, and what they may show.

## Still to build

- [ ] A rule for several interfaces at once: a terminal has one size and
  one scroll position for all, and only the window's view is saved. Of
  others' sessions, the screens watched are those the last interface asked
  for
- [ ] A table's rows read again by the other interfaces that show it, once
  one submitted changes: they are told the changes are no longer held, not
  that the rows are others now
- [ ] Reading and saving a file's contents, for interfaces with an editor
  of their own

## The interface's own

Drawing, themes, icons, animations, keys and mouse, menus, dialogs, text
selection, the clipboard, showing desktop notifications, opening the
browser, and where its lists are scrolled to.
