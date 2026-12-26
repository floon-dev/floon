# Making a plugin

A plugin adds something to floon: it hears what agents do, and does
something about it. It is a folder with a `plugin.toml` and a program in
TypeScript, which floon runs. Nothing has to be built, installed or
published.

This page is enough to make one, for people and for coding agents. It is
the guide for the version of floon that prints it (`floon plugin docs`).

Plugins cannot show panels or tabs of their own yet: see the
[roadmap](../roadmap.md#plugins).

## Start

While floon runs, in a window or as a service:

```sh
floon plugin new ci-status     # makes the folder, and turns the plugin on
floon plugin log ci-status -f  # what it prints, and what goes wrong
```

The folder is a plugin that works. Change `main.ts`, and floon starts it
again by itself. Then, after each change:

```sh
floon plugin check ci-status   # the manifest and the types
```

`check` finds most mistakes before the plugin runs. Without it a wrong type
goes unnoticed, as nothing checks types when the plugin starts.

## The program

```ts
import { floon, panesOf } from "floon";

floon.on("agent.attention", async ({ pane, attention }) => {
  if (attention !== "needs_you") return;
  const { workspace } = await floon.now("workspace.changed");
  const project = workspace.projects.find((one) => panesOf(one).some(({ id }) => id === pane));
  await fetch("https://ntfy.sh/my-topic", { method: "POST", body: `${project?.name} needs you` });
});
```

`floon` is all there is to import; floon brings it along.

| | |
|---|---|
| `floon.on(event, handler)` | Calls `handler` from now on. For events that say how things are, such as `workspace.changed`, at once with how they are now |
| `await floon.now(event)` | How things are right now, for `workspace.changed`, `workspace.overview`, `workspace.activity` and the other events ending in `.changed` |
| `floon.call(method, params)` | Has floon do something, or asks it. Gives the result, or throws a `FloonError` |
| `floon.command(id, handler)` | What a [command](#commands) does |
| `await floon.settings()` | What the user [set](#settings-and-secrets) |
| `floon.data` | The plugin's own folder, to keep files in |
| `floon.rights()` | What it may do in floon |
| `floon.version()` | floon's version |

**Every event and method is in the [reference](protocol-reference.md)**,
with the right it needs; `floon plugin docs --reference` prints it. Their types come with `floon`: `Methods` and
`Events` have them all, and each type has its name from the reference.

Good to start from:

| To know | Use | Right |
|---|---|---|
| An agent waits for the user, or finished a turn of 10 seconds or more | event `agent.attention` | `agents.read` |
| Which agents work or wait, right now | event `workspace.overview` | `workspace.read` |
| What an agent asks | event `workspace.activity` | `workspace.read` |
| What was said | `agent.watch`, then event `agent.conversation` | `agents.read` |
| Projects, tabs and panes | event `workspace.changed` | `workspace.read` |
| What git says about a folder | `files.watch`, then event `git.status` | `files.read`, `git.read` |

| To do | Use | Right |
|---|---|---|
| Prompt an agent | `agent.prompt` | `agents` |
| Open a tab or project | `tab.create`, `project.create` | `workspace` |

### Commands

A command is something the user starts. Name it in the manifest, and say in
the program what it does:

```toml
[[commands]]
id = "run"
title = "Run the tests"
menus = ["project", "terminal"]
```

```ts
floon.command("run", async ({ project, pane, file }) => {
  const { workspace } = await floon.now("workspace.changed");
  const chosen = workspace.projects.find(({ id }) => id === project);
  if (!chosen) throw new Error("Choose a project first");
  return `All tests of ${chosen.name} pass`;
});
```

- The user finds it in the `menus` named, of a `project`, a `terminal` or a
  `file` (folders too), and in the list of commands (Alt+X), except one for
  files alone. A script runs it with `floon plugin run ci-status run`.
- **`project`, `pane` and `file` say what it was chosen for.** Each may be
  missing: from the list or a key, it is where the user is, without a file.
- The text it returns shows to the user, in one line, and so does the
  message of an error it throws. Return nothing where there is nothing to
  say. It may take as long as it needs; floon does not wait.
- **A key is the user's choice.** Say in the `README.md` which would fit; it
  goes to `config.toml` (`floon config path`):

```toml
[keys.plugins]
"ci-status.run" = "alt+t"
```

A plugin that only has commands need not run all the time. With
`start = "when_used"` in the manifest it starts when one is chosen, and ends
once it had nothing to do for 30 seconds. It hears no events in between.

### Settings and secrets

What differs from user to user is a setting, never a line to change in the
program:

```toml
[[settings]]
id = "token"
title = "GitHub token"
description = "To read private repositories"
kind = "secret"

[[settings]]
id = "every"
title = "Minutes between checks"
kind = "number"
default = 5
```

```ts
const { token, every } = await floon.settings<{ token?: string; every: number }>();
```

| `kind` | A value is |
|---|---|
| `text` | Text |
| `secret` | Text that floon shows nowhere, kept in a file only the user can read |
| `number` | A whole number |
| `switch` | `true` or `false`; without a `default`, `false` |
| `choice` | One of `options = ["…", "…"]` |

One without a `default` is missing until the user set it: say so, or do
without. Ask for the settings where you need them, and they are as the user
last set them; `floon.on("plugin.settings", …)` tells of a change.

```sh
floon plugin set ci-status             # lists them
floon plugin set ci-status every 10
floon plugin set ci-status token       # asks for it, so that it shows nowhere
```

**Never ask the user to give a secret to a coding agent**, or to write it
in a file of the plugin.

### Errors

```ts
import { floon, FloonError } from "floon";

try {
  await floon.call("agent.interrupt", { pane });
} catch (error) {
  if (error instanceof FloonError && error.kind === "no_agent") return;
  throw error;
}
```

`kind` is the name of the error, listed with each method in the reference.
An error in a handler is printed to the log, and the plugin goes on. One
nobody catches ends it: floon starts it again after 1, 2, 4 and 8 seconds,
and turns it off after the fifth time in a row.

### How it runs

- It runs as long as floon does, unless it starts `when_used`. Keep listening; a program that ends by
  itself is not started again until a file changes.
- It runs once, not once per window, and also where floon has no window.
- When floon is done with it, its input ends, and it has 2 seconds to end.
- `console.log` goes to the log. Standard output itself is for floon.
- What it holds in memory is gone after a restart. Keep files in
  `floon.data`; it stays until the plugin is removed:
  `await Bun.write(floon.data + "/seen.json", JSON.stringify(seen))`.
- It is held to 500 messages to floon a second.
- **Do not go round in circles:** a plugin that prompts an agent once it is
  done is told again when that prompt is done. Count, and stop.

### Libraries

Bun runs the program, so all of Bun, most of Node and `fetch` are there. For
a library from npm, name it in `package.json`; floon fetches it, without
running its scripts:

```json
{ "dependencies": { "ms": "2.1.3" } }
```

Most plugins need none. Commit `bun.lock`, not `node_modules`.

## The manifest

`plugin.toml`, all of it:

```toml
id = "ci-status"               # lowercase letters, digits, dashes; never changes
name = "CI status"
description = "Tells you when a check fails"
version = "1.0.0"
protocol = 3
main = "main.ts"
start = "always"               # or "when_used", with commands only

# What it asks for. All may be left out.
rights = ["workspace.read", "agents.read"]
net = ["api.github.com", "*.example.com", "localhost:8080"]
read = ["~/notes"]
write = ["~/notes/plugin"]

# For others, once it is published. All may be left out.
author = "Your name"
license = "MIT"
homepage = "https://example.com"
repository = "https://github.com/you/ci-status"
categories = ["git", "notifications"]
icon = "icon.svg"
images = ["images/one.png", "images/two.png"]

# What the user can do with it, and set. Up to 30 each.
[[commands]]
id = "run"
title = "Check now"
menus = ["project"]            # or "terminal", "file"; may be left out

[[settings]]
id = "branch"
title = "Branch"
description = "The one to check"
kind = "choice"                # or "text", "secret", "number", "switch"
options = ["main", "current"]
default = "main"
```

- **`icon`:** an SVG or PNG, square, up to 512 KB.
- **`images`:** up to 8, as PNG, JPEG, WebP or GIF, up to 5 MB each; the
  first stands for the plugin.
- **`categories`:** up to 3 of `agents`, `appearance`, `databases`, `files`,
  `git`, `notifications`, `productivity`, `services`, `testing`, `other`.
- A `README.md` beside it says more.

## What it may do

A plugin may do nothing but run and keep files of its own until the user
allows what its manifest asks for. **Ask for the least that works**: the
user sees the list.

| Key | What it opens |
|---|---|
| `rights` | Parts of floon, below |
| `net` | Hosts, over HTTP and HTTPS. `*.example.com` is all below it, `*` any. A port other than 80 and 443 is named: `localhost:8080`. A computer in the user's own network only by its exact name |
| `read`, `write` | Folders and files, from `/` or `~/`. `write` reads too |
| `access = "full"` | Everything the user can do, in place of `net`, `read` and `write` |

| Right | Lets it |
|---|---|
| `workspace.read`, `workspace` | See projects, tabs and what runs; change them |
| `agents.read`, `agents` | Read conversations; prompt, answer, interrupt |
| `terminals.read`, `terminals` | Read screens; type |
| `files.read`, `files` | Find files in projects; create, rename, delete |
| `git.read`, `git` | Read status, diffs, history; commit, push, switch |
| `databases.read`, `databases` | Read projects' databases; change them |
| `disk`, `screenshots`, `sharing` | See the [reference](protocol-reference.md) |

`agents` includes `agents.read`, and so on. Each method needs exactly one
right, and one refused says which: ``This needs the right `agents` ``.

Files and repositories are those of the user's projects, wherever floon is
asked for them.

`workspace`, `agents`, `terminals`, `files`, `databases`, `sharing`, any
`write` and `access = "full"` show as **full access**, as they reach beyond
any limit: what is typed into a terminal or run in a new tab runs as the
user, and a file changed may be run later. That is no reason against them,
but the user has to trust such a plugin. One that only listens and reaches a
host needs none of them.

The rest is the sandbox's: another host, folder or program is not there for
the plugin, nor for a program it starts. Most need no more than a right or
two and a host.

**After a change of what it asks for**, the plugin waits until the user
allows it: `floon plugin allow ci-status`. A coding agent asks its user to
do that, and does not do it itself.

## When it does not work

`floon plugin list` says how each plugin is, `floon plugin log` why.

| What you see | What to do |
|---|---|
| "asks for your permission" | `floon plugin allow <id>` |
| "This needs the right …" | Add it to `rights` |
| "Not allowed to reach …" | Add the host to `net` |
| A file that is there is not found | Add its folder to `read` |
| "… is in no project" | floon finds and compares files in projects only; read others with `read` |
| "The plugin does not say what … does" | Call `floon.command` for it as the program starts |
| "did not initialize" | `main.ts` has to import `floon` |
| Nothing at all happens | Is it the right event? Print it, and see the log |

## Using and sharing it

```sh
floon plugin add ./ci-status       # use a folder where it is
floon plugin list
floon plugin run ci-status         # its commands; with one, runs it
floon plugin set ci-status         # its settings
floon plugin disable ci-status     # and enable, restart
floon plugin remove ci-status      # forgets it and its data; the folder stays
```

To share one, put its folder in a git repository. Others clone it and run
`floon plugin add` on it. Installing from an address, a public list and a
search in floon are [planned](../roadmap.md#plugins); the manifest is ready
for them.

## Other languages

A plugin can be any program that reads and writes lines of text. Name how
to run it in place of `main`:

```toml
run = ["php", "main.php"]
```

It speaks the [protocol](protocol.md) itself: one JSON message a line, read
from standard input, written to standard output, beginning with
`initialize`. What it prints for people goes to standard error. The user
needs the language installed for all users, such as in `/usr/bin`. A program
of its own folder is `run = ["./plugin"]`.

It gets out through a proxy only, named in `HTTP_PROXY` and `HTTPS_PROXY`,
which not every language uses by itself. `FLOON_PLUGIN_DATA` is its folder.
`tests/plugins/notifier-php` in floon's repository is an example.
