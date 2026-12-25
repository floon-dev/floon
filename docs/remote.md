# floon away from the computer

How the mobile app works with the agents that run in floon, from
anywhere, safely: the concept, and the order it is built in. The
protocol it builds on is in [protocol.md](protocol.md).

## The use case

You start Claude Code in floon on your laptop, or on a server that runs
around the clock, and walk away. On your phone you see every agent of
every project: who works, who needs you, who is done. You get a push
notification when one asks something, answer it with a tap, read what
it did and write the next prompt.

The app is for working with agents. It has no shell, no git, no file
browser: floon on the computer has those. What the agents build, a
project's web app on the computer, the app opens in its browser, at the
same address as on the computer (see *Web apps*).

## Principles

- **Dead simple to set up.** Open the app, scan the code floon shows,
  confirm in floon. Nothing to configure, no account.
- **Works from anywhere.** Phone and computer both connect out to a
  relay; neither needs an open port or the same network.
- **The relay sees nothing.** Everything between the app and floon is
  encrypted end to end, push notifications too. The relay routes bytes
  between keys.
- **floon decides, the app shows.** What an agent is doing, what it
  asks and which keys answer it is worked out once, in the engine, as
  for every interface.
- **In shape for more.** One app works with several floons (laptop,
  server); one floon with several devices and, later, several people
  with roles. Nothing built now assumes one phone and one computer.

## The parts

| Part | Where | What it does |
|---|---|---|
| Engine | `crates/engine` | Runs the agents; reads their conversations and questions; checks what each client may do |
| Protocol | `crates/protocol` | Commands and events; the conversation and the question as data |
| Remote | `crates/remote` | floon's side of the connection: its keys, pairing, the paired devices, encryption, push |
| Preview | `crates/preview` | The proxy a device's browser reaches a project's web app through: only what the project allows, only on this computer |
| Relay | `crates/relay`, the `floon-relay` program | Routes encrypted messages between floons and devices; sends push notifications |
| App | `floon-mobile`, a repository of its own | The app for Android and iOS |

The relay lives in this repository because it shares the envelope with
`remote` and is tested together with it. It is floon's own service at
`relay.floon.dev`: each release carries it as the `floon-relay` program
for Linux, and it is deployed to floon's server. The relay's address in
floon's settings is there for development and tests, not for running a
relay of one's own.

The relay is not floon: it runs no agents. floon itself runs where the
code is, on the laptop or on a server (see *floon on a server*).

```text
 phone ──wss──┐                    ┌──wss── floon (laptop)
 tablet ──wss─┼──► relay.floon.dev ┼──wss── floon (server)
              │   routes ciphertext│
              │   sends pushes ────┼──► APNs / FCM ──► phone
```

## Keys and identities

- **A floon** has a key pair of its own, made the first time it is
  needed and kept in floon's data folder (mode 0600). Its public key is
  its address at the relay.
- **A device** (an app installation) has a key pair of its own, kept in
  the iOS Keychain or the Android Keystore. Its public key is its
  address.
- **A person** is who a pairing belongs to. Today that is always the
  owner; with sharing, a colleague is another person with their own
  devices.
- **A pairing** says: this device, of this person, may do this (its
  *role*) with this part of floon (its *scope*). floon keeps its
  pairings; the relay keeps only which device keys may reach which
  floon key.

| Role | May | Today |
|---|---|---|
| `owner` | everything a remote client may | the only role |
| `collaborator` | read, write prompts, answer questions | later |
| `watcher` | read only | later |

A scope is all of floon, or a list of projects. Today it is always all
of floon.

## Pairing

1. In floon, **Devices** in the status bar (or Alt+P), then *Add your
   phone*. floon makes a one-time secret, tells the relay to expect the
   token made from it, and shows a QR code for 5 minutes, good for one
   pairing. For a floon without a window, `floon device add` does the
   same in the command line, also over SSH.
2. The QR code holds a link:
   `https://floon.dev/pair#1.<relay URL>.<floon key>.<secret>`, each
   part in URL-safe Base64, the `1` its version. The app scans it (the
   system's code scanner where there is one, else the camera), or takes
   it pasted. What follows `#` never leaves the phone. Later the
   website hands the link to the app, so that the camera app opens it.
3. The app connects to the relay and opens an encrypted session to the
   floon key from the code, with the secret as Noise's pre-shared key
   in its very first message: floon reads that message only from a
   device that saw the code, before it asks anything, and as the floon
   key comes from the code, the relay cannot sit in between.
4. floon asks: *"Pixel 9 (Android) wants to work with your agents.
   Allow?"* and shows a short code that the phone shows too, to compare
   at a glance.
5. Allowed, floon keeps the pairing, tells the relay that this device
   may reach it and tells the app `{"pairing": "allowed"}` (or
   `"denied"`). The secret is spent. The app keeps the floon, under the
   name floon told it.

A floon on another of the owner's computers pairs the same way, with
the same link pasted. Its hello says `"syncs": true`: floon asks
*"laptop (floon) wants to pair"*, and once allowed it also sends
`{"sync": …}`, the owner's person id and sync key (see `docs/sync.md`).
The other floon is then a paired device like a phone.

floon lists its paired devices with when each was last seen. It
disconnects any of them, which stays paired but is kept out until floon
connects it again, and removes any of them; either way the relay drops
the device's access at once. The status bar shows while a device is
connected. floon connects to the relay only while a device it lets in
is paired, or one is being paired, and only from its
first window: a second window of floon on the same computer leaves the
phones to the first.

## The connection

**Encryption.** The [Noise protocol](https://noiseprotocol.org)
(`Noise_IKpsk1_25519_ChaChaPoly_BLAKE2s` for pairing,
`Noise_IK_25519_ChaChaPoly_BLAKE2s` after, the prologue
`floon remote v1`): the keys both sides already know, fresh keys for
every session (forward secrecy), every message authenticated and in
order. The pre-shared key goes into the first message (`psk1`, not
`psk2`), so that a relay that knows the token cannot even make floon
ask its user. Both sides show six digits made from the handshake's hash,
to compare.

floon does it with `snow` (`crates/e2e/src/noise.rs`), the app in
TypeScript with the audited `@noble` libraries (`src/link/noise.ts`):
no native module, so that it runs alike on both platforms, in a
browser and in Node's tests. Fixed values in the tests of both check
each other: a handshake message the app makes, floon reads.

A frame's body starts with its kind (1 connect, 2 pair, 3 accept,
4 data); a message longer than a Noise message (64 KiB) travels in
parts, each starting with a byte that says whether more follow, up to
16 MiB.

**Inside**, the protocol of [protocol.md](protocol.md) runs as it is:
`hello`, `welcome`, requests, events, screens.

**The relay protocol** is small (`crates/relay/src/wire.rs`). Over one
WebSocket at `/v1`, each side:

- proves it holds its key: the relay sends a key made for this
  connection alone (`challenge`), and the other side answers with its
  key and a BLAKE2s MAC over both keys and the relay's host as it
  dialed it, keyed with their X25519 shared secret (`hello`), which only
  the holder of the key can make, and which holds at no other relay: a
  relay others use is told its hosts (`floon-relay --host`);
- sends binary frames of the receiver's key and the ciphertext, and
  receives them with the sender's key in its place, only between keys
  that both want it: a floon and a device it `allow`s that `watch`es
  it, or a device that `pair`s with the token of one of its `invite`s.
  A floon's key is in every invite: knowing it reaches nothing;
- `watch`es the floons it works with, and is told at once whether each
  is online, and later when that changes.
- may `ping`, answered `pong`: a phone, whose network changes under it
  without a word, asks every 20 seconds and whenever the app comes back
  to the front, and connects again when no answer comes within 5.

A device keeps one connection for all its floons; a floon one for all
its devices. The relay is stateless: it keeps nothing on disk and
stores no messages; floon tells it its devices again whenever it
connects, and a floon that is offline is shown as offline. It limits
connections in all and per address (an IPv6 address counts with its
/64), counted from the moment they arrive, gives a connection 10 seconds
to open its WebSocket and 10 more to answer the challenge, limits
frames' size and each connection's bytes per second, and closes a
connection that falls behind rather than drop frames.

The relay knows which keys connect, when, from where, and how many
bytes they send. It does not know names, projects, prompts or answers.

## Web apps

A project on the computer often is a web app served there: by nginx at
`http://shop.localhost`, by Laravel Herd or Valet at `http://shop.test`,
by Docker at `localhost:8080`, by a Node dev server at `localhost:3000`,
with its Vite dev server at `localhost:5173` and a WebSocket server at
`localhost:8080`. On the phone, the app opens it at that same address,
with the conversation one tap away, and floon carries every request to
the computer through the device's encrypted session.

**What the owner sets.** In floon, a project's settings hold its web
app (`Preview` in `crates/model`): its address, the further servers its
pages load from (*Also*), and a switch. Off, nothing reaches it, and the
addresses are kept. Saved, turned off or changed, the connections open to
it end at once.

**How it travels.**

```text
WebView ──► proxy on the phone's loopback ══ tunnel in the Noise session ══► floon: preview::serve ──► 127.0.0.1:80 (Host: shop.localhost)
```

1. The app has its web views use a proxy on the phone's own loopback,
   for the project's hosts only (Android's WebView proxy override with
   its hosts as the only ones that use it; `proxyConfigurations` of
   WebKit's data store from iOS 17, with `matchDomains`). `localhost` and
   loopback addresses go there too, so that a page that reaches for a
   server the project does not allow is told so, rather than reaching the
   phone itself. The rest of the web loads as ever.
2. Each connection the web view opens to that proxy becomes a stream in
   the device's session (`crates/remote/src/tunnel.rs`), next to the
   protocol's messages: a message of the tunnel starts with a zero byte,
   which no JSON message does. Each side may send 256 KiB of a stream and
   more as the other grants it, once it handed on what it got. On floon's
   side, all of a device's streams together queue at most 128 KiB for the
   relay connection: a large download neither floods the relay nor holds
   up the agents' messages, to this device or to others.
3. floon serves each stream as an HTTP proxy (`crates/preview`): every
   request names its origin, which the project must allow; floon sets its
   `Host` to that origin, so that a page cannot reach another site of the
   same server, and passes it on. `CONNECT` (WebSocket connections, and on
   iOS everything) is answered for an allowed origin only: to a plain one,
   floon reads the HTTP inside and checks each request; to a TLS one it
   carries the bytes once the browser asked the server for the origin's
   host (SNI), not another site. WebSocket connections carry their bytes
   once the server agreed; other upgrades are not passed on, nor the
   headers meant for one connection.
4. The proxy on the phone listens on its loopback, where any app on the
   phone could reach it while a web app shows. So each time the app
   opens a web app it makes a new key, sends it with each stream it opens,
   and hands it to its own web views alone. floon serves only requests
   that carry it as proxy credentials (`preview::Key`): it answers the
   first one with `407`, the web view answers with the key, and keeps
   sending it. The key goes no further than floon. Nothing listens on the
   phone while no web app shows.
5. Whatever the project allows, floon reaches only this computer: a name
   that does not lead to a loopback address is refused, so that no device
   reaches the network the computer is in.

What floon refuses, it answers with a page that says why and what to do
in floon: the web app is off, the server is not allowed, nothing answers
there. A server a page reached for but may not, floon tells the app
(`preview_refused`), which offers to allow it with a tap
(`allow_preview_origin`, which adds that one server): only the web app's
address is set in floon beforehand. Servers that control the computer or
hold its data (SSH, Docker, databases, debuggers:
`Origin::controls_the_computer` in `crates/model/src/preview.rs`) are
neither offered nor allowed from a device; they can still be allowed in
floon, in the project's settings.

**Who may.** The owner, and a guest while a session of the project is
shared with them with its web app (`preview::opens_web_app`): they reach
that project's servers only, through the owner's floon, and are not
offered to allow others.
The web app runs on the owner's computer with its data: whoever opens it
works with that data.

**Not yet.** A web app that asks for HTTP credentials itself (Basic or
Digest, as a staging password) shows its `401` page: the app's browser
would answer with the key, so floon keeps both the key and the request
for credentials from going further. Its own login pages work as ever.
A web app served only over TLS with a local certificate
(Herd's or Valet's `secure`, mkcert) does not open: the phone does not
trust that certificate. Most also serve plain HTTP, which does.

**How fast.** Pages travel through the relay, which lets each connection
send 2 MB a second, 16 MB at once: floon keeps below it and waits rather
than have its connection ended. A page in development, with its scripts
unbundled, loads within what may go at once.

## Push notifications

The `attention` events of the engine (an agent needs you, or finished
a turn of at least ten seconds) become pushes to every device whose
person may see the project and whose app is not open, as floon's own
interface notifies only while its window is not in front. A device says
where its push service reaches it and whether its app is in the
background (`notifications` in [protocol.md](protocol.md)); floon keeps
the address with the device. A device that is connected and not away
gets no push: the app shows it already. Nor does any device while the
user is at floon's window on the computer: it has the focus, and they
used it in the last two minutes; the window keeps the focus when they
walk away or the screen locks.

1. floon words the notification as its interface does (`building-floon
   needs you`, the project and what it asks), seals it to the device's
   key and hands it to the relay with the device's push address
   (`crates/remote/src/push.rs`). The seal is made from a key for it
   alone and from floon's own key: the relay, which knows the device's
   key, can neither read a notification nor make one.
2. The relay sends it through Google's push service (FCM) as a data
   message, to devices the floon allows, at most 30 at once and one more
   every 20 seconds (`crates/relay/src/fcm.rs`). It holds the key of the
   service account that may send for the app's Firebase project, which
   cannot ship in an open-source program: `floon-relay --fcm-key`.
3. A task of the app opens it on the phone and shows it, also when the
   app does not run (`src/phone/notifications.ts` in the app). Google
   sees an encrypted blob.

Tapping a notification opens that agent. On iOS, still to come, Apple's
push service (APNs) carries it, and a Notification Service Extension
opens it.

## The interface on the phone

The app shows agents as conversations, not terminals. It is built from
two sources, each where it is best:

1. **The conversation**, read from the agent's own record of its
   session. floon knows which session each agent works on already
   (`AgentActivity::session`). An agent's handler turns its format into
   one shape, the `Conversation`: prompts, replies (Markdown), tool
   calls with their result, notes (compacted, interrupted). The app
   draws it as a chat. A prompt sent while the agent works is in its
   record only once the agent takes it, after its step or its turn:
   till then floon sends it with the conversation as `waiting`, and
   the app shows it faded with a clock, so it shows at once and once.
2. **The question**, as cards with buttons. A permission (*Allow
   once / Always / No*) and a choice are read from the screen, where
   floon already recognises them (`agents::asks_user`); a question the
   agent asks as a tool (Claude Code's `AskUserQuestion`) from the
   conversation, exactly. Later, agents' hooks tell them exactly, where
   an agent has them. The app answers with the option; floon types the
   keys the agent needs.

Writing a prompt is one command; floon pastes it and submits it as
that agent needs. Interrupting an agent (Esc) is one too.

Photos and files come with a prompt (`attachments`, since revision 1),
at most ten of 10 MB each and 11 MB together, which still fit in one
message once encoded: `welcome` tells a client that may bring them
these limits, and the client offers no more. floon keeps them in `remote/attachments` of
its data folder, each prompt's in a folder of its own that only the user
can read, for a week, and 1 GB in all: to keep more, the oldest go
first. The prompt names their paths first, as a file
dropped into the terminal would be: Claude Code then attaches an image
as an image, and every agent can read a file. Only paired devices bring
files; floon refuses them from other clients, which have the files
themselves.

Each of the four agents has a conversation reader: floon reads Claude
Code's and Codex's session files, Antigravity CLI's transcript and
OpenCode's database, the images their tools returned among them. A
session floon cannot read, as one an agent keeps in a format it does not
know yet, still works in the app: its status, its questions and
prompts.

### Screens

- **Home**: what needs you, across every floon and project, at the top;
  then each floon with its projects, each with its agents' status.
- **Project**: its agents, with their status and their last words; a
  new agent, or a saved session to continue.
- **Agent**: the conversation; the question card above the input while
  it asks; the input, which turns into *Stop* while the agent works.
- **Pairing**: the scanner (or a pasted link), then the code to
  compare.
- **Settings**: the floons, removing one, this phone's name and key;
  later notifications for each floon and an app lock with Face ID or
  fingerprint.

### Technology

React Native with Expo, in TypeScript: one codebase with native
controls on both platforms, and building and publishing to both stores
from the command line.

| Need | With |
|---|---|
| Navigation | Expo Router |
| Long conversations | Legend List; FlashList for the list of agents |
| Markdown, code | a native Markdown renderer |
| QR codes | the system's code scanner, through Expo Camera, else its camera view |
| Keys | Expo SecureStore (Keychain, Keystore), readable after the first unlock, never in backups |
| Connection, encryption | TypeScript with `@noble/curves`, `@noble/ciphers`, `@noble/hashes` |
| Push | APNs and FCM; a Notification Service Extension on iOS |
| Protocol types | generated from floon's JSON schemas (json-schema-to-typescript) |

## What the engine adds

All additions to protocol 2; each raises `PROTOCOL_REVISION`.

| Addition | What |
|---|---|
| `watch_conversations` command, `conversation` event | The conversations a client shows: all first, then what changed |
| `prompt` command | Writes a prompt to an agent and submits it, with the files that come with it |
| `waiting` of a conversation | The prompts sent that the agent has not taken yet, till it records them |
| `attachments` in `welcome` | How many files, and how large, a prompt may bring on this connection |
| `sessions_on_request` in `hello`, `watch_sessions` command | A phone is sent the saved sessions only while it shows them |
| `read_earlier` command, `earlier` event | A conversation's earlier entries, a page at a time, as the user scrolls back |
| `images` of a tool call, `read_image` command, `image` event | The images a tool returned to the agent (a screenshot, a picture it opened), each read as it is shown |
| `answer` command | Picks an option of the question an agent asks |
| `interrupt` command | Stops an agent's turn |
| A question with each pane's activity | What an agent asks, with its options |
| Remote clients with a grant | Who they are (device, person), their role and scope; checked for every command, and what they are told filtered by scope |
| Who wrote a prompt, who answered | Recorded by floon, shown in the conversation |
| `preview` of a project, `set_project_preview`, `allow_preview_origin`, the tunnel, `preview_refused` | A project's web app, opened in the app's browser through floon (revision 6) |
| `presence` (later) | Who looks at an agent, who types |

## floon on a server

floon runs the same on a server as on a laptop: installed with the same
script, the agents installed and signed in there, and the folders they
work in. `floon service install` has systemd run it from boot on, also
while no one is logged in ([architecture.md](architecture.md)). `floon`
opens its window on it, `floon device add` pairs a phone.

On a laptop, floon keeps the computer from sleeping while an agent
works and a device is paired (`systemd-inhibit`, `caffeinate`), as
long as the system lets it: a closed lid may still put it to sleep.

## Sharing

A colleague joins one agent session at a time, from the app or their
own floon: see [sharing.md](sharing.md). There, the roles below give
way to the owner and per-share guests.

## Order

Steps 1 to 3 are done, and step 4 on Android; the relay runs at
`relay.floon.dev`.

1. **Engine**: conversations (Claude Code), questions, `prompt`,
   `answer`, `interrupt`. Tested without any connection.
2. **Remote and relay**: keys, pairing in the terminal interface, the
   relay, remote clients with grants; a test
   client in Rust.
3. **App**: pairing, home, agents, conversations, questions, prompts.
4. **Push notifications**: on Android; on iOS still to come.
5. **Codex, OpenCode** conversations; keeping the laptop
   awake.
6. **`floon serve`** and `floon service`, and the terminal interface as
   its client: done.
7. **Sharing**: see [sharing.md](sharing.md).
