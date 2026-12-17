# Sharing an agent session

How you work on one agent session together with a colleague, live,
from their phone or their own floon: the concept, the decisions, how it
fits floon's parts, and the order it is built in. It builds on
[remote.md](remote.md) (relay, pairing, devices) and
[protocol.md](protocol.md).

Continuing a session on another computer, with its own agent, is
*session sync*: see [sync.md](sync.md). Handing a shared session off
to a guest is part of it.

## The use case

You work with Claude Code in floon and want a colleague in. You open
the session's **Share** dialog and show them the QR code, or send the
link. They open it in the floon app or in their floon, you allow them,
and they see the session live: on the phone as the conversation, in
their floon as the agent's own terminal. They can only watch until they
ask to write and you let them. You see who is there, and can take
writing back or remove them at any time, from floon or from your
phone.

## Decisions

| Question | Decided |
|---|---|
| Where colleagues join | The floon app and their own floon terminal |
| What is shared | One agent session (pane) at a time, never a whole project |
| Joining | By QR code or link; the owner allows every join |
| Writing | One colleague writes at a time, after asking; the owner always can, and takes it back at any time |
| The agent's permission questions | Whoever may write answers them |
| What can be shared | A pane running an agent; a plain shell is never shared, and a guest reaches a shared pane only while an agent runs in it, e.g. not while floon starts and resumes it |
| Lifetime | A share ends when its agent ends or its pane closes; it survives floon restarting |
| Lists | The owner's own projects stay as they are; what others share is a section of its own, *Shared with me* |

## Words

- **Owner**: the person floon runs for. Shares, allows, removes.
- **Guest**: a colleague in a share. A person, with one or more
  devices (a phone, a floon).
- **Share**: one pane, its guests, and who writes.
- **Writer**: the one guest who may write right now, if any. The owner
  writes whoever the writer is.
- **Invite**: a code and link that let one person ask to join one
  share, for a while.

## Principles

- **Allowed, not hidden.** A guest is told only what is about their
  shares, built for them from an allowlist, never the owner's whole
  state with parts removed. A command a guest may send is on a list
  too, checked with its target. What is not on the lists does not
  reach a guest, whatever their app or a script of theirs asks.
- **One place decides.** Who may see and do what is worked out in the
  engine, once, for the app and the terminal alike. The interfaces show
  it; the remote crate carries it.
- **Effective at once.** Taking writing back or removing someone takes
  effect with the next message: their live connection is narrowed or
  cut, tunnels closed, pushes stopped.
- **Said plainly.** Writing to an agent is running commands as the
  owner, on the owner's computer; the web app is the owner's, with
  their data. floon says so where it is granted.

## The parts

| Part | What it adds |
|---|---|
| `model` | People, and each pane's share: its guests and who writes (`crates/model/src/sharing.rs`) |
| `protocol` | `Grant` (owner or guest) with what a guest may send and is told (`grant.rs`); invites, asks and the guest's view (`sharing.rs`); revision 10 |
| `engine` | Invites and asks; every event to a guest passes `Event::for_guest` in the outbox; every command `Command::allowed_for` (`crates/engine/src/sharing.rs`) |
| `e2e` (new crate) | What both ends agree on: invite links, the Noise handshake and its hellos, messages in frames; moved out of `remote` so the guest's side shares it |
| `remote` | Join invites, a device's person, its guests' devices until told they are in no share; pushes for guests (`crates/remote/src/sharing.rs`) |
| `relay` | Nothing new: join invites are pairing invites |
| `guest` (new crate) | floon's side as a guest: its key, dialing another floon through the relay, asking to join, the protocol |
| `tui` | The Share dialog, people in the pane header, asks; *Shared with me* in the sidebar, guest panes |
| `floon-mobile` | The same for the owner's phone; the guest's sessions |

### Who owns what

```text
            owner's floon                              guest
 ┌─────────────────────────────────────┐
 │ engine                              │
 │  Sharing  ── shares, guests, writer │
 │  Access   ── per client: may / told │
 │     ▲                 │             │
 │     │ joins, leaves   │ Shared,     │
 │     │                 │ screens,    │
 │ remote ── devices ────┘ convers.    │      ┌── app (phone)
 │   (person per device) ──────────────┼relay─┤
 └─────────────────────────────────────┘      └── floon: guest ── tui
```

- **Shares live in the workspace**, with each pane: closing a pane ends
  its share, and they are saved with it. The workspace goes to the
  owner's clients only. Invites and asks live in the engine while floon
  runs, because the owner answers them from any interface, phone
  included.
- **The remote crate keeps devices and keys.** It tells the engine who
  a device's person is when the device connects, and forgets a guest's
  device once the engine told it it is in no share any more. It never
  decides what a guest may see.

## The model

```text
Workspace.people   [Person { id, name }]
Pane.share         Share { guests: [PersonId], writer: Option<PersonId> }
engine             invites [Invite { id, pane, until, link }]
                   asks    [Ask { id, pane, Join { name, device, code, … } | Write { person } }]
```

- A pane has at most one share, and one open invite. Sharing again
  keeps the invite open longer.
- Every guest reads; `writer` is the one guest who also writes.
  Giving writing to Ana takes it from Ben.
- `asks` are what waits for the owner: a join (with the code both
  screens show, as with pairing) or a request to write.
- Removing the last guest ends the share; closing the pane ends it
  and tells its guests.
- People are named by themselves when they first join (the app and
  floon ask for a name once). The owner sees that name and the
  device. A person in no share any more is forgotten
  (`Workspace::forget_people`, with every change of the workspace):
  joining again, they are named again.

### What a client is

`ClientKind::Remote(Grant)`:

```text
Grant::Owner                 the owner's devices
Grant::Guest(PersonId)       a colleague: only their shares
```

The grant holds only who it is. What a guest may do is looked up in
the workspace for every command and every event, so a change applies to
the next message without reconnecting. A device keeps its guest in
`devices.json`; without one it is the owner's.

floon's own parts that work for the owner's devices, the remote crate's
notifications and invites, connect as `ClientKind::Service`: told what
the owner's clients are, and the only ones besides floon's own interface
that may send what came through the relay (`InviteLink`, `AskToJoin`),
which `Command::allowed_remotely` refuses from every other process.

## What a guest may do and is told

Two functions in `protocol::grant` decide it, and the engine applies
them where every command comes in and every event goes out:

- `Command::allowed_for(grant, workspace)` for every command, with its
  target; `Command::refusal` says why not: *Ask to write first* for
  what only the writer sends, *Only the owner can do that* for anything
  else about a pane they see, *Not shared with you* otherwise.
- `Event::for_guest(panes)` for every event, in each guest's outbox; an
  event about anything else is not sent. Screens are limited the same
  way by the guest's connection, to the panes of their last `Shared`.

**Told.** A guest gets no `Model`, no `Activity` of all panes, no
`Overview`, no `Sessions`, no folders, no git. Instead:

| Event | What |
|---|---|
| `Shared` (new) | Their shares: pane, agent, title, project name and color, the owner's name, guests and who is looking, writer, their own part, whether the web app comes with it, whether floon is online |
| `Activity` | Of their panes only |
| `Attention` | Their panes that ask something |
| `Conversation`, `Screen` | Of their panes, when watched |
| Answers to their requests | `Taken`, errors; an earlier page or an image of a conversation only while they still watch it |

**May.** A guest may send:

| Command | When |
|---|---|
| `WatchConversations`, `ReadEarlier`, `ReadImage`, `WatchScreens` | For their panes |
| `AskToWrite`, `GiveBackWriting`, `Leave` (new) | For their panes |
| `Prompt`, `Answer`, `Interrupt`, keys, paste and clicks (`Pane` but resizing and scrolling) | As the writer |
| The web app's tunnel | For the projects of their shares, if the owner shares it and it is on (`Workspace::opens_web_app`, which `SharedSession.web_app` follows too) |

Not: `FindFiles`, `View`, `WatchFolders`, `WatchSessions`, anything that
changes the workspace, `allow_preview_origin`, resizing and scrolling,
files with a prompt and `ReadAttachment`, which only the owner's devices
bring, and every owner command below.

**Owner commands** (from floon or the owner's phone): `Share { pane }`
(opens an invite), `CancelInvite`, `Allow { ask }`, `Deny { ask }`,
`GiveWriting { pane, person }`, `TakeWriting { pane }`,
`RemoveGuest { pane, person }`, `StopSharing { pane }`,
`ShareWebApp { pane, shared }`. The remote crate, as a service client,
sends `InviteLink` and `AskToJoin`. Owner clients get `Sharing`: the
invites, asks and which guests are connected; who is in which pane is in
the workspace.

## Joining

1. **Share.** The owner chooses *Share* on a pane (floon or phone). The
   engine opens an invite for `protocol::INVITE_FOR` (5 minutes), the
   one lifetime of invites in floon, or keeps the open one that long
   again; the remote crate follows it. The remote crate makes its
   secret and link, registers its token at the relay as a pairing
   invite, and only then tells the engine the link (`InviteLink`), so
   a link shown works at once. The relay does not answer an invite,
   but it takes a connection's messages in turn: floon sends a `Ping`
   after its invites, and the `Pong` says the relay keeps them. It
   refuses one beyond the four it keeps of a floon (`TooMuch`), which
   floon shows as the remote's problem. So the engine opens at most
   `protocol::MOST_INVITES` (3) at once, one being left for pairing a
   device; invites closed stay at the relay until they expire there. An
   invite is good for any number of people until it expires or is
   cancelled: the relay's token is used up by each device that comes
   with it, joining or not, and registered again once floon took it.
2. **The link.** `https://floon.dev/join#1.<relay>.<floon key>.<secret>`:
   the pairing link's shape with `join`, so the app and floon know it
   asks to join, not to pair. The QR code holds it; *Copy link* copies
   it to send.
3. **Asking.** The guest's app or floon dials the floon key with the
   secret as Noise's pre-shared key (as pairing), and says who it is:
   name, device, platform. Both screens show the same short code.
4. **Allowing.** floon and the owner's phone show *Ana (Pixel 9) asks
   to join "fix login bug"*, with the code, *Allow* and *Deny*; the
   phone gets a push. Allowed, the device is kept with its person, the
   relay lets it reach floon, and the guest sees the session.
5. **Next time.** A guest's device that is already known asks to join
   another share without a new person; the owner still allows it.

A device that leaves before the owner answers withdraws its join: floon
denies it, at once or as soon as the engine says what waits. Where the
owner allowed it as it left, the person let in is taken out again, so
that no guest stays without a device.

A device that only joined is never an owner device: it reaches floon,
but `Access` gives it only its shares.

### From the guest's floon

The guest's floon keeps the floons it joined (key, relay, owner's
floon name) and the name the user goes by in `guest/joined.json` of
its data folder, with its own key (`guest/key`, made on the first
join). The `guest` crate holds a connection to each joined floon, all
through one link to each relay, since the relay knows a key by one
connection only (`guest::relay_link`, as `remote`'s link carries all
its devices). The link connects again with a growing pause (1 s to
half a minute) while the relay is away, and keeps to what the relay
takes. The crate gives the terminal interface their state and the
screens watched, as `remote` gives it the paired phones. Only the first
floon window joins.

- **Joining.** *Join* in the status bar, paste the link, then the name
  the first time. While the owner decides, the dialog shows the code;
  a refusal or a link run out says so there. A QR code does not help
  between two computers.
- **The session.** It shows in place of the active tab, the tab card
  closed to the tabs above: the screen the owner's floon sends
  (`WatchScreens`, `ScreenUpdate` applied with `ScreenUpdate::apply`),
  through the same drawing as a local pane. As the writer, keys go to
  the owner's pane; otherwise a key says once *Ask to write first*.
  A click on one of the user's tabs goes back to them.
- **Size.** The owner's pane has the size the owner gives it; a guest
  never resizes it. Larger, the guest's card shows it at the top left;
  smaller, its top-left part, with a note of its size.
- **Away.** While the owner's floon is offline, the last screen stays
  with *Offline*. *Leave* then takes the session away here at once and
  keeps it in `joined.json` (`leaving`); once the owner's floon is back,
  it is told, and the guest forgets the floon when nothing is left. The
  app does the same.
- **The web app.** Shared with it, the guest's floon serves it on an
  address of the guest's computer (`http://127.0.0.1:<port>`, a free
  port while floon runs), and the session's header has *Web app*, which
  opens it in the browser. Each connection there is a stream of the
  tunnel to the owner's floon ([preview::wire](../crates/preview/src/wire.rs)),
  its requests sent as a proxy's with a key made each start; `Host`,
  `Origin` and `Referer` name the web app on the way, redirects and
  `Access-Control-Allow-Origin` this address on the way back, and cookies
  lose their `Domain`. WebSocket connections are carried once both sides
  agreed. The further servers its pages load from by their whole address
  (`also`, e.g. `http://localhost:5173`) are served on the same port of
  the guest's computer, so that address works there as it is; where the
  port is in use, the guest is told part of the web app may not load.
  Not yet: web apps on `https`.

## Writing

- A guest asks with *Ask to write*; the owner gets the ask in floon,
  on the phone and by push, and answers *Let write* or *Not now*.
- The owner may also give writing without an ask, from the guest's
  row.
- Giving it to another guest takes it from the current writer, who is
  told.
- The writer can give it back; the owner can take it back; either
  takes effect at once.
- **Who wrote.** floon records who sent each prompt and answer
  (`Author` with each conversation entry: owner or a guest). Prompts
  from a terminal are recorded by who pressed Enter; with one writer at
  a time that is clear. The conversation shows a guest's name on their
  entries.

## Presence

- **Who is there**: the share's guests, each *online* while a device
  of theirs is connected. Who looks at which pane comes later.
- **Where it shows**: initials in the pane header (floon) and the
  session header (app), the writer's ringed; the owner's initials too,
  for the guests.
- Typing indicators come later.

## The interfaces

### Owner, in floon

- **Pane header**: a *Share* button (on the tab, for a tab's only
  pane), tinted while shared or asked; once shared, a pill:
  *Shared · Ana +1*, *Ana writes*, or *Ana wants in*. Clicking either
  opens the Share dialog.
- **Share dialog**: the invite (QR code beside its steps, *Copy link*,
  time left), then *People*: a row per guest with name, device, presence
  and part (*Can write* / *Can read*), and on the row *Let write* /
  *Take writing* and *Remove*; asks on top, with *Allow* and *Deny*.
  Below the people, when the project's web app is on, *Share the web
  app* (`a`). *Stop sharing* at the bottom.
- **Asks** open the dialog when nothing else is open, tint the Share
  button and the pill, and become a desktop notification while floon
  is in the background.

### Owner, in the app

- A shared session shows a people mark with a count in the lists.
- The session's menu has *People*: the same rows and asks as floon's
  dialog, and *Share* with the code and *Share link* (the system's
  share sheet).
- Asks come as pushes and as a banner in the session.

### Guest, in the app

- Home: the owner's own machines as today, then **Shared with me**,
  sessions grouped by owner, each with its state and whether its floon
  is online.
- The session: the conversation, the people in the header. Reading:
  the composer is replaced by *Ask to write*, then *Asked…*. Writing:
  the composer as usual, and *Give back writing* in the menu.
- Removed or ended: the session says so (*Jamil removed you*, *The
  session ended*) and leaves the list.

### Guest, in floon

- Sidebar: below *Projects*, **Shared with me**: the owners' floons,
  a dot while online, and below each their shared sessions with state
  and *writing*; a click shows one.
- The session's header: its name and status, whose floon, the guest's
  part (*Watching*, *Asked to write…*, *Writing*, *Offline*), and *Ask
  to write* or *Give back*, and *Leave*.
- What happens (let in, removed, the share ended, left) comes as a
  toast.

## Security

- Writing is running commands on the owner's computer as the owner:
  *Let write* says so the first time, per person.
- The writer answers the agent's permission questions; the owner sees
  who answered each.
- A guest's web app is the owner's, with the owner's data and logins:
  *Share web app* says so.
- An invite is good for 5 minutes and every join is allowed by the
  owner, with a code on both screens: a leaked link alone lets no one
  in.
- Removing a person ends their connections at once, after telling them
  why (`Unshared`, then an empty `Shared` once they are in no share),
  and floon forgets their devices then.
- **Removed while away.** A guest's device stays in `devices.json` and
  on the relay allowlist until it was told it is in no share any more:
  coming back, it connects as before, gets only the empty `Shared` any
  guest in no share gets, and is forgotten. The app and the guest's
  floon then forget that floon. A device of a person in no share learns
  nothing else; one that never comes back stays kept.
- The owner's floon must be running for a share to work: guests see
  *Jamil's floon is offline* otherwise.

## Protocol revision 10

New commands and events as above (see *Sharing* in
[protocol.md](protocol.md)); `Author` on conversation entries comes
with the interfaces. An app older than revision 10 is told, on opening
a join link, to update.

## Order

Each step is tested on its own before the next, the engine's without
any connection.

1. **Engine and protocol** (done): shares in the workspace, `Grant`,
   what a guest may send and is told, the guest's `Shared`, the owner's
   commands. Tests: a guest is told only their shares and may only
   their commands, whatever they send.
2. **Remote** (done): join invites, asks, a device's person, the
   allowlist and cutting connections from the shares, pushes for
   guests. Tested end to end through a relay
   (`crates/remote/tests/remote.rs`).
3. **floon, owner** (done): the Share dialog, people in the pane
   header, asks.
4. **App** (done, in floon-mobile): the owner's People and Share, with
   *Share the web app*; *Shared with me* and the guest's session, with
   its web app; joining by link and code. Tested in the emulator.
5. **floon, guest** (done): the `guest` crate, its connection and
   service tested end to end in `crates/guest/tests/join.rs`
   (`cargo run -p guest --example join` joins from the command line);
   *Join*, *Shared with me*, the shared session with its screen and
   keys.
6. **Web apps for guests** (done):
   *Share the web app* in the Share dialog, for a project whose web app
   is on; `SharedSession.web_app`; the preview gate lets a guest open
   that project's web app only; the guest's floon serves it locally.
   Tested end to end in `crates/guest/tests/join.rs`.

## Later

- Typing indicators; who is scrolling where.
- A list of colleagues to share with again without a code.
- Sharing from a floon on a server (`floon serve`), so that a share
  does not end with the laptop's lid.
