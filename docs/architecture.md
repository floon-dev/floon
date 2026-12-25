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
| `service` | floon without an interface: claims the workspace, starts the parts below |
| `engine`, `remote`, `guest` | The work: the workspace and agents; the user's devices; sessions joined |
| `protocol`, `model` | What they say to each other, and the workspace |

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

## To open

At the right place, in the engine, but refused to every client except the
terminal interface in floon's own process.

- [ ] **Databases**, and the tabs of tables and consoles
- [ ] **Session sync**
- [ ] **Asking about the disk**
- [ ] **Stopping and updating floon**
- [ ] **Managing devices**, and saying that the user is at the computer
- [ ] **Joining others' sessions**

## To build

- [ ] A local connection, beside the relay; `engine::WireClient` does not
  care how messages travel
- [x] A permit for the owner's interface, with full rights
  (`Permit::INTERFACE`), whatever process it runs in
- [ ] A rule for several interfaces at once: a terminal has one size and
  one scroll position for all, and only the terminal interface's view is
  saved. Of others' sessions, the screens watched are those the last
  interface asked for
- [ ] A table's rows read again by the other interfaces that show it, once
  one submitted changes: they are told the changes are no longer held, not
  that the rows are others now
- [ ] The screenshots listed so far, for an interface that connects later
- [ ] The screens of others' sessions on the wire: `WireClient` sends
  floon's own
- [ ] Reading and saving a file's contents, for interfaces with an editor
  of their own
- [ ] **Database requests on the wire.** A request names itself in `type`,
  as the command around it does: as JSON, one hides the other. They need a
  name of their own, as git's have.
- [ ] **Keys right after a change of pane.** The interface learns from the
  engine which pane has the focus: a key within that time, a millisecond in
  one process, goes to the pane before. Over a socket it must not be longer.

## The interface's own

Drawing, themes, icons, animations, keys and mouse, menus, dialogs, text
selection, the clipboard, showing desktop notifications, opening the
browser, and where its lists are scrolled to.
