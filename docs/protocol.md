# floon's protocol, for other user interfaces

floon has one core and several user interfaces. This repository holds the
core and the terminal interface; the mobile and the desktop app live in
repositories of their own and are **clients**: they show and control what
runs in floon on the user's computer, and never run the core themselves.
What they share with this repository is the protocol, not code.

| Repository | What it is |
|---|---|
| `floon` (this one) | The core, the terminal interface, and the protocol's source of truth |
| `floon-android` | The mobile app, a client |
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
it sends `Command`s and receives `Event`s. Another interface does the
same, from another process.

## Messages

A connection carries one JSON message per line, UTF-8, in both
directions (`crates/protocol/src/wire.rs`):

```text
client → {"hello":{"protocol":1,"client":"floon-android","version":"1.0.0"}}
floon  → {"welcome":{"protocol":1,"revision":0,"floon":"0.2.0"}}
floon  → {"event":{"type":"model","workspace":{…},"view":{…}}}
client → {"watch_screens":{"panes":["01M95HMPYWDYKHX7F16SGAHVFN"]}}
floon  → {"screen":{"pane":"01M95HMPYWDYKHX7F16SGAHVFN","screen":{…}}}
client → {"command":{"type":"pane","pane":"01M9…","input":{"key":{…}}}}
```

- The client speaks first, with `hello`. floon answers `welcome`, or
  `refused` with what needs an update (`floon_too_old`,
  `client_too_old`), and closes.
- Then floon sends every `event`, starting with the whole workspace
  (`model`), and the `screen` of each pane the client watches.
- The client sends `command`s, the same the terminal interface sends.

## Values

- Names of messages, fields and enum values are `snake_case`.
- Ids (`ProjectId`, `TabId`, `PaneId`) are ULID strings.
- Sets of flags are lists of names: modifier keys `["shift","ctrl"]`,
  text attributes `["bold","underline"]`.
- Paths are the computer's paths, where floon runs.
- `Event::Screen`, which tells floon's own interface to read a screen,
  is not sent: the `screen` message carries the screen itself.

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

## Not there yet

The messages and the handshake are defined; floon does not accept
connections yet. Still to come:

1. **A background service** that runs the engine on its own, so that it
   keeps running when the terminal interface closes, and that the
   terminal interface connects to like any other.
2. **A transport**: a local socket for the desktop app; for the phone, a
   network connection with pairing (e.g. a code floon shows) and
   encryption.
3. **A view per client.** `Event::Model` carries the receiver's view of
   the workspace; today the engine keeps one, shared by all.
4. **Lighter screens.** A screen is sent whole, each cell an object: a
   large pane is hundreds of kilobytes. The phone needs changed rows only,
   with runs of cells of one style, and no more than a few a second.
5. **Answers matched to requests.** Several clients ask at once; a
   command should carry an id the answer repeats, so that an error or a
   git result reaches the client that asked.
6. **Decisions in floon, not in each client.** Some work the terminal
   interface does itself would have to be done again in every app:
   - the order of git steps (commit, then push; update now, or ask
     before a merge) and which repositories are busy;
   - noticing that an agent finished its turn, or started to wait for
     the user, for notifications, which the phone needs most;
   - checking a new project's folder and expanding `~`, which only
     floon's computer can do.
