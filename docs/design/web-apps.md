# Web apps

A project's web app runs on the computer; the phone opens it at the same
address, through the [connection](connection.md) floon and the phone have.

A project on the computer often is a web app served there: by nginx at
`http://shop.localhost`, by Laravel Herd or Valet at `http://shop.test`,
by Docker at `localhost:8080`, by a Node dev server at `localhost:3000`,
with its Vite dev server at `localhost:5173` and a WebSocket server at
`localhost:8080`. On the phone, the app opens it at that same address,
with the conversation one tap away, and floon carries every request to
the computer through the device's encrypted session.

## What the owner sets

In floon, a project's settings hold its web
app (`Preview` in `crates/model`): its address, the further servers its
pages load from (*Also*), and a switch. Off, nothing reaches it, and the
addresses are kept. Saved, turned off or changed, the connections open to
it end at once.

## How it travels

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

## What is refused

What floon refuses, it answers with a page that says why and what to do
in floon: the web app is off, the server is not allowed, nothing answers
there. A server a page reached for but may not, floon tells the app
(`project.preview_refused`), which offers to allow it with a tap
(`project.allow_preview_origin`, which adds that one server): only the web app's
address is set in floon beforehand. Servers that control the computer or
hold its data (SSH, Docker, databases, debuggers:
`Origin::controls_the_computer` in `crates/model/src/preview.rs`) are
neither offered nor allowed from a device; they can still be allowed in
floon, in the project's settings.

## Who may

The owner, and a guest while a session of the project is
shared with them with its web app (`preview::opens_web_app`): they reach
that project's servers only, through the owner's floon, and are not
offered to allow others.
The web app runs on the owner's computer with its data: whoever opens it
works with that data.

## Limits

A web app that asks for HTTP credentials itself (Basic or
Digest, as a staging password) shows its `401` page: the app's browser
would answer with the key, so floon keeps both the key and the request
for credentials from going further. Its own login pages work as ever.
A web app served only over TLS with a local certificate
(Herd's or Valet's `secure`, mkcert) does not open: the phone does not
trust that certificate. Most also serve plain HTTP, which does.

## Speed

Pages travel through the relay, which lets each connection
send 2 MB a second, 16 MB at once: floon keeps below it and waits rather
than have its connection ended. A page in development, with its scripts
unbundled, loads within what may go at once.
