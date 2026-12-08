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
browser: floon on the computer has those.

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
| Remote | `crates/remote` (new) | floon's side of the connection: its keys, pairing, the paired devices, encryption, push |
| Relay | `crates/relay` (new), the `floon-relay` program | Routes encrypted messages between floons and devices; sends push notifications |
| App | `floon-mobile` (new repository) | The app for Android and iOS |

The relay lives in this repository because it shares the envelope with
`remote` and is tested together with it; it is released as its own
program and container image and runs on a server of its own. floon uses
`relay.floon.dev` unless configured otherwise, so anyone can run their
own relay:

```toml
[remote]
relay = "wss://relay.example.com"
```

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

1. In floon, *Pair a device* (in the menu, or `floon pair` in a
   terminal, also over SSH on a server). floon makes a one-time secret,
   tells the relay to expect it, and shows a QR code for 5 minutes.
2. The QR code holds a link: `https://floon.dev/pair#<relay>.<floon key>.<secret>`.
   The camera app opens the floon app with it, or its store page if it
   is not installed. What follows `#` never leaves the phone.
3. The app connects to the relay and opens an encrypted session to the
   floon key from the code, proving with the secret that it saw the
   code. As the floon key comes from the code, the relay cannot sit in
   between.
4. floon asks: *"Pixel 9 (Android) wants to work with your agents.
   Allow?"* and shows a short code that the phone shows too, to compare
   at a glance.
5. Allowed, floon keeps the pairing and tells the relay that this
   device may reach it. The secret is spent. The app keeps the floon,
   under the name floon told it.

floon lists its paired devices with when each was last seen, and
removes any of them: the relay drops the device's access at once. The
status bar shows while a device is connected.

## The connection

**Encryption.** The [Noise protocol](https://noiseprotocol.org)
(`Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` for pairing,
`Noise_IK_25519_ChaChaPoly_BLAKE2s` after): the keys both sides
already know, fresh keys for every session (forward secrecy), every
message authenticated and in order. One implementation serves both
sides: floon's Rust crate, built into the app as a native module, so
that the handshake is written and tested once.

**Inside**, the protocol of [protocol.md](protocol.md) runs as it is:
`hello`, `welcome`, requests, events, screens.

**The relay protocol** is small. Over one WebSocket, each side:

- proves it holds its key by signing the relay's challenge;
- sends `{to: <key>, body: <ciphertext>}` and receives
  `{from: <key>, body: <ciphertext>}`, only between keys that floon
  linked;
- is told when a key it talks with comes or goes.

A device keeps one connection for all its floons; a floon one for all
its devices. The relay keeps nothing on disk but push tokens, and
stores no messages: a floon that is offline is shown as offline.

The relay knows which keys connect, when, from where, and how many
bytes they send. It does not know names, projects, prompts or answers.

## Push notifications

The `attention` events of the engine (an agent needs you, or finished
a long turn) become pushes to every device whose person may see the
project and which is not in the foreground right now:

1. floon encrypts the notification (project, agent, what it asks) to
   the device's key (a sealed box) and hands it to the relay.
2. The relay sends it through Apple's (APNs) or Google's (FCM) push
   service with the device's push token; it holds the keys for those
   services, which cannot ship in an open-source program.
3. The app decrypts it on the phone before it is shown: a Notification
   Service Extension on iOS, a data message on Android. Apple and
   Google see an encrypted blob.

Tapping a notification opens that agent. The relay limits how many
pushes a floon may send.

## The interface on the phone

The app shows agents as conversations, not terminals. It is built from
three sources, each where it is best:

1. **The conversation**, read from the agent's own record of its
   session. floon knows which session each agent works on already
   (`AgentActivity::session`). An agent's handler turns its format into
   one shape, the `Conversation`: prompts, replies (Markdown), tool
   calls with their result, notes (compacted, interrupted). The app
   draws it as a chat.
2. **The question**, as cards with buttons. A permission (*Allow
   once / Always / No*) and a choice are read from the screen, where
   floon already recognises them (`agents::asks_user`); a question the
   agent asks as a tool (Claude Code's `AskUserQuestion`) from the
   conversation, exactly. Later, agents' hooks tell them exactly, where
   an agent has them. The app answers with the option; floon types the
   keys the agent needs.
3. **The live view**, a read-only picture of the agent's terminal, for
   what the other two do not show (a menu, a prompt not recognised).
   It does not change the terminal's size: the phone scales or scrolls
   it.

Writing a prompt is one command; floon pastes it and submits it as
that agent needs. Interrupting an agent (Esc) is one too.

Claude Code comes first, then Codex, Gemini CLI and OpenCode. An agent
without a conversation reader still works in the app: its status, its
questions, the live view and prompts.

### Screens

- **Home**: what needs you, across every floon and project, at the top;
  then each floon with its projects, each with its agents' status.
- **Project**: its agents, with their status and their last words; a
  new agent, or a saved session to continue.
- **Agent**: the conversation; the question card above the input while
  it asks; the input, which turns into *Stop* while the agent works;
  the live view one swipe away.
- **Pairing**: the camera, then the code to compare.
- **Settings**: the floons, notifications for each, removing one, app
  lock with Face ID or fingerprint.

### Technology

React Native with Expo, in TypeScript: one codebase with native
controls on both platforms, and building and publishing to both stores
from the command line.

| Need | With |
|---|---|
| Navigation | Expo Router |
| Long conversations | FlashList |
| Markdown, code | a native Markdown renderer |
| QR codes | Expo Camera |
| Keys | Expo SecureStore (Keychain, Keystore) |
| Connection, encryption | floon's Rust crate as a native module (uniffi) |
| Push | APNs and FCM; a Notification Service Extension on iOS |
| Protocol types | generated from floon's JSON schemas (json-schema-to-typescript) |

## What the engine adds

All additions to protocol 2; each raises `PROTOCOL_REVISION`.

| Addition | What |
|---|---|
| `watch_conversations` command, `conversation` event | The conversations a client shows: all first, then what changed |
| `prompt` command | Writes a prompt to an agent and submits it |
| `answer` command | Picks an option of the question an agent asks |
| `interrupt` command | Stops an agent's turn |
| A question with each pane's activity | What an agent asks, with its options |
| Remote clients with a grant | Who they are (device, person), their role and scope; checked for every command, and what they are told filtered by scope |
| Who wrote a prompt, who answered | Recorded by floon, shown in the conversation |
| `presence` (later) | Who looks at an agent, who types |

## floon on a server

floon runs the same on a server as on a laptop: installed with the same
script, the agents installed and signed in there, and the folders they
work in. `floon serve` runs the engine without a window, under systemd
(or launchd), so that it keeps running when no one is logged in. The
terminal interface then connects to it, locally or over SSH, as a
client, and the app as another.

On a laptop, floon keeps the computer from sleeping while an agent
works and a device is paired (`systemd-inhibit`, `caffeinate`), as
long as the system lets it: a closed lid may still put it to sleep.

## Sharing, later

What sharing needs is in the shape from the start: people, roles and
scopes in every pairing; several devices per floon at the relay; the
engine checking every command against the client's grant; who wrote
what, recorded. What remains is the interface for it: inviting a
colleague with a link (a pairing with a role and a scope), presence,
and showing who answered.

A colleague who may write prompts may, through the agent, run commands
on the computer as its owner. Shared work belongs on a server, not on
a personal laptop.

## Order

1. **Engine**: conversations (Claude Code), questions, `prompt`,
   `answer`, `interrupt`. Tested without any connection.
2. **Remote and relay**: keys, pairing in the terminal interface and
   with `floon pair`, the relay, remote clients with grants; a test
   client in Rust.
3. **App**: pairing, home, agents, conversations, questions, prompts.
4. **Push notifications.**
5. **Codex, Gemini CLI, OpenCode** conversations; keeping the laptop
   awake.
6. **`floon serve`**, and the terminal interface as its client.
7. **Sharing**: invites, roles, scopes, presence.
