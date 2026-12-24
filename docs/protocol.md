# floon's protocol, for other user interfaces

floon has one core and several user interfaces. This repository holds the
core and the terminal interface; the mobile and the desktop app live in
repositories of their own and are **clients**: they show and control what
runs in floon on the user's computer, and never run the core themselves.
What they share with this repository is the protocol, not code.

| Repository | What it is |
|---|---|
| `floon` (this one) | The core, the terminal interface, and the protocol's source of truth |
| `floon-mobile` | The mobile app for Android and iOS, a client |
| `floon-desktop` | The desktop app, a client |

## The core and the terminal interface

| Crate | Part |
|---|---|
| `model` | The workspace (projects, tabs, splits, panes) and a view of it |
| `screen` | Terminal screens and input as plain data |
| `protocol` | Commands, events and the messages between processes |
| `engine` | Runs the terminals and watches agents, folders and git |
| `term` | Terminal emulation and processes |
| `store` | Saved state and configuration |
| `tui` | The terminal interface |
| `cli` | The `floon` program |

The terminal interface talks to the engine only through the protocol:
it connects as a client, sends `Command`s and receives `Event`s. Another
interface does the same, from another process. The engine serves several
clients at once (`crates/engine/src/clients.rs`):

- Each client has **its own view**: which project, tab and pane it shows,
  which panels are open. Its `model` event carries the workspace, which
  all share, with its own view. The terminal interface's view is the one
  saved.
- The **answers** to a request go to the client that asked; everything
  else goes to all.
- What a client may ask depends on where it runs: `shutdown` and
  `watch_screenshots` are refused from another process
  (`Command::allowed_remotely`).

## Messages

A connection carries one JSON message per line, UTF-8, in both
directions (`crates/protocol/src/wire.rs`):

```text
client → {"hello":{"protocol":2,"client":"floon-mobile","version":"1.0.0"}}
floon  → {"welcome":{"protocol":2,"revision":0,"floon":"0.2.0"}}
floon  → {"event":{"type":"model","workspace":{…},"view":{…}}}
floon  → {"event":{"type":"overview","overview":{…}}}
client → {"watch_screens":{"panes":["01M95HMPYWDYKHX7F16SGAHVFN"]}}
floon  → {"screen":{"pane":"01M95HMPYWDYKHX7F16SGAHVFN","update":{…}}}
client → {"request":{"id":7,"command":{"type":"create_project","root":"~/code/app"}}}
floon  → {"event":{"type":"error","request":7,"code":"not_a_folder","message":"…"}}
```

- The client speaks first, with `hello`. floon answers `welcome`, or
  `refused` with what needs an update (`floon_too_old`,
  `client_too_old`), and closes.
- Where the client may bring files with prompts, `welcome` says how many
  and how large (`attachments`); it offers no more.
- Then floon sends the client's `model` first, what runs (`activity`,
  `sessions`), what git does (`git_busy`) and the `overview`, then every
  change, and the `screen` of each pane the client watches.
- A client that says `sessions_on_request` in its `hello` is sent the
  saved `sessions` only while it watches them (`watch_sessions`), as the
  list is long and sent again whenever an agent works: a phone needs it
  only to start an agent. floon's own interface, and clients that do not
  say so, are sent it always.
- A watched `conversation` starts with its last 200 entries and grows
  from there; past 1000 entries, or about 2 MB, it starts again from its
  last 200, so that it stays quick to send and to show. What came before
  a client reads a page at a time (`read_earlier`, before the first
  entry it has): floon reads the session's file further back only as far
  as that page needs, and answers with `earlier`.
- A tool call says how many `images` it returned: a screenshot the agent
  took, a picture it opened. The conversation does not carry them: a
  client reads one as it shows it (`read_image`, by the call's id and the
  image's index), and floon answers with `image`, its data in base64, read
  back from the end of the session's file.
- A `folder` listing and a `git_status` go to the clients whose file
  browser shows that folder (`watch_folders`), at once when another
  client watched it before.
- The client sends `request`s: a `Command`, the same the terminal
  interface sends, with an `id` of its choice.
- Through a paired device's session, the connections of its browser to a
  project's web app travel too, as a tunnel next to the JSON messages: a
  message of the tunnel starts with a zero byte, which no JSON message
  does (`crates/remote/src/tunnel.rs`, and *Web apps* in
  [remote.md](remote.md)). A client uses it from revision 6.
- A paired device says how floon reaches it while its app is not open:
  `notifications`, with its push service's address (`push`) and whether
  the app is in the background (`away`), when it is welcomed and
  whenever that changes. While the app is away or not connected, an
  `attention` becomes a push notification, sealed to the device's key
  (*Push notifications* in [remote.md](remote.md)). A client sends it
  from revision 7.

## Requests and answers

A client numbers its requests. Events that answer one carry its id in
`request`:

| Event | Answers |
|---|---|
| `error` | a request that could not be done; `request` is absent for errors of no request |
| `git` | a `git` request: a plan to confirm, a result, a refusal |
| `files_found` | a `find_files` request; only the latest query of a client is answered |
| `taken` | a `prompt`, `answer` or `interrupt` that went to the agent, from revision 8: a client counts it as sent then, also if its connection drops right after |
| `asked` | an `ask_to_join`, from revision 10: what waits for the owner now |

`error` has a `code` to act on and a `message` to show:

| Code | Meaning |
|---|---|
| `not_found` | the project, tab or pane is gone |
| `not_a_folder` | a project's folder does not exist, or is no folder |
| `not_allowed` | not allowed from this client |
| `cannot_start` | a program could not start |
| `cannot_change_file` | a file or folder could not be made, renamed, moved or deleted |
| `cannot_save` | the workspace could not be saved |

## Sharing

From revision 10, a session (a pane) can be shared with people
([sharing.md](sharing.md)). From revision 13, only a pane running an
agent: `share` is refused with `no_agent` otherwise, and a share ends
when its agent does. While no agent runs in a shared pane, e.g. as the
owner's floon starts, its `shared` session is `waiting_for_agent`:
nothing of it reaches the guest, and what they send to it is refused
with `no_agent`. A client is the owner's or a guest's:

- **The owner's** clients see who is in which pane in the workspace
  (`people`, each pane's `share`), and get `sharing`: the open invites,
  what waits for an answer (`asks`: a join, or a guest asking to write)
  and which guests are connected. They send `share`, `cancel_invite`,
  `allow`, `deny`, `give_writing`, `take_writing`, `remove_guest` and
  `stop_sharing`. `joined` says how a join was answered.
- **A guest's** client gets no `model`, `overview`, `sessions` or folders.
  It gets `shared`: the sessions shared with it, who is in each and
  whether it writes; and `unshared` when it is out of one, with why. It
  is told the activity, attention, conversation and screen of its
  sessions only. It sends `ask_to_write`, `give_back_writing` and
  `leave`; it reads its sessions' conversations; it prompts, answers,
  stops and types only in the one it writes to. Everything else is
  refused with `not_allowed`, its message saying why (*Ask to write
  first*, *Only the owner can do that*, *Not shared with you*). A guest
  in no share any more gets an empty `shared`, and is then forgotten.
- `invite_link` and `ask_to_join` come from floon itself, from the part
  that takes the devices' connections: refused from any client.
  `share` opens at most three invites at once.

## What floon works out

Decisions every interface needs are made once, in floon, so that an app
only shows them:

- **`overview`**: each pane's and tab's status (`idle`, `ready`,
  `running`, `working`, `needs_input`) and label, the agents waiting for the user
  (`waiting`) and those working, the projects shown and how many are
  hidden. Sent to a client in another process when its overview
  changed; floon's own interface works it out from the same code.
  Hidden projects count nowhere.
- **What an agent asks** (`activity`, an agent's `question`): its text
  and answers, to show as a card with a button for each, answered with
  `answer`. Where the agent asks with a tool of its own (Claude Code's
  `AskUserQuestion`, OpenCode's `question`, Antigravity CLI's
  `ask_question`, Codex's `request_user_input_async`), floon reads the
  questions whole from the record of its session, with what each answer
  means (`descriptions`), whether several may be chosen (`several`,
  answered with `chosen`), whether the user may write an answer of their
  own (`own_answer`, answered with `own_answer`) and, where it asks
  several together, which this is (`part`); the screen tells only which
  shows. Else, as for a
  permission, floon reads it off the screen. From revision 9.
- **`attention`**: an agent started to wait for the user (`needs_you`),
  or finished a turn of at least ten seconds (`done`). Sent once, to each
  client that shows the agent's project: what an app notifies.
- **`git_busy`**: which repository runs which git operation; an app
  disables what would collide. A `commit` with `check_push` checks the
  push once the commit is made, and answers with the plan to confirm.
- **Folders**: `create_project` and `set_project_root` take `~` for the
  home folder; floon checks that the folder exists.

## Screens

A `screen` message carries what changed on a pane's screen since the last
one sent to the client (`crates/protocol/src/screen_update.rs`):

```text
{"cols":80,"rows":24,"full":false,
 "lines":[{"y":3,"runs":[{"x":0,"width":4,"text":"$ ls","fg":{"indexed":2}}]}],
 "cursor":{…},"info":{…}}
```

- `full` is true for the first screen of a pane and after a new size:
  then `lines` holds every row; else only the rows that changed, the
  others staying as they were.
- A row is runs of text in one style, from its left edge; columns after
  the last run are blank in the default colours. Colours and attributes
  left out are the defaults.
- `width` counts columns: a wide character takes two.

## Values

- Names of messages, fields and enum values are `snake_case`.
- Ids (`ProjectId`, `TabId`, `PaneId`) are ULID strings; request ids are
  numbers.
- Sets of flags are lists of names: modifier keys `["shift","ctrl"]`,
  text attributes `["bold","underline"]`.
- Paths are the computer's paths, where floon runs.
- `Event::Screen`, which tells floon's own interface to read a screen
  in floon's process, is not part of the protocol and not in the
  schemas: the `screen` message carries the update itself.

## Schemas

`crates/protocol/schema/client-message.json` and `server-message.json`
are JSON Schemas (draft 2020-12) of the two directions. The apps generate
their types from them, e.g. with
[quicktype](https://quicktype.io) for Kotlin, Swift or TypeScript, and
take them from the GitHub release of the floon they are built for: every
release carries both files.

The schemas are generated from the Rust types, and a test fails when the
checked-in ones differ. After changing the protocol:

```sh
mise run protocol-schema
```

## Versions

Two numbers in `wire.rs` say what both sides understand:

- **`PROTOCOL_VERSION`** is raised when something is removed or renamed,
  or changes its meaning. floon keeps speaking the older one for a while
  (`OLDEST_PROTOCOL_VERSION`), so that apps can be released on their own
  schedule.
- **`PROTOCOL_REVISION`** is raised with every addition: a message, a
  command, an event, an optional field, a new value of an enum (a project
  colour, a key). floon tells it in `welcome`.

What each side must do:

- **Apps read leniently.** floon may be newer than the app: an app skips
  messages, events and enum values it does not know, and ignores fields
  it does not know. Generate decoders that do; most generators have an
  option for unknown enum values.
- **Apps send only what floon knows.** An app checks the `revision` floon
  answered before it uses something added later: an older floon cannot
  read it.
- **floon answers what it cannot read** with an `error` event and keeps
  the connection.

The protocol version is not floon's version: floon 0.4 and 0.5 may well
speak the same protocol.

A release fails when its schemas differ from the previous release's while
neither number was raised (`scripts/check-protocol.sh`, run by the release
workflow). Descriptions do not count: they may change on their own.

## Not there yet

The messages, the handshake and serving several clients are there;
floon does not accept connections from other processes yet. Still to
come, with the mobile app ([remote.md](remote.md) has the plan):

1. **A background service** that runs the engine on its own, so that it
   keeps running when the terminal interface closes, and that the
   terminal interface connects to like any other.
2. **A transport**: a local socket for the desktop app; for the phone, a
   network connection with pairing (e.g. a code floon shows) and
   encryption. It turns `request`s into the engine's requests of a
   remote client, and the engine's events into messages.
3. **Screens at a pace**: the transport sends a watched pane's
   `ScreenUpdate::between` the screen it sent last and the newest, a few
   times a second at most.
4. **Terminal sizes**: a pane has one size; when a phone and the
   computer show the same pane, one of them decides it.
5. **Permissions** for remote clients beyond the commands refused today,
   e.g. a pairing that may only watch.
6. **Screenshots for others**: `screenshots` goes to every client, but
   only floon's own interface may choose the folder watched; an app would
   need its own way to see them.
