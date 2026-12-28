# Sharing an agent session

You work with an agent and want a colleague in. You show them a QR code or
send a link; they open it in the app or in their own floon, you allow them,
and they see the session live: on the phone as the conversation, in floon
as the agent's terminal. They watch until they ask to write and you let
them. You can take that back or remove them at any time.

It builds on the [connection](connection.md) devices have. Continuing a
session on another computer, with its own agent, is [sync](sync.md).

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

An **owner** is the person floon runs for; a **guest** a colleague in a
share, with one or more devices; the **writer** the guest who may write
now; an **ask** what waits for the owner's answer: a join, or a request to
write.

## Principles

- **Allowed, not hidden.** A guest is told only what is about their shares,
  built for them from an allowlist, never the owner's whole state with
  parts removed. What they may send is on a list too, checked with its
  target.
- **One place decides:** the engine, for the app and the terminal alike.
- **Effective at once.** Taking writing back or removing someone takes
  effect with the next message: their connection is narrowed or cut.
- **Said plainly.** Writing to an agent is running commands as the owner,
  on the owner's computer. floon says so where it is granted.

## Who holds what

- **Shares live in the workspace**, with each pane (`Pane.share`: its
  guests, and who writes): closing a pane ends its share, and they are saved
  with it. A pane has at most one share and one open invite.
- **Invites and asks live in the engine** while floon runs, as the owner
  answers them from any interface (`crates/engine/src/sharing.rs`).
- **`remote` keeps devices and keys.** It tells the engine whose device
  connects, and never decides what a guest may see.
- **`guest`** is floon on the other side: it joins others' sessions, and
  gives floon's own interfaces their state and screens.
- **People** name themselves when they first join. A person in no share any
  more is forgotten (`Workspace::forget_people`).

## What a guest may do and is told

A guest's client has a permit of its own
([architecture](../develop/architecture.md#who-may-do-what)). What it holds
is only who they are; the rest is looked up in the workspace for every
message, so a change applies to the next one.

- `Permit::allows` checks every command with its target;
  `Permit::refusal` says why not: *Ask to write first*, *Only the owner can
  do that*, *Not shared with you*.
- `Event::for_guest` makes what they are told of every event. Screens are
  limited the same way.

| They are told | |
|---|---|
| `sharing.shared` | Their sessions: name, status, project, who is in each and online, who writes, the web app if shared |
| `workspace.activity`, `agent.attention`, `agent.conversation`, `terminal.screen` | Of their panes only |
| Answers to their requests | That it is done or why not, an earlier page or an image of a conversation they watch |

| They may | When |
|---|---|
| Watch conversations and screens, read earlier entries and images | For their panes, while an agent runs there |
| Ask to write, give writing back, leave | For their panes |
| Prompt, answer, interrupt, type, paste, click | As the writer |
| Open the web app | While the owner shares it with the session |

Nothing else: no files, git, folders or saved sessions, no resizing or
scrolling, no files with a prompt. A plain shell is never reached: when the
agent ends, nothing passes.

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
4. **Allowing.** floon and the owner's phone show who asks to join which
   session, with the code, *Allow* and *Deny*; the phone gets a push.
   Allowed, the device is kept with its person, the relay lets it reach
   floon, and the guest sees the session.
5. **Next time.** A guest's device that is already known asks to join
   another share without a new person; the owner still allows it.

A device that leaves before the owner answers withdraws its join: floon
denies it, at once or as soon as the engine says what waits. Where the
owner allowed it as it left, the person let in is taken out again, so
that no guest stays without a device.

A device that only joined is never an owner device: it reaches floon,
but its permit gives it only its shares.

## From the guest's floon

The guest's floon keeps the floons it joined (key, relay, owner's floon
name) and the name the user goes by in `guest/joined.json` of its data
folder, with its own key (`guest/key`, made on the first join). The `guest`
crate holds a connection to each joined floon, all through one link to each
relay, since the relay knows a key by one connection only
(`guest::relay_link`, as `remote`'s link carries all its devices). The link
connects again with a growing pause (1 s to half a minute) while the relay
is away, and keeps to what the relay takes. Interfaces get the state and
the screens watched through floon's protocol. Only the first floon window
joins.

- **Joining.** *Connect* in the status bar, paste the link, then the
  name the first time. The field there takes every link of floon's, and
  tells by its path whether it joins a session or pairs a computer. While the owner decides, the dialog shows the code;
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
  tunnel to the owner's floon (`crates/preview/src/wire.rs`),
  its requests sent as a proxy's with a key made each start; `Host`,
  `Origin` and `Referer` name the web app on the way, redirects and
  `Access-Control-Allow-Origin` this address on the way back, and cookies
  lose their `Domain`. WebSocket connections are carried once both sides
  agreed. The further servers its pages load from by their whole address
  (`also`, e.g. `http://localhost:5173`) are served on the same port of
  the guest's computer, so that address works there as it is; where the
  port is in use, the guest is told part of the web app may not load.
  Web apps on `https` are not carried.

## Writing

- A guest asks with *Ask to write*; the owner gets the ask in floon,
  on the phone and by push, and answers *Let write* or *Not now*.
- The owner may also give writing without an ask, from the guest's
  row.
- Giving it to another guest takes it from the current writer, who is
  told.
- The writer can give it back; the owner can take it back; either
  takes effect at once.

## Security

- Writing is running commands on the owner's computer as the owner:
  *Let write* says so the first time, per person.
- The writer answers the agent's permission questions.
- A guest's web app is the owner's, with the owner's data and logins:
  *Share the web app* says so.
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
  it as *Offline* otherwise. In the background or on a server
  (`floon service`) it runs without a window.
