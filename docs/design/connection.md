# How phones and other computers reach floon

You start an agent on your laptop, or on a server that runs around the
clock, and walk away. Your phone reaches it from anywhere. This page is how
that is safe and simple; what the app shows then is in
[conversations.md](conversations.md).

## Principles

- **Dead simple to set up.** Open the app, scan the code floon shows,
  confirm in floon. Nothing to configure, no account.
- **Works from anywhere.** Both sides connect out to a relay; neither needs
  an open port or the same network.
- **The relay sees nothing.** Everything between a device and floon is
  encrypted end to end, notifications too.
- **Many to many.** One app works with several floons, one floon with
  several devices.

## The parts

| Part | What it does |
|---|---|
| `crates/remote` | floon's side: its key, pairing, the paired devices, notifications |
| `crates/guest` | floon as the one that connects: to a [shared session](sharing.md), or to another computer of the user's |
| `crates/e2e` | What both ends agree on: links, handshake, messages in frames |
| `crates/relay` | The relay, the program `floon-relay`, and what travels through it |
| `floon-mobile`, `src/link` | The app's side |

```text
 phone ──wss──┐                    ┌──wss── floon (laptop)
 tablet ──wss─┼──► relay.floon.dev ┼──wss── floon (server)
              │   routes ciphertext│
              │   sends pushes ────┼──► FCM ──► phone
```

The relay is not floon: it runs no agents. It is floon's own service at
`relay.floon.dev`, in this repository because it shares its messages with
`remote` and is tested with it. Its address is a setting for development
and tests, not for running one's own.

## Keys

- **A floon** has a key pair, made the first time it is needed and kept in
  its data folder (mode 0600). The public key is its address at the relay.
- **A device** has one too, in the Android Keystore or the iOS Keychain; a
  computer that connects has it in its data folder.
- **A person** is whose device it is: the owner, or a guest of a shared
  session. That decides what the device may do
  ([architecture](../develop/architecture.md#who-may-do-what)).

floon keeps who is paired; the relay only which device keys may reach which
floon key.

## Pairing

1. In floon, **Connect › Your phone or computer** in the status bar (or Alt+P), then *Add your
   phone*. floon makes a one-time secret, tells the relay to expect the
   token made from it, and, once the relay knows it, shows a QR code for 5
   minutes, good for one pairing. For a floon without a window, `floon
   device add` does the same in the command line, also over SSH.
2. The QR code holds a link: `https://floon.dev/pair#1.<relay URL>.<floon
   key>.<secret>`, each part in URL-safe Base64, the `1` its version. The
   app scans it (the system's code scanner where there is one, else the
   camera), or takes it pasted. What follows `#` never leaves the phone.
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
`{"sync": …}`, the owner's person id and sync key (see [sync.md](sync.md)).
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

### Encryption

The [Noise protocol](https://noiseprotocol.org)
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

Inside runs [floon's protocol](../develop/protocol.md) as it is.

### The relay

Its protocol is small (`crates/relay/src/wire.rs`). Over one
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
  is online, and later when that changes;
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
