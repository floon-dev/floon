# What lives where

floon is to run as a service that any interface connects to: the terminal
interface, the phone, later a desktop or web app. This is where each part
is today, and what is still to move. The crates and the
protocol itself are in [`protocol.md`](protocol.md).

## The rule

Whatever another interface could ever use belongs in the service, even if
only one interface uses it today. An interface shows it and sends
commands. Who may use it is a permission (`crates/protocol/src/rights.rs`),
closed at first for phones and guests, and opened on purpose.

Every command needs one `Right`. A client has a `Permit`: whose it is, and
its rights. The engine asks for the permit and nothing else about a
client, so a new kind of client is a new set of rights. Who may send what
is kept in `crates/protocol/tests/rights.txt`: a test fails when it
changes.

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

## To move

At the wrong place: another interface cannot reach it, or it breaks once
the service runs without the terminal interface or on another computer.

- [x] **Startup:** in `service`; `cli` opens the terminal interface on it
- [x] **Devices** (`remote`): pairing, allowing, pausing and removing are
  `Command::Device`, how they are is `Event::Devices`; the engine passes
  both on, to and from the part that serves them. Such a part holds a
  `PartServer`; the engine keeps nothing of it (`engine/src/parts.rs`)
- [x] **Joining others' sessions** (`guest`), and pairing with another
  computer: `Command::Visit` and `Event::Visits`. Their screens are apart
  from floon's own terminals (`Started::visited`), which its devices may
  watch
- [x] **The service's settings:** `service` reads and follows its own part
  of `config.toml`: the screenshots folder, the relay and updates. Keys,
  icons, animations and the editor are the interface's, in the same file
- [x] **Updates** (`update`): a part of `service`, asked with
  `Command::Update`, told with `Event::Updates`
- [x] **Whether the user is at the computer:** every interface says how its
  window is used (`Command::WindowUse`); the engine works it out for all of
  them, and `remote` holds back notifications to phones meanwhile
- [x] **Changes to a table not submitted:** the engine holds them for each
  table's tab (`engine/src/table_edits.rs`), in memory: they last as long
  as the service runs. An interface makes each edit to its own copy at
  once and asks for the same (`hold`); the rules both follow are
  `protocol::edits`. `submit` makes what the engine holds
- [x] **Reading the service's disk** from the terminal interface: whether
  a folder is there, whether a file is text and a screenshot's picture,
  scaled, are `Command::Disk`; where a project's link leads is in the
  activity. The home folder, `~` in paths, is still the interface's own:
  the same while both run as the same user on one computer

## Opened

Once refused to every client except the terminal interface in floon's own
process, now to every one that is not floon's own interface, whatever
process that runs in: databases and the tabs of tables and consoles,
session sync, asking about the disk, stopping and updating floon, managing
devices, saying that the user is at the computer, and joining others'
sessions. The user's phones and guests may do what they always could
(`protocol/tests/rights.txt`).

## To build

- [x] A local connection, beside the relay: `service/src/socket.rs` and
  `client/src/socket.rs`, around the same `engine::WireClient`
- [x] A permit for the owner's interface, with full rights
  (`Permit::INTERFACE`), whatever process it runs in
- [ ] A rule for several interfaces at once: a terminal has one size and
  one scroll position for all, and only the terminal interface's view is
  saved. Of others' sessions, the screens watched are those the last
  interface asked for
- [ ] A table's rows read again by the other interfaces that show it, once
  one submitted changes: they are told the changes are no longer held, not
  that the rows are others now
- [x] The screenshots listed so far, and what went wrong as floon started
  (`Event::Problem`), for an interface that connects later
- [x] The screens of others' sessions on the wire
  (`ServerMessage::VisitedScreen`)
- [x] A path that is not UTF-8 cannot be said in JSON, or saved: a terminal
  in such a folder counts as in the nearest above it
- [ ] Reading and saving a file's contents, for interfaces with an editor
  of their own
- [x] **Database requests on the wire:** each names itself in `request`,
  as git's do. `protocol/tests/round_trip.rs` sends every form of every
  message through its JSON
- [x] **Keys right after a change of pane:** an interface that asked for
  another pane takes no input until the engine answered
  `Command::Settle`, so what is typed next goes to the new pane

## The interface's own

Drawing, themes, icons, animations, keys and mouse, menus, dialogs, text
selection, the clipboard, showing desktop notifications, opening the
browser, and where its lists are scrolled to.
