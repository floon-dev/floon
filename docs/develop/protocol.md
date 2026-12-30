# The protocol

How a program talks to floon: an interface, a [plugin](plugins.md), a script. It
connects as a **client**, calls floon's methods and is told events, in
[JSON-RPC 2.0](https://www.jsonrpc.org/specification). floon's own window
and the [mobile app](https://github.com/floon-dev/floon-mobile) are clients
like any other.

- [Reference](protocol-reference.md): every method with its parameters,
  result, errors and the right it needs, and every event.
- [`openrpc.json`](../../crates/protocol/schema/openrpc.json): the same for
  programs, as [OpenRPC](https://spec.open-rpc.org) with JSON Schemas
  (2020-12), to generate a client's types from.

## A client

This one, in Python, says when an agent waits for the user. It speaks
through its standard input and output, connected to floon:

```python
import json, sys

def send(**message):
    print(json.dumps({"jsonrpc": "2.0", **message}), flush=True)

send(id=1, method="initialize",
     params={"protocol": 3, "client": {"name": "bell", "version": "1.0"}})
send(id=2, method="events.subscribe", params={"events": ["agent.attention"]})

for line in sys.stdin:
    message = json.loads(line)
    if "error" in message:
        sys.exit(message["error"]["message"])
    if message.get("method") == "agent.attention":
        pane, why = message["params"]["pane"], message["params"]["attention"]
        print(f"{pane}: {why}", file=sys.stderr)
```

On floon's computer, floon listens on a Unix socket, `state.sock` in its
state folder, while it runs as a [service](architecture.md#the-socket):

```sh
socat UNIX-CONNECT:$HOME/.local/state/floon/state.sock EXEC:"python3 bell.py"
```

Such a client has all rights, as it runs as the user. Devices connect
through the relay ([connection](../design/connection.md)), with fewer.

## Messages

One JSON message per line, UTF-8, both ways:

```text
→ {"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocol":3,"client":{"name":"bell","version":"1.0"}}}
← {"jsonrpc":"2.0","id":1,"result":{"protocol":3,"revision":0,"server":{"name":"floon","version":"0.2.0"},"rights":["workspace",…]}}
→ {"jsonrpc":"2.0","id":2,"method":"project.create","params":{"root":"~/code/app"}}
← {"jsonrpc":"2.0","method":"workspace.changed","params":{"workspace":{…},"view":{…}}}
← {"jsonrpc":"2.0","id":2,"result":{"project":"01M95…","tab":"01M95…","pane":"01M95…"}}
→ {"jsonrpc":"2.0","id":3,"method":"agent.interrupt","params":{"pane":"01M95…"}}
← {"jsonrpc":"2.0","id":3,"error":{"code":-32020,"message":"No agent runs there","data":{"kind":"no_agent"}}}
```

- **`initialize` comes first**, and only once. The result says what floon
  is, what the client may do (`rights`), and which files it may bring with
  prompts (`attachments`). The client need not wait for it to go on.
- **Every request gets one response**, a `result` or an `error`, once it is
  done. What it changed is told before, to those subscribed: with the
  response, a client knows how things are. Requests may overlap; a slow one,
  such as a push, does not hold up the next.
- **Without an `id`**, a message is done and not answered, not even refused:
  for keys typed and the like.
- **Parameters go by name.** Batches are not taken.
- **floon asks plugins too:** a request from floon has an `id` of its own,
  and is answered as any other. They are `command.run` and
  `ui.act`; other clients are asked nothing.

## Errors

An error has JSON-RPC's `code`, a `message` to show people, and in
`data.kind` its name, to act on. Some say more in `data`: why git refuses
(`refusal`), an SSH server's key to trust. The reference has all
[errors](protocol-reference.md#errors), and with each method its own.

## Events

A client is told nothing until it subscribes (`events.subscribe`). Of each
event new to it, it is first told how things are, then every change. The
result names those it has the right to.

Some events come for what a client watches instead, and need no
subscription. Each call names all it watches from then on:

| Call | Events |
|---|---|
| `terminal.watch` | `terminal.screen` |
| `agent.watch` | `agent.conversation` |
| `files.watch` | `files.folder`, `git.status` |
| `files.find` | `files.found`, while folders are still read |

- **`workspace.changed`** has the projects, tabs and panes, which all share,
  and the client's **own view**: what it shows and which panels are open, for each project.
- **`workspace.overview`** has what floon works out for every interface:
  each pane's and tab's status and label, which agents wait and work. Show
  it rather than working it out again.
- **`workspace.focus`** has the terminal the user looks at in each project,
  in floon's own window: for what goes with it, such as a plugin's panel.
- **`workspace.activity`** has what runs in each pane, and what an agent
  asks: its `question`, answered with `agent.answer`.
- **`agent.sessions`**, the saved sessions, is long and sent whenever an
  agent works: subscribe only while it shows.
- **`agent.conversation`** starts with the last 200 entries and goes on with
  what changed. What came before is read a page at a time
  (`agent.read_earlier`), an image as it shows (`agent.read_image`).
- **`agent.read_work`** says when the agent of a saved session worked, with
  which tokens, what they cost at list prices, and which commits that led to
  ([how](../design/work.md)). Ask again once the session's `updated`
  changed. `agent.price_tokens` prices tokens kept from before.
- **`agent.models`** has the models and efforts the agent in a pane offers,
  and the one it goes on with; `agent.set_model` switches them. Where the
  agent would read the whole conversation again, it fails with
  `needs_confirmation` and the message to show, until sent `confirmed`.

## Screens

`terminal.screen` has what changed on a pane's screen since the last one
(`crates/protocol/src/screen_update.rs`):

```text
{"cols":80,"rows":24,"full":false,
 "lines":[{"y":3,"runs":[{"x":0,"width":4,"text":"$ ls","fg":{"indexed":2}}]}],
 "cursor":{…},"info":{…}}
```

- `full` is true at first and after a new size: then `lines` has every row,
  else only those that changed.
- A row is runs of text in one style, from its left edge. Columns after the
  last run are blank; colours and attributes left out are the defaults.
- `width` counts columns: a wide character takes two.

## Rights

Every method needs one right, and every event but a few too
(`crates/protocol/src/rights.rs`). `workspace`, `terminals`, `agents`,
`files`, `git` and `databases` each include a `.read`, such as `agents.read`,
which is enough to hear and read. One refused for a right it lacks finds it
in `data.right`.

| Client | Rights |
|---|---|
| On floon's computer, as the user | All |
| The user's device | All but databases, sync, others' sessions, devices, and the computer itself |
| A [plugin](plugins.md) | Those the user allowed |
| A guest | What is shared with them ([sharing](../design/sharing.md)) |

A guest is told without subscribing which sessions are shared with them
(`sharing.shared`), and when one no longer is (`sharing.unshared`). Of
events and screens they get what is about those. What they may not do is
refused with `not_allowed`.

## A device's connection

Through a paired device's connection go also:

- **Web apps:** the browser's connections, as messages that start with a
  zero byte, which no JSON does ([web apps](../design/web-apps.md)).
  `project.preview_refused` says that a page reached for a server its
  project does not allow.
- **Notifications:** `notifications.set` says how to reach the device while
  its app is `away` ([notifications](../design/notifications.md)).

## Values

- Methods and events are `group.name`; names, fields and values are
  `snake_case`.
- Ids of projects, tabs and panes are ULIDs, as text. The id of a request is
  the client's choice: text or a whole number.
- Sets of flags are lists of names: `["shift","ctrl"]`.
- Paths are those of floon's computer. `~` is its home folder where a
  project's folder is given.

## Versions

- **`PROTOCOL_VERSION`** is raised when something is removed or renamed, or
  changes its meaning. A client of another version is refused with
  `unsupported_protocol`, and told floon's.
- **`PROTOCOL_REVISION`** is raised with every addition: a method, an event,
  an optional field, a new value.

**Read leniently:** floon may be newer than the client. Skip events, fields
and values you do not know. A method an older floon does not know is answered
with `method_not_found`.

## Changing it

The reference and `openrpc.json` are generated from the Rust types and
their comments, and a test fails when they are out of date. After a change:

```sh
mise run protocol-schema
```

A new method needs its right (`rights.rs`), its result and errors
(`methods.rs`), and shows up in `crates/protocol/tests/rights.txt`. A release
fails when the protocol changed since the last one while neither number was
raised (`scripts/check-protocol.sh`); descriptions do not count.
