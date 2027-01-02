# Plugins

A plugin adds something to floon without changing floon. How to make one is
in the [guide](../develop/plugins.md); this is how floon runs them, and why
that way. What is not built yet is under [To come](#to-come).

## The idea

A plugin is **a folder with a `plugin.toml`**, and mostly a program beside
it, in TypeScript. floon's service starts the program and speaks the
[protocol](../develop/protocol.md) with it over its standard input and
output, as with every other client. The program does the work and says
*what* to show; each interface decides *how* it looks.

What follows from that:

- **It belongs to the service, and to no interface.** It works in the
  window, with `floon serve` on a server, and in any later interface. A
  plugin never learns which interface shows it, and interfaces manage
  plugins through the protocol (`plugin.*`), as `floon plugin` does.
- One that crashes or hangs takes nothing else with it.
- It can do whatever a program can once the user allows it, and gets every
  new method of the protocol without the plugin system growing.
- One used only by its author and one installed from a list are the same
  thing, in the same folder layout.

Everything it adds is to stand in the manifest, so that floon can show it
without starting it. What a list needs, such as the icon, pictures,
categories and links, stands there already and is checked from the start.

## In the code

`crates/plugins`, a part beside the engine as devices and updates are:

| Module | What it does |
|---|---|
| `service` | Keeps the list, and carries out `plugin.*` |
| `manifest`, `access` | What a plugin is and asks for; whether that was allowed |
| `runner`, `program` | One plugin kept running; one run of its program |
| `sandbox`, `proxy` | What limits it on Linux and macOS; its way to the web |
| `fetch`, `sdk` | Bun and TypeScript; the module `floon` with its types, generated from the protocol |
| `work`, `showing`, `fit`, `settings` | What a program is asked to do; views that show and questions that wait; what it shows made fit to be shown; what the user set |
| `scaffold`, `watch`, `log` | `new` and `check`; changed files; what it prints |
| `list`, `listing`, `publish` | The public list; what a plugin needs to be on it; its entry there |

To the engine it is a `WireClient` with the rights the user allowed, and
nothing else about it is special.

Plugins run in the first window's floon or the service, once, as the user's
devices do. Further windows with a workspace of their own have none.

## The language

**Plugins are written in TypeScript and run by [Bun](https://bun.com), in a
sandbox that floon puts around it.**

- **Coding agents write it well**, and its types let them find their mistakes
  before a plugin runs: `floon plugin check` checks them against floon's own.
- **One folder runs everywhere.** Nothing is compiled, for no platform.
- **One program to bring along.** floon fetches a fixed version of Bun with
  the first plugin, compares its checksum and keeps it for itself: 64 to
  76 MB to download, 160 MB on the disk. The user installs nothing, and
  floon itself stays as small as it is. Who develops plugins gets
  TypeScript's checker too, as Bun checks no types.

Bun is the lightest by far. Measured on a laptop: a small plugin, ten of it
side by side, each after 200 answers of 50 rows:

| | Ready after | One alone | Ten together |
|---|---|---|---|
| Bun 1.5 | 13 ms | 30 MB | 78 MB |
| Deno 2.9 | 35 ms | 52 MB | 266 MB |
| Node 24 | 54 ms | 58 MB | 269 MB |

An answer takes under 0.2 ms with each. Bun goes on waking up for some
seconds after its last work, then rests fully.

**Another language is possible**, with `run = ["php", "main.php"]` in place
of `main`: the protocol and the sandbox are the same. Such a plugin needs
its language installed, and floon says so before installing.

### The sandbox

Bun itself holds a program to nothing. So floon has the system do it, the
way Codex and Claude Code hold the commands they run:

- **Linux:** bubblewrap, a small program most desktops have already, as
  Flatpak uses it. The plugin sees a computer with only the folders it was
  given, no other processes and no network.
- **macOS:** Seatbelt, through `sandbox-exec`. It does not end with floon as
  bubblewrap does, nor does a plugin with full access on either system: there
  floon's own program stays beside the plugin's, and ends it once floon is
  gone, also where it hangs.
- **Hosts:** the one way out is a proxy in floon, which lets the hosts of the
  manifest through and looks no other name up.

It holds for the programs a plugin starts too, where Deno's limits end.

floon's own program is the first thing that runs in the Linux sandbox: it
opens the proxy's port there, hands it out to floon, and becomes the plugin.
Starting takes under 10 ms more; answering takes no longer.

`tests/plugins/troublemaker` tries what it may not: reading the user's
files, changing its own code, another host, going around the proxy, a
server on the same computer, floon's and Docker's sockets, other processes,
and the same through a program it starts; and through floon, files outside
the projects and a repository it made to have git run a program.

Landlock, tried first, holds as well and starts faster. But it only refuses
what bubblewrap does not even show, and it limits connections from Linux 6.7
on only. Codex moved from it to bubblewrap.

Where floon cannot limit a plugin, as without bubblewrap, it says so and
treats every plugin as having full access. The proxy speaks HTTP(S); other
connections, to a database for example, come when a plugin needs them.

What the sandbox does not do: it does not filter system calls (seccomp), and
sets no limit to memory or processor time.

### What others do

| | Plugins are | Learned |
|---|---|---|
| Raycast | TypeScript, in a Node it fetches itself; JSON-RPC over standard input and output; what to show as data, drawn by the app | The same shape. It first built in a small JavaScript engine and gave it up: developers missed the libraries they know |
| VS Code | TypeScript, in a process beside the editor; what a plugin adds is in its manifest; started when needed | The manifest and the late start. No limits on what an extension does, and malicious ones were installed millions of times |
| Zed, Zellij | WebAssembly, in practice from Rust | Safe and fast, but has to be compiled, and few languages work well |
| Omarchy | QML and a manifest, run inside its shell; a folder or a git address is enough; a list on the web, a `validate` command, a prompt for coding agents | How easy it is to start and to share. Its plugins are bound to one interface and not limited |
| Figma | JavaScript in an engine of its own, compiled to WebAssembly; the hosts it may reach are in the manifest | Hosts by name, shown to the user. The engine lacks what Node and the browser have |

## Trust

A plugin is limited twice: its `rights` say what it may do through floon,
and `net`, `read` and `write` which hosts and folders its program reaches.
Without them it reaches its own folder and nothing else. Programs it starts
are held to the same.

**`accounts` lets it ask a host as the user**, with the sign-in git has, so
that nobody makes tokens and no plugin keeps one (`accounts.rs`). floon makes
the request and hands over the answer:

- The plugin never gets the sign-in: it is added outside the sandbox, kept in
  memory only, and dropped when an answer leads to another host.
- It reads all the user can read there; the line they allow says so. A
  token's own limits are too coarse and differ from host to host.
- Anything but a GET or HEAD is asked of the user, with address and body as
  floon sees them, not as the plugin tells it. That keeps such a plugin from
  having full access.
- Only HTTPS, and only the host named and its `api.`.

**Some of what it may ask for reaches beyond any limit,** and floon shows
such a plugin as having full access (`access::is_full`):

- `terminals`, `agents` and `workspace`: what is typed, prompted or run in a
  new tab runs outside the sandbox.
- `files` and any `write`: settings of a shell, or of git, are run later.
- `databases`: SQL reads and writes files, and with some servers runs
  programs.
- `sharing`: who is invited may prompt an agent.
- `access = "full"`, or reading the whole home folder.

**What is left, floon does for it only within the projects** (`check_in_projects`
in the engine). Otherwise `git.read` would read any file, and in a
repository the plugin made in its own folder, git would run any program:
its settings can name some. floon's own folders do not count, even where a
project holds them.

- Nothing runs before the user allowed it, with its rights listed. A
  manifest that asks for more asks again.
- A plugin in a project's folder is never started by itself: cloning a
  repository must not run code.
- Some rights no plugin may ask for: the user's devices, plugins, sync,
  joined sessions, stopping and updating floon.
- floon's own folders stay hidden, also in a folder the user allowed.
- `read = ["projects"]` is the projects there are, not the folders there were
  when it was allowed: the sandbox is made with them, so the plugin starts
  again when they change. A project that holds the home folder is left out,
  as reading that is full access.
- Libraries come from npm, fetched in the sandbox and without running their
  scripts.
- Bun stays replaceable: plugins speak only the protocol, and use what Node
  and the browser have too.

## One gone wrong

floon never waits for a plugin, and holds it to a pace: 500 messages a
second, 4 MB a message, 64 requests at once, 1000 printed lines a second,
2 MB of log. One that crashes starts again after 1, 2, 4 and 8 seconds and
stays off after the fifth time. One that leaves what floon says unread for
30 seconds has hung, and is started again too. When a run ends, everything
it started ends with it.

## From a repository

- **floon keeps a copy** of the newest commit in its own folder, fetched with
  the user's own git, so private repositories work as they do elsewhere. It
  is code nobody checked: hooks do not run, links in it are written as text,
  submodules are left out, and git may use https and ssh only.
- **A copy is what its author released.** The plugin cannot change it, and
  floon does not watch it, as it does a folder someone works on.
- **Nothing updates by itself.** Once a day floon compares the commit with
  the repository's and reads the version where that is another. It installs
  when the user says so, as an author's account may be taken over.
- **An update takes the place of the old copy in one move**, and the program
  starts again. Asking for more waits, as with every plugin.

## Commands and settings

- **floon asks, the plugin answers.** A command chosen is a request to the
  plugin (`command.run`), as every other is one to floon; its answer or
  error goes to whoever chose it. Hooks and providers can be more requests
  of this kind.
- **An interface shows what plugins have, and floon runs it.** Menus, the
  list and `floon plugin run` all send `plugin.run`, so another interface
  needs nothing but to draw them. Phones and guests may not yet.
- **A key is the user's to give.** A plugin that could take one would take
  it from a terminal's program.
- **Settings are floon's to keep**, in one file only the user can read.
  Interfaces are told that a secret is set, never what it is.
- **A `when_used` plugin rests** until one of its commands is chosen or one
  of its views shows, and again after 30 seconds without either. What it was asked while it crashed
  fails with it, and is not tried again: it may have done half of it.

## What it shows

No fixed set of building blocks is enough for every idea. So there are
three ways, and a plugin takes the one that fits:

1. **Blocks.** The plugin sends data: lists with a status and actions,
   tables, text to read and to write, figures, charts, filters, progress,
   buttons. floon draws
   them in its own look, in every interface. Right for most plugins.
2. **A terminal program.** A tab runs any program for terminals, one like
   `lazygit` too. Free to draw anything; needs an interface with terminals,
   and full access, as what runs in a terminal is beyond the sandbox.
3. **A web page**, later: the plugin serves it, and the browser opens it,
   the phone through the tunnel that projects' [web apps](web-apps.md) use.

How blocks go to and fro:

- **Only what shows is worked out and sent.** Each interface says which
  views it shows (`plugin.watch_views`). The engine keeps the union and
  tells the plugin (`ui.shown`), which answers with content (`ui.show`). The
  engine keeps the last content of each view that shows, for an interface
  that comes later, and passes it to those that show it.
- **Content is replaced as a whole.** From a click to the screen, 2000 rows
  take 5 ms more than 20; telling only what changed would make every plugin
  and interface harder to write. The module says nothing where nothing
  changed.
- **One can look apart** (`apart` in `plugin.watch_views`): the same view for
  the same project, with what was chosen in it kept separately. `floon plugin show`
  does, so that an agent that searches a page does not turn it over in the
  user's window. The module keeps what was chosen (`keep`), and forgets it when
  such a view closes. A program in another language is not told of it, and
  shows the same to all.
- **What the user writes is theirs at once** (`editor`). The window has the
  text and draws each key without the plugin; the plugin is told after that,
  the latest text, one change at a time. Each change says what the text said
  `before`: if the plugin's says something else by now, as an agent wrote into
  it, it does nothing and answers `stale`. The window then merges both
  changes, line by line, and tells it again. So nobody's text is lost, and no
  plugin has to merge anything. What the user does with the text, such as
  sending it to an agent, waits until the plugin has all of it. A change it
  fails to take is told once more then; if that fails too, the user gets on.
- **An action is a name to floon** (`ui.act`) and a function in the module.
  It is named by the content it stood in, so that a click on a row that just
  moved does what the row said, or nothing.
- **What was chosen may lead somewhere:** the answer names a project, tab or
  terminal, and the interface it was chosen in goes there. A plugin cannot
  move the user by itself.
- **What is shown is made fit first** (`fit`): no control characters, which
  could move a terminal's cursor, lines cut, and at most 200 blocks and
  2000 rows. A message of more than 8 KB counts as several to the pace.
- **A page is a tab of the workspace** and names plugin and view, so it is
  there after a restart, also while its plugin is off. Clients that may not
  show plugins, such as phones, are not sent such tabs.
- **Questions wait in the service**, not in a window: they outlive the
  interface they came up in, every interface has them, and the first answer
  counts. One that just came up takes no answer for half a second, as the
  user may have been typing.
- **A chart is amounts, not a drawing.** The plugin says what they are of and
  how each reads; an interface chooses the shape that fits its room, and the
  colours. Those follow the place of a series, so that one keeps its colour
  from chart to chart. Neighbours differ for the colour blind too, on dark
  and light backgrounds (`Theme::series`).
- **A row says how much it is apart from its details** (`amount`), so amounts
  line up and stay whole where a detail has no room.
- **A title and a detail have a tone each** (`tone`, `detail_tone`), so a long
  list can be read at a glance. What is under way in it breathes: a faint
  background comes and goes (`Theme::glow_band`), where the theme cannot mix
  one only a dot. A spinner would draw the eyes to it, and another place
  already shows one for the same agent.
- **Where a view is scrolled to is the interface's to know,** so following the
  end of a list is too: the plugin only says that its newest row is the last
  (`follow`). It ends when the user scrolls away, not when a row further up
  opens a line.
- **What narrows a view down stays at its top** while the rest scrolls, unless
  that would leave it less than two thirds of the height.
- **How strong a line is says how much it parts.** What is open stands in a
  frame with a little of the accent, and a blank line around it; what is closed
  is a line with its name; within a frame, quiet names part it, without lines.
  A blank line there would part more than the frame does, so there is none.
- **What is chosen is what is open.** A row that opens as a card has no second
  mark for being chosen: the plugin opens it as it is chosen, and the interface
  asks to close it once the user goes on, or clicks it again. So it needs no
  arrow, and what was closed with the mouse is no longer marked: with the keys
  it is, to show where they are.
- **Headings that open and close tell the same.** Where one has no room for a
  part of its detail, all leave that out: else it would seem to be missing.
- **What stands before amounts ends in one column,** in all lists of a view and
  in what is open. For that a card has no button for its menu, either: a right
  click opens it.
- **At its top a list stays there** when something opens. Further down, what the
  user chose stays where it is instead, and what is above it moves.
- **A panel can go with the terminal the user looks at** (`workspace.focus`).
  It is the one of floon's own window: a phone looks at something else.
- **What is typed shows at once,** drawn by the interface, which asks the plugin
  for one text at a time and then for the latest. So a slow plugin never
  holds up a key, and no texts queue up. What the plugin says the field
  says counts only while the user is not typing. The kit gives the field's
  action the same name each time, as what is found changes under it.
- **What an action copies** is cleared of control characters: it may be pasted
  into a terminal.
- **It cannot be a nuisance:** 5 notices in 10 seconds, 5 questions waiting,
  and everything it shows names the plugin.

## To come

### What a plugin can add

| Kind | Example | Needs |
|---|---|---|
| **Reacts to events** | "Claude needs you" to Slack; tests after each turn | Built: events and methods |
| **Commands**, in the list of plugins, by shortcut, on the command line | "Send failed check to agent" | Built |
| **Panels**, in the sidebars beside Files, Git and Database | Pull requests, issues, containers | Built |
| **Tabs**, a whole page in the main area | A task board | Built |
| **Marks** on a project, tab, agent or commit, and in the status bar | "CI failed" | Built |
| **Notices and questions** to the user | "Deploy to production?" | Built |
| **Settings**, drawn by floon | A token, a channel | Built |
| **More blocks:** Markdown, a board with columns | Notes, tasks | Later |
| **Themes**, prompts | A colour theme | Later, no program |
| **Hooks**, asked before something happens | Refuse a commit with secrets in it | Later |
| **Providers**, floon asks the plugin for what it does itself today | A fifth agent, another kind of database | Later |

### What the protocol gains

- **More that floon asks of plugins**, for hooks and providers.

### Where plugins show up

Built for thirty plugins, not three: **a plugin offers, the user decides.**
Installing one adds nothing to a menu, a bar or the sidebars.

- **One list has everything plugins do,** behind **Plugins** in the bottom bar,
  Alt+X, and one entry, **Plugins…**, in the menu of a project, a terminal, a
  file and the `+` of the tabs. It has what goes with the thing it was opened
  for. Each plugin is one row, however many commands it has, and says there
  what it has to say; what was used last comes first, and a search goes
  through all commands, pages and panels.
- **Panels stand in the sidebars, where the user wants them.** How that works
  is a page of its own: [Panels](panels.md). A plugin says that it has a panel,
  never where it goes, and none opens by itself. Many plugins need none: a game
  runs in a tab, a report is a page.
- **A program can have all the room.** Beside a tab started with `wide` both
  sidebars are folded to their strips. Nothing is put back afterwards, as
  nothing changed: how the sidebars are beside such tabs is kept apart, also
  when the user opens one there, so a program that crashes leaves no trace. The
  bars stay: they take two rows, and have the tabs and the agents that wait.
- **A panel has one name,** the same in every place and at every width, and
  the user cannot change it: docs, texts and people talk about the same thing.
- **The bottom bar has one message of plugins,** the most important. The list
  has the others.
- **What was used last is part of the view** the service keeps for each window
  (`view.use_plugin`).

### The Plugins dialog

As editors have it: the installed plugins on the left, the chosen one on the
right, with a switch, what it may do, its settings and its log, and buttons to
allow, restart, update and remove it. **Discover**, its other side, has what a
search of the public list finds in the same places, with a button to install
it.

- **It opens with the one that waits for the user,** and floon's bottom bar
  marks **Plugins** while one waits or failed. What is allowed is what was
  shown: if a plugin comes to ask for more under the user's hand, a click
  does not count for a moment.
- **A setting counts at once,** a text once it is whole: with Enter, or by
  going on. There is no button to save, so nothing is forgotten.
- **Installing is one agreement.** Discover shows what a plugin asks for beside
  the button, and floon sends that along (`allow` of `plugin.add`). It starts at
  once if it asks for no more than that; else it waits, as any other does.
- **The search has the keys at first,** and the arrows go through what was found
  meanwhile. Enter goes to the button, and only the next one presses it.
- **A plugin is used from its page.** **Use it** lists its pages, panels and
  commands, and the button at the end does the first of them, so that whoever
  just installed one sees what to do with it. The dialog closes for it.
- **Everything in it goes through the protocol,** the end of a log too
  (`plugin.read_log`), and how rights and states read is said in the
  protocol crate. A desktop app has only to draw it.

### Agents

A coding agent uses plugins from its terminal, with the commands people have:
`floon plugin run` and `show`. So a plugin does nothing special to be of use to
agents, and there is one way for all of them.

- **`floon plugin guide` says how,** made from the manifests of the plugins that
  run: never out of date, and the same for a plugin of anybody's.
- **A skill leads there** (`plugin.tell_agents`), a small file where each agent
  looks for skills. Claude Code reads `~/.claude/skills`, the others
  `~/.agents/skills` (`Agent::skills`). An agent has only its description before it in
  every session, so it costs next to nothing until it is of use.
- **It is on without asking,** as an agent that does not know of the plugins
  cannot say what is missing. Who installs a plugin chose it, floon says then
  that agents can use it, and without a plugin of use to them there is no skill.
  A switch in the Plugins dialog turns it off. Projects' `AGENTS.md` and
  `CLAUDE.md` are left alone: they are the user's, and shared with others.
- **The service keeps it up to date** with the plugins that are on, and removes
  it when it is turned off. A file of that name without floon's mark is the
  user's own: never written over, never deleted.
- **What plugins say of themselves could mislead an agent.** The skill has a
  plugin's description only if it is a folder of the user's or from the public
  list, where somebody looked at it; of others the name. The guide says that what
  plugins print is information, not instructions. What a plugin asks, the user
  answers.

### Publishing

The code stays in its author's repository. The list is a repository of
ours, `floon-dev/plugins`, with one small file for each plugin,
`plugins/<id>.json`: its repository, the commit that is listed, and what its
manifest says of it and asks for. The pages on floon.dev are made from the same
files, one for each plugin, within the hour of a change. No server to run, and
nothing in a plugin changes when it is listed.

- **floon fetches the list with git and keeps it,** and the service searches
  that copy: at once, without a network, and without telling anyone what is
  searched. It looks for a newer list behind a search, every ten minutes at
  most, and with the daily look for updates.
- **The commit is the checksum.** It names exactly what was looked at, and floon
  installs that, whatever the author does since. An update is offered when the
  list names another commit.
- **An entry holds nothing the plugin does not say itself.** `floon plugin check
  <file>` compares the two, so nobody lists a plugin as asking for less than it
  does. floon compares again when it installs.
- **Only what makes a good page is listed:** an icon, a picture, one from
  close by for phones, a picture for links, a description and a README that say
  something. `floon plugin check` says what is missing and is content all the
  same, as a plugin of one's own needs none of it; `publish` and the check of an
  entry insist. The picture for links
  is a file with a fixed name, `og-image.png`, as the README is: a new key in
  the manifest would keep the plugin from every older floon.
- **Another list,** a company's own for example, is one line in `config.toml`:
  `list` under `[plugins]`.

`floon plugin publish` checks the plugin and opens the pull request, so an
agent can do it too, once the user agreed. The entry is checked there by
itself, **for every version**. A person looks at each for now; new versions
that ask for no more are to be listed without waiting for us.

| | Where the code is | How it gets listed | Learned |
|---|---|---|---|
| Omarchy | Author's repository | A form on GitHub, checks, a maintainer's yes; the site reads one `catalog.json` | Nearly ours. But it installs the author's newest state, not the one that was checked. floon installs the exact commit |
| Obsidian | Author's repository, files from its releases | Until May 2026 a pull request to one list, since then a site of its own with automatic checks | People could not keep up: 2,300 waited, and updates were never checked. So checks are automatic from the first day |
| Raycast | All in Raycast's repository | One command opens a pull request | The one command. All code in one place means maintaining it |
| Claude Code | Anywhere | Anyone may host a list, a `marketplace.json` | A list is only an address, so a company can have its own |

### Steps

Each ends with the tests, the speed compared, and a stop.

Plugins of our own prove the system. They live in `tests/plugins/`, run
with the end-to-end tests and are never listed:

| | Covers | From step |
|---|---|---|
| **Notifier** | Events; one host; from step 2 on a secret; the smallest plugin there is. Also in PHP, for another language | 1 |
| **Troublemaker** | Tries everything it was not allowed, crashes, hangs, floods floon | 1 |
| **Test runner** | Commands and settings; runs a project's tests after a turn and sends the failure to the agent, without going round in circles; full access | 2 |
| **Pull requests** | Data from GitHub's API in a panel; actions, marks, long lists, no network, a limit reached | 3 |
| **Task board** | A whole tab, forms and questions, storage that lasts, a window closed and opened on a service; and a terminal program in a tab | 3 |
| **Notebook** | A text the user writes while scripts write into it, keys for its lines, texts given to a command, a dot at a panel's name | After step 7 |
| **Checks** | Asking a host as the user, and the user before a change; marks on commits, a tree, addresses opened | After step 7 |

1. **The base.** Built: manifest, Bun, the sandbox, rights with `.read`,
   types for TypeScript, `floon plugin`. Proof: notifier and troublemaker.
2. **Commands and settings.** Built: floon calling plugins, starting them
   only when used, menus, shortcuts, a command list, settings and secrets.
   Storage is the plugin's own folder. Proof: test runner.
3. **Showing.** Built: panels, tabs, marks, notices and questions with
   blocks; tabs with a terminal program. Proof: pull requests and task board.
4. **The Plugins dialog.** Built: the installed plugins, all that
   `floon plugin` can do with them but making and checking one.
5. **The guide.** Built: the page, what looks things up in it (`floon plugin
   docs <name>`) and shows what was made (`floon plugin show`). Proof: the
   four agents each made a plugin from it alone (`tests/e2e/guide.py`).
6. **From a git address,** with updates. Built.
7. **The list.** Built: the search, Discover, `floon plugin publish` and the
   check of an entry. Its pages on floon.dev are made from the same files
   (`website/plugin_pages.py`).

Hooks, providers, web pages, themes and plugins on the phone come after, as
they are needed.
