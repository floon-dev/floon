# Architecture

floon is a service that any interface connects to: the terminal interface,
the phone, and whatever comes next. An interface shows what the service
does and sends it commands.

```text
 tui ── client ──┬── in one process ──┐
                 └── socket ──────────┤
 phone, guests ── relay ── remote ────┼── engine ── terminals, agents,
                                      │             files, git, databases
 others' sessions ── relay ── guest ──┤
 plugins ── sandbox ── plugins ───────┘
```

## The rule

Whatever another interface could ever use belongs in the service, even if
only one interface uses it today. Who may use it is a permission, closed at
first for phones and guests, and opened on purpose.

An interface keeps to itself what only it can know: drawing, themes, icons,
animations, keys and mouse, menus, dialogs, text selection, the clipboard,
desktop notifications, opening the browser, and where its lists are
scrolled to.

## The crates

**Running floon**

| Crate | What it is |
|---|---|
| `cli` | The program `floon`: its arguments, the log, and which interface to open |
| `service` | floon without an interface: claims the workspace, starts the parts below, listens on the socket |
| `engine` | The work: owns the workspace and all terminals, watches agents, folders and git, carries out commands |
| `remote` | The user's devices: pairing, their sessions, notifications |
| `guest` | Others' sessions, joined; pairing with another computer |
| `plugins` | The user's [plugins](../design/plugins.md): their manifests, running them in a sandbox, TypeScript's types for them, telling agents of them |
| `update` | Finds, checks and installs new versions |
| `stats` | What floon [counts of itself](../design/stats.md): the format, and reporting it |
| `prices` | What agents' tokens cost at list prices: the list from models.dev, kept and fetched again weekly |

**What an interface builds on**

| Crate | What it is |
|---|---|
| `client` | All an interface knows of floon: a connection for commands, the events, the screens |
| `protocol` | Commands, events, rights, and the messages between processes |
| `model` | The workspace: projects, tabs, splits, panes. Plain data |
| `screen` | Terminal screens and input as plain data |
| `config` | `config.toml`, which the service and the interface each read their part of |
| `sql` | SQL as text: its statements, and what each does |
| `tui` | The terminal interface itself |

**What the service builds on**

| Crate | What it is |
|---|---|
| `term` | Programs in terminals, and terminal emulation |
| `database` | Projects' databases: finding, reading and changing them |
| `sync` | The format of [synced sessions](../design/sync.md) |
| `preview` | The proxy to a project's [web app](../design/web-apps.md) |
| `store` | What the service keeps: the saved workspace, the sync key |

**Between computers**

| Crate | What it is |
|---|---|
| `e2e` | The encryption between floon and a device: links, handshake, frames |
| `relay` | The [relay](../design/connection.md), and what travels through it |
| `stats-server` | The program `floon-stats`, which adds up what floon and the app count |

`meta` holds the product's name, paths and addresses, in one place.

An interface never reaches into the service, not even through another
crate: `scripts/check-layers.sh` fails CI if it does. In one process,
`client` hands over the commands, events and screens as they are, nothing
serialized; what carries them is a `client::Transport`.

## Who may do what

Every command needs one `Right`, and so does every event
(`crates/protocol/src/rights.rs`). Some come in two: `agents.read` hears and
reads, `agents` does the rest and includes it. A client has a `Permit`: whose it is, and
its rights. The engine asks for the permit and nothing else about a client,
so a new kind of client is a new set of rights.

| Client | Rights |
|---|---|
| floon's own interface | All |
| The owner's paired devices (`Rights::DEVICE`) | Workspace, terminals, agents, files, git, screenshots, sharing |
| A plugin | Those of its manifest that the user allowed; never devices, plugins, sync or the computer itself |
| Guests (`Rights::GUEST`) | Terminals, agents and sharing, and those only [in sessions shared with them](../design/sharing.md) |

Who may send what is kept in `crates/protocol/tests/rights.txt`: a test
fails when it changes. Events pass one place in the engine (`Outbox`): a
client hears nothing it has no right to. `WireClient::limited` gives a
client just the rights named; `crates/engine/tests/plugin.rs` runs one, a
small program in Python.

## How floon runs

`floon serve` runs the service without a window and listens; it holds the
first window's workspace, whose floon serves the user's devices. `floon`
opens its window on it, and closing that leaves all running. Without a
service, `floon` runs one in its own process, which ends with the window.
One window at a time shows a workspace
(`window_open`): a further `floon` has a workspace of its own.
`floon device`, `floon project` and `floon plugin` connect, ask and go
(`cli/src/running.rs`), to the service or to the first window, which
listens for them alone (`listen_beside_window`). A window or command whose protocol revision is not
the service's says so and does not go on.

`floon stats` says whether floon counts installs and opens, shows the last
report and the next one, and turns it on or off.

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

### The socket

An interface in another process of the same user connects to floon's
socket (`client::connect`, `service::listen`) and speaks the
[protocol](protocol.md), as phones do, with the rights of floon's own
interface. Only that user can: the socket's file is theirs alone, and both
ends check whose process the other is. Screens go out as they change, only
their changed rows, without the pause phones have between them; an
interface slow to read is sent the newest, not all.

## What the service does

### Open to every interface

- **Workspace:** projects, tabs, splits, names, colors, order; saved and
  restored
- **Terminals:** running them, input, screens, scrolling
- **Agents:** detection, status, conversations, prompts, answers,
  interrupting, going to a prompt in the terminal, saved sessions
- **Files:** the folder tree, search, create, rename, trash
- **Git:** status, diff, commit, push, update, branches, history
- **Sharing sessions:** invites, guests, who writes, web apps
- **Screenshots:** listing and dismissing them
- **Views:** each client's own active tab, [panels](../design/panels.md) and open folders

### For floon's own interface

Phones and guests have no right to these (`Rights::DEVICE`,
`Rights::GUEST`); opened to them, they would work as they are.

- **What agents did:** when they worked in a saved session, with which
  tokens, and the commits it led to ([design](../design/work.md)). Plugins
  may have the right to it
- **Databases:** connections, queries, tables, and the changes to a table
  held until they are submitted (`engine/src/table_edits.rs`), in memory:
  they last as long as the service runs. An interface makes each edit to
  its own copy at once and asks for the same; both follow
  `protocol::edits`
- **Session sync** between the user's computers
- **Devices, joined sessions, updates, plugins:** parts beside the engine, each
  served by its own crate through a `PartServer`
  (`engine/src/parts.rs`); the engine passes on what they are asked and
  how they are. New versions are looked for on start and every hour
- **The service's settings:** its part of `config.toml` (the screenshots
  folder, the relay, updates), followed as the file changes
- **The disk** as the service sees it: the folder of a project, found by a
  part of its name or by its path, or made; whether a file is text; a
  screenshot's picture
- **Whether the user is at the computer:** each interface says how its
  window is used; phones are not notified meanwhile
