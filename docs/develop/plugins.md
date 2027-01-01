# Making a plugin

A plugin adds something to floon: a panel, a page, a command, or something
done whenever an agent needs you. It is a folder with a `plugin.toml` and a
program in TypeScript, which floon runs. Nothing has to be built, installed
or published.

This page is enough to make one, for people and for coding agents. It is
the guide for the version of floon that prints it (`floon plugin docs`).

## Start

While floon runs, in a window or as a service:

```sh
floon plugin new floon-plugin-ci-status
```

This makes the plugin `ci-status` in the folder `floon-plugin-ci-status`, which
is also the best name for its repository, and turns it on: it works already.
One you wrote without `new`, `floon plugin add <folder>` turns on. Change
`main.ts`, and floon starts it again by itself. Then, after each change:

```sh
floon plugin check                  # the manifest and the types; in the plugin's folder
floon plugin log ci-status          # whether it started, and what it printed
floon plugin run ci-status run      # does what a command does
floon plugin show ci-status checks  # prints what a panel or page shows
```

`check` finds most mistakes before the plugin runs. Without it a wrong type
goes unnoticed, as nothing checks types when the plugin starts. The others
show whether it does what it should.

`bun test` in the plugin's folder runs tests of your own. There, floon does not
answer: test what your code makes of what it is given, such as the rows of a
view.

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
| `await floon.now(event)` | How things are right now, for `workspace.changed`, `workspace.overview`, `workspace.activity`, `workspace.focus`, `agent.sessions` and the other events ending in `.changed` |
| `floon.call(method, params)` | Has floon do something, or asks it. Gives the result, or throws a `FloonError` |
| `floon.command(id, handler)` | What a [command](#commands) does |
| `await floon.settings()` | What the user [set](#settings-and-secrets) |
| `floon.view(id, render)`, `floon.refresh(id)` | What a [panel or page](#panels-and-pages) shows; shows it anew |
| `floon.openFor(id)` | The projects somebody has that view open for: look for news more often then |
| `await floon.marks(marks)` | Sets the plugin's [marks](#marks), such as "2 failed" on a project |
| `await floon.fetch(url, init)` | As `fetch`, but [signed in as the user](#as-the-user) |
| `await floon.notify(message, tone)` | Tells the user something, in one line that goes away by itself |
| `await floon.ask(question)` | [Asks the user](#questions), and waits for the answer |
| `floon.data` | The plugin's own folder, to keep files in |
| `floon.rights()` | What it may do in floon |
| `floon.version()` | floon's version |

**Every event and method is in the [reference](protocol-reference.md)**, with
the right it needs. In a terminal, look up any by its name; it prints what
it carries, down to the last field:

```sh
floon plugin docs workspace.changed agent.prompt   # events, methods, types
floon plugin docs floon.view Row                   # what `floon` has
floon plugin docs --reference                      # the list of them all
```

The types come with `floon` too, by the same names:
`import { floon, type Project } from "floon"`. The one you meet most:

```ts
workspace.projects[0]          // { id, name, root, tabs }, root is its folder
panesOf(project)[0]            // { id, cwd, name, session }, one terminal
```

Good to start from:

| To know | Use | Right |
|---|---|---|
| An agent waits for the user, or finished a turn of 10 seconds or more | event `agent.attention` | `agents.read` |
| Which agents work or wait, right now | event `workspace.overview` | `workspace.read` |
| What an agent asks | event `workspace.activity` | `workspace.read` |
| Which terminal the user looks at, in each project | event `workspace.focus` | `workspace.read` |
| When an agent worked in a session, with which tokens and what they cost, which files it changed and what was committed | `agent.read_work` for one of event `agent.sessions` | `agents.read`; `git.read` for commits |
| What tokens kept from before cost | `agent.price_tokens` | `agents.read` |
| What was said | `agent.watch`, then event `agent.conversation` | `agents.read` |
| Projects, tabs and panes | event `workspace.changed` | `workspace.read` |
| What git says about a folder | `files.watch`, then event `git.status` | `files.read`, `git.read` |

| To do | Use | Right |
|---|---|---|
| Prompt an agent | `agent.prompt` | `agents` |
| Scroll the terminal to a prompt, or to a heading in the answer to it | `agent.show_prompt` | `agents.read` |
| Start an agent with something to do | `tab.create` with `launch: { type: "agent", agent: "codex", prompt }`; which are installed says `agent.sessions` | `workspace` |
| Open a tab or project | `tab.create`, `project.create` | `workspace` |
| Run a terminal program in a tab | `tab.create` with `launch: { type: "run", command: "exec lazygit" }` | `workspace` |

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

- The user finds it in the list of plugins: **Plugins** in the status bar, or
  Alt+X. Right-clicking a project, a terminal or a file and choosing
  **Plugins…** opens the same list with what goes with it. `menus` says what
  that is: a `project`, a `terminal` or a `file` (folders too). Without it, a
  command goes with projects and terminals; one for files alone is only
  offered for a file. A script runs it with `floon plugin run ci-status run`.
- **`project`, `pane` and `file` say what it was chosen for**: two ids, to
  look up in the workspace as above, and a path. Each may be missing: from
  the list or a key, it is where the user is, without a file.
- The text it returns shows to the user, in one line, and so does the
  message of an error it throws. Return nothing where there is nothing to
  say. It may take as long as it needs; floon does not wait.
- To take the user somewhere, such as to a tab you made for them, return
  `{ show: { tab } }`, or `{ pane }` or `{ project }` in it; `message` may
  stand beside `show`. Nothing else moves what the user looks at.
- **Texts** are for scripts and agents, on the command line. `takes` names
  them in the manifest, `?` ends one that may be left out, and they come as
  `texts`, as many as were given: `takes = ["title?", "text"]` for
  `floon plugin run notes add "Shop" "- [ ] Milk"`. A command that needs one is
  in no menu and no list.
- **A key is the user's choice.** Say in the `README.md` which would fit; it
  goes to `config.toml` (`floon config path`):

```toml
[keys.plugins]
"ci-status.run" = "alt+t"
```

A plugin with nothing but commands, panels and pages need not run all the
time. With `start = "when_used"` in the manifest it starts when a command is
chosen or a view shows, and ends once it had nothing to do for 30 seconds.
It hears no events in between; its marks stay until floon ends. While a
view shows, or a command, an action or a question is not done, it runs on.

### For agents

Coding agents use plugins from their terminal, as you do. floon tells them
how: `floon plugin guide` prints all plugins with their commands and views, made
from the manifests, and each agent knows about it by a small skill, unless the
user turned that off (**Agents use plugins** in the Plugins dialog, or
`floon plugin guide --agents off`).
Views work without anything from you. Commands make it easy, so **give a
plugin with a view one to three commands**:

- **Answer what is asked most,** in a line: "How do the checks of this branch
  do?", "What did this task take?". An agent then does not have to read a page.
- **Longer text goes in `copy`:** `{ message, copy }`. The user gets it on
  their clipboard, and in a terminal it is printed. The lines of a log that
  say why something failed serve both.
- **The `title` says what one gets,** as it is all an agent knows of the command:
  "Why the checks failed".
- **Find out by yourself what it is about:** `project` is the one the agent is in.
  Take its current branch, or the latest. Only what you cannot know, such as
  what to write down, is a [text the command takes](#commands).
- **Answer with how things are now.** An agent asks right after it changed
  something: fetch first, if what you know is older than that.
- **Ask before what cannot be undone,** with [`floon.ask`](#questions), as for the
  user.
- **What is only for the user is not for agents:** `agents = false` leaves a
  command such as "Play" out of what they are told.
- **Keep what the user chose in a view with [`keep`](#panels-and-pages):** then an
  agent that searches in it does not change what the user sees.

### Panels and pages

A plugin says **what there is to see, and floon draws it**, in the window
today and in other interfaces later. Name each view in the manifest:

```toml
[[views]]
id = "checks"
title = "Checks"               # up to 24 characters
place = "panel"                # beside Files, Git and Database; or "tab", a whole page
```

and say in the program what it shows:

```ts
import { floon } from "floon";

interface Check { name: string; ok: boolean; url: string }
let checks: Check[] = [];

async function load(): Promise<void> {
  const answer = await fetch("https://api.example.com/checks");
  if (!answer.ok) throw new Error(`The server says ${answer.status}`);
  checks = (await answer.json()) as Check[];
}

floon.view("checks", async () => {
  if (checks.length === 0) await load();
  return [
    { type: "heading", text: "Last run" },
    {
      type: "list",
      empty: "No checks yet",
      rows: checks.map((check) => ({
        title: check.name,
        detail: check.ok ? "passed" : "failed",
        status: check.ok ? "good" : "bad",
        action: () => `${check.name} is at ${check.url}`,
        actions: { "Forget it": () => void (checks = checks.filter((other) => other !== check)) },
      })),
    },
    { type: "buttons", buttons: { Refresh: load } },
  ];
});

setInterval(() => load().then(() => floon.refresh("checks"), console.error), 60_000);
```

- **`render` is called when the user opens the view, after each of its
  actions, and by `floon.refresh`** — never for a view nobody sees. Keep
  what you know in variables, change them, and it is drawn anew. Fetching
  again is yours to do, as `Refresh` and the timer do above.
- It is given `{ project, keep }`. `project` is the one the user is in. A view is
  for one project; the same view in another is rendered apart.
- **`keep` holds what the user chose in the view,** such as what they search for:
  `const chosen = keep(() => ({ text: "" }))` makes it the first time and gives
  the same object from then on, for actions to change. The windows of a project
  have it in common. `floon plugin show` has one of its own, so what an agent
  or a script chooses there changes nothing for the user. What you know,
  such as what was fetched, is for all: keep that in variables.
- An action is a function. It may be `async`, and returns what a
  [command](#commands) does: nothing, a line for the user, or
  `{ message, show, open, copy }`. `open` is an address on the web, for the
  user's browser, and `copy` is text for their clipboard.
  An error it throws is said to the user.
- An error `render` throws shows in place of the view, so throw one that
  says what to do.
- The user opens panels and pages from the list of plugins (Alt+X), and pages
  from the `+` of the tabs too. A panel gets an area in a sidebar or is a tab of
  one, and it is the user who says [where and how high](../design/panels.md). It
  can be as low as three rows, so begin with what matters most.

**See what you made** without the window, and choose something in it by its
title, one in a row's menu after the row's:

```sh
floon plugin show ci-status checks
floon plugin show ci-status checks --choose "Refresh" --choose "lint > Forget it"
```

It opens the view as a window would, on its own and from the start each time, and
prints what it shows then. `--json`
prints the blocks themselves, `--project` names another project than the one
you are in. What the plugin [asks](#questions) waits for an answer in the window,
unless you give one: `--answer yes`, `--answer no`, or the fields by their
ids, `--answer '{"title": "Milk"}'`. `floon plugin run` takes it too.

What a view can show, one below the other. A plain string is a paragraph,
and `false` or `undefined` is left out, for `failed && "…"`:

| `type` | Shows | |
|---|---|---|
| `heading` | What follows | `text`, `detail`; `icon` for [the first line](#the-first-line); `expanded` and `action` for one that [opens and closes](#a-long-list); `status` for a dot after it; `level: 1` for one within another |
| `text` | A paragraph | `text`, `tone` |
| `list` | Rows to go through, also as a [tree](#a-tree) | `rows` of `title`, `tone`, `detail`, `detail_tone`, `amount`, `status`, `action`, `actions`, `level`, `expanded`, `fold`, `card`, `text`, `output`; `empty`, said without rows; `follow`, [as in a chat](#a-long-list) |
| `table` | Rows in columns. Where it is narrow, texts are cut, numbers never, and the last columns are left out | `columns`, each a title or `{ title, number: true }`; `rows` of `cells`, `action`, `actions` |
| `filters` | A field to search in, and choices | [see below](#search-and-filters) |
| `editor` | A text the user writes, such as a note | [see below](#a-text-to-write) |
| `keys` | What a key does anywhere in the view, at its bottom | [see below](#a-text-to-write) |
| `figures` | A few numbers that matter most, beside each other | `figures` of `title`, `value`, `detail` |
| `chart` | Amounts to compare | [see below](#a-chart) |
| `progress` | How far something is | `title`, `done` from 0 to 1; without `done`, nobody knows |
| `buttons` | Things to do that belong to no row | `buttons`, by title |

A row's `action` is what Enter or a click does, `actions` its menu, by
title. `status` and `tone` say what is meant, never a colour: `plain`,
`quiet`, `good`, `warning`, `bad`, `busy`, or `new` for what the user has not
seen yet. As a `status`, `plain` is for what
has not begun, `quiet` for what was left out or stopped. Put ` · ` between
the parts of a `detail`, what matters most first: where there is no room for
all, the last ones go.

`amount` says how much a row is, at its end, where those of a list line up:
`"$1.80"`, or `{ text: "$1.80", tone: "quiet" }`. With the usual ones quiet,
those that matter stand out.

#### The first line

All panels begin alike, with an icon and plain text: Files with its search field,
Git with its branch. Let a panel begin with one of these too:

- **A field to search in,** where the list can get long. Its `found` may say how
  much there is while nothing is looked for: `140 prompts · $303.47`.
- **A `heading` with an `icon`** for what all of it is about, such as
  `{ type: "heading", text: "main", icon: "branch" }`.
- **Its first row or heading,** where neither helps. Leave out what the user
  sees already, such as the name of the panel.

#### A long list

Keep each row to one line and let few things stand out:

- `tone: "quiet"` for a title that matters less than the others.
- `detail_tone` where a detail says how the row stands, such as `"busy"` for
  `working · 2m`: floon colours it, and lets the row breathe, with a light
  background that comes and goes. It is less loud than a `status`, whose sign
  for `busy` spins.
- **Parts that open and close:** a `heading` with `expanded` and an `action`
  that changes it is a line with an arrow. While it is open, that line is the
  top of a frame around what it names, up to the next heading, and has no arrow:
  a click on it closes it. Say in its
  `detail` how much there is, and leave the list below it out while it is
  closed. If something in it is under way then, say so with the `status`
  `"busy"`: a dot that breathes stands after its name. In a view with a field to search in, it stays below that while what
  it names scrolls by. Without an `action` it cannot be closed, such as in what
  was searched for. Headings of `level: 1` part what is in it: quiet text
  without a line.
- **More on one of them:** let rows open as a [card](#a-card), one at a time.
- **The newest at the end:** with `follow`, the view begins at the end of the
  list and stays there while rows come, until the user scrolls away. Give it
  what the rows are of, such as the id of a session: with another one, the view
  begins at the end again.
- **A field to search in stays in view,** with all that stands above it.

#### A tree

A row with `level: 1` stands below the row of level 0 before it, and so on.
The one above says with `expanded` whether they show, and its action changes
that; the arrow keys do it too. A row that is to do something else when chosen
opens and closes with `fold`: by its arrow, which shows while the row is
pointed at, chosen or open, and the arrow keys. `output` is
what was printed, such as the end of a log, in lines below the row. Its first
line stands out: begin with what went wrong, and leave out what does not help.

```ts
import { floon, type Row } from "floon";

let expanded = true;

floon.view("checks", () => {
  const run: Row = { title: "Tests", status: "bad", expanded, action: () => void (expanded = !expanded) };
  const step: Row = { title: "cargo test", level: 1, status: "bad", output: "assertion failed\n  left: 1" };
  return { type: "list", rows: expanded ? [run, step] : [run] };
});
```

#### A card

A row with `card: true` opens as a card: while it is `expanded`, it has a light
background and a bar beside it, with the rows of a deeper level that follow it.
Give it as `text` all of what its title is short for, such as a message: the
card shows that in place of the title, the first lines of a long one with
**Show all**. Rows with a `status` and those without stand apart, and the card
ends with its own `detail` and `amount`. A row that is only a `title` shows all of
it, on more lines where it needs them, broken at a ` · ` if there is one.

Let its `action` open it and close the one before, so that the row chosen is
always the open one. Its `fold` closes it again: floon asks for that when the
user clicks the open card, or goes on with the arrow keys. A card has no arrow
and no **…**: its `actions` open with a right click or Space.

```ts
import { floon, type Row } from "floon";

let open: string | undefined;

floon.view("notes", () => {
  const notes = ["Umlauts break in the export. Try it with an order for Jörg.", "Ask for the new logo"];
  const rowOf = (note: string): Row => {
    const expanded = open === note;
    return {
      title: note,
      detail: "10:20",
      text: note,
      card: true,
      expanded,
      action: () => void (open = note),
      fold: () => void (open = expanded ? undefined : note),
    };
  };
  return { type: "list", rows: notes.map(rowOf) };
});
```

#### A chart

Each point has an amount for each of the `series`; they are stacked. With
`over_time` the points are columns side by side, such as days, and the
latest stay where not all have room. Without it, each is a bar in a line of
its own, for amounts to rank. floon chooses the colours: a series keeps its
own by its place, so give the same ones in the same order everywhere.

```ts
import { floon } from "floon";

floon.view("hours", () => [
  { type: "figures", figures: [{ title: "Agents", value: "5h 10m", detail: "2 days" }] },
  {
    type: "chart",
    over_time: true,
    series: ["Agents", "You"],
    points: [
      { title: "Mon", values: [2, 0.5], detail: "2h 30m", hint: "Agents 2h, you 30m" },
      { title: "Tue", values: [2.3, 0.4], detail: "2h 40m" },
    ],
  },
]);
```

- `values` are plain numbers; `detail` says how much as one reads it. Over
  time it stands above the highest column, else beside each bar.
- `hint` is told where the user points at a column, or else its `detail`.
- A point may have an `action`, for a click on it, such as to show that day.
  Keys do not get there: offer another way to the same.
- There is room for 6 series, 400 points and 12 figures. Fold what is small
  into one, such as "Others".

#### Search and filters

`filters` narrows down what the view shows: a field to `search` in, `choices`,
or both. Put it first.

```ts
import { floon } from "floon";

const tasks = [{ title: "Fix the login", project: "shop" }, { title: "New logo", project: "site" }];
let text = "";
let project = "All";

floon.view("tasks", () => {
  const found = tasks.filter(
    (task) => task.title.toLowerCase().includes(text.toLowerCase()) && (project === "All" || task.project === project),
  );
  const only = (name: string) => () => void (project = name);
  return [
    {
      type: "filters",
      search: { text, hint: "Search tasks", found: text && `${found.length} of ${tasks.length}`, action: (typed) => void (text = typed) },
      choices: [{ title: "Project", chosen: project, options: { All: only("All"), shop: only("shop"), site: only("site") } }],
    },
    { type: "list", rows: found, empty: "Nothing found" },
  ];
});
```

- The `action` of `search` is called with the text as the user types. What they
  type shows at once, and the plugin is asked for the latest text only, one at
  a time: a slow search is late, never behind.
- With a field, all keys of the view but the arrows, Enter and Space type into
  it. Enter goes to the first row, Esc clears it.
- Each choice is a menu, with what is `chosen` beside its title. There is room
  for 8 choices of 50 options.
- `floon plugin show … --choose "/login"` types into the field.

#### A text to write

`editor` is a text of any number of lines, as in an editor: with a selection,
undo, the mouse and the clipboard. It has the room that is left in the view,
so there is one at most, after all other blocks but `keys`:

```ts
import { floon } from "floon";
import { join } from "node:path";

const file = Bun.file(join(floon.data, "note.md"));
let note = (await file.exists()) ? await file.text() : "";

floon.view("note", () => [
  {
    type: "editor",
    id: "note",
    get text() {
      return note;
    },
    hint: "Write something",
    markdown: true,
    async changed(text) {
      note = text;
      await Bun.write(file, note);
    },
  },
  {
    type: "keys",
    keys: [{ title: "Copy {lines}", key: "alt+enter", action: (lines) => ({ message: "Copied", copy: lines }) }],
  },
]);
```

- `changed` is called as the user types, with all of the text: keep it, there
  is no button to save. What they type shows at once, and the plugin is told
  the latest only, one change at a time.
- **You may change the text too,** such as for a command: show the view anew.
  Changes of both stay, also of the same moment. For that, `text` has to be
  what you keep: neither trimmed nor tidied up.
- **Keep it in a variable, and let the file follow,** as above. With `get text()`,
  floon compares with what it says at that moment. Change it without an
  `await` between reading and setting it: what somebody else wrote meanwhile
  would be lost.
- `id` names the text. With another one, the cursor and what can be undone
  start anew.
- With `markdown`, titles are bold, links open with Ctrl+click, and
  `- [ ] Milk` is a box to tick off, with a click or Ctrl+T. A new one has its
  text as far from the box as the one above, and one more space without any.
- `new` are the lines the user has not seen, from 0: they stand out until the
  user writes. `leave` is what Esc does, such as going back to a list; without
  it, the keys go back to the terminal.
- It has room for 200,000 characters. One that is longer is refused, not cut.

`keys` stand at the bottom of the view, each with its `title`, and work from
anywhere in it, also without an `editor`. There is room for 4.

- A `key` has Ctrl or Alt in it: `"alt+enter"`, `"ctrl+n"`. floon's own come
  first, as does what the user set.
- With `{lines}` in the `title`, it is about lines of the text: those selected,
  else the one the cursor is in. It reads "this line", "2 lines" or "all of
  it", and the `action` gets them.
- In place of an `action`, `choices` open a menu: each has a `title`, a `detail`
  and an `action`. Put the likely one first, as Enter takes that. `divided` puts
  a line before one that is of another sort than those above.

A view has room for 200 blocks and 2000 rows. Show the first ones, and a
button for more: nobody reads 2000 rows, and each time all are sent.

For something blocks cannot show, run a terminal program in a tab:
`tab.create` with `launch`. That needs the right `workspace`, which counts
as full access. One that needs the room, such as a game, asks for it with
`wide: true`: the sidebars are folded while its tab shows, and are as before
beside any other tab and once it ends. Start it with `exec`: its tab then
closes with it, and is gone after a restart of floon, where only an empty
shell would be left of it. As in other terminals, a program that sends
`CSI ? 1004 h` is told when the user leaves it for another terminal, tab or
window (`CSI O`) and when they are back (`CSI I`): a game can pause then.

### Marks

A word or two about a project, tab, terminal or commit, shown wherever that
is listed. One without `at` stands beside the plugin in the list of plugins,
and the most important one of all plugins in the status bar:

```ts
await floon.marks([
  { at: { project }, text: "2 failed", tone: "bad", sign: true, panel: "checks" },
  { at: { commit }, text: "2 failed", tone: "bad", panel: "checks" },
  { text: "CI down", tone: "warning" },
]);
```

Each call sets all marks in place of those before; `[]` removes them. There
is room for 500.

- A **commit** is named by its whole hash. In the history it has room for the
  sign of its `tone` alone, and says the text when pointed at; the Git panel
  says both for the commit that is checked out.
- `at: { panel: { view, project } }` is one of the plugin's own panels: a dot
  beside its name says that something in it is new. Take it away once the user
  saw that.
- **`panel`** names a panel of the plugin that a click on the mark opens.
- **`sign: true`** shows only the sign of the `tone`, and the text when pointed
  at. Take it for projects and tabs, where names need the room, and mark only
  what is worth a look: a sign on each row says nothing.
- `git.describe` says which commit and branch a project has checked out, and
  the addresses of its remotes.

### Questions

```ts
const filled = await floon.ask<{ title?: string; lane: string }>({
  title: "New task",
  fields: [
    { id: "title", title: "Title" },
    { id: "lane", title: "Lane", kind: "choice", options: ["To do", "Done"], value: "To do" },
  ],
  confirm: "Add",
});
if (!filled) return;           // cancelled
```

Without `fields` it is a yes or no, for before something that cannot be
undone: `if (!(await floon.ask({ title: "Merge #12?", confirm: "Merge" }))) return;`

- The kinds of fields are those of [settings](#settings-and-secrets); what
  you need again, such as a token, belongs there. A field left empty is
  missing from the answer.
- **Ask only right after the user did something**, in a command or an
  action: a question comes up over whatever they are doing.
- To tell them something, use `floon.notify`: at most 5 in 10 seconds, and
  only what is worth being interrupted for.

### As the user

To read from a service the user is signed in to with git, such as GitHub, do
not ask for a token. Name the host in the manifest, and floon asks it with
the sign-in git has:

```toml
accounts = ["github.com"]
```

```ts
import { floon } from "floon";

const answer = await floon.fetch("https://api.github.com/user/repos");
if (!answer.signedIn) console.log("Nobody is signed in: only what is public");
const repositories = (await answer.json()) as { name: string }[];
```

- The plugin **never sees the sign-in**. It is the one from git's credential
  helper, or else the one of `gh`.
- It holds for the hosts under `accounts` and their `api.`, over HTTPS.
  They need not stand in `net`.
- **Anything but a GET or HEAD asks the user first**, each time. They see the
  address, what is sent and your `why`:
  `floon.fetch(url, { method: "POST", why: "Run the failed jobs again" })`.
  If they say no, it throws, and in an action or command that is all.
- Answers are text, up to 16 MB.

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

The user sets them in floon, under **Plugins**, where each shows with its
`title` and `description`; or in a terminal:

```sh
floon plugin set ci-status             # lists them
floon plugin set ci-status every 10
floon plugin set ci-status token       # asks for it, so that it shows nowhere
```

**Never ask the user to give a secret to a coding agent**, or to write it
in a file of the plugin.

### Errors

```ts
import { floon, FloonError, type PaneId } from "floon";

export async function interrupt(pane: PaneId): Promise<void> {
  try {
    await floon.call("agent.interrupt", { pane });
  } catch (error) {
    if (error instanceof FloonError && error.kind === "no_agent") return;
    throw error;
  }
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
start = "always"               # or "when_used", with commands or views

# What it asks for. All may be left out.
rights = ["workspace.read", "agents.read"]
accounts = ["github.com"]
net = ["api.example.com", "*.example.org", "localhost:8080"]
read = ["projects", "~/notes"]
write = ["~/notes/plugin"]

# For others, once it is published: see "Publishing it" for what that needs.
author = "Your name"
license = "MIT"
homepage = "https://example.com"
repository = "https://github.com/you/floon-plugin-ci-status"
categories = ["git", "notifications"]
icon = "icon.svg"
images = ["images/one.png", "images/two.png"]

# What the user can do with it, and set. Up to 30 each.
[[commands]]
id = "run"
title = "Check now"
menus = ["project"]            # or "terminal", "file"; may be left out
agents = true                  # false: agents are not told of it; may be left out
takes = ["branch?"]            # texts it is given on the command line; may be left out

[[views]]
id = "checks"
title = "Checks"
place = "panel"                # or "tab"

[[settings]]
id = "branch"
title = "Branch"
description = "The one to check"
kind = "choice"                # or "text", "secret", "number", "switch"
options = ["main", "current"]
default = "main"
```

- **`icon`:** an SVG or PNG, square, up to 512 KB:
  [how to draw it](#its-icon-and-pictures).
- **`images`:** up to 8, as PNG, JPEG, WebP or GIF, up to 5 MB each. The
  first stands for the plugin, and one shows it
  [from close by](#its-icon-and-pictures), for phones.
- **`categories`:** up to 3 of `agents`, `appearance`, `databases`, `files`,
  `games`, `git`, `notifications`, `productivity`, `services`, `testing`,
  `other`. The first is shown with the plugin.
- A `README.md` beside it says more, and `og-image.png` is what
  [links to its page](#its-picture-for-links) show.

## What it may do

A plugin may do nothing but run and keep files of its own until the user
allows what its manifest asks for. **Ask for the least that works**: the
user sees the list.

| Key | What it opens |
|---|---|
| `rights` | Parts of floon, below |
| `net` | Hosts, over HTTP and HTTPS. `*.example.com` is all below it, `*` any. A port other than 80 and 443 is named: `localhost:8080`. A computer in the user's own network only by its exact name |
| `accounts` | Hosts to ask [as the user](#as-the-user), with git's sign-in: reads all the user can read there, and asks them before a change |
| `read` | Folders and files, from `/` or `~/`. `"projects"` is the folders of all the user's projects |
| `write` | The same, but for `"projects"`. It may read these too |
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
asked for them. **What stands in a file, a plugin reads itself**, with Bun or
Node, and needs its folder in `read` for that: `files.read` finds files and
says what changed, and no right opens them. A plugin for others asks for
`read = ["projects"]`, as it cannot know their folders. It starts again when
the user adds or removes a project; one that holds the user's whole home
folder is not there for it.

`workspace`, `agents`, `terminals`, `files`, `databases`, `sharing`, any
`write` and `access = "full"` show as **full access**, as they reach beyond
any limit: what is typed into a terminal or run in a new tab runs as the
user, and a file changed may be run later. That is no reason against them,
but the user has to trust such a plugin. One that only listens and reaches a
host needs none of them.

The rest is the sandbox's: another host, folder or program is not there for
the plugin, nor for a program it starts. Most need no more than a right or
two and a host.

**A plugin you add, and one that asks for more than before**, waits until the
user allows it, even one that asks for nothing: in the window or with
`floon plugin allow ci-status`. One made with `new` is allowed. A coding
agent asks its user to do that, does not do it itself, and goes on once
`floon plugin list` says that the plugin runs.

## When it does not work

`floon plugin list` says how each plugin is, `floon plugin log` why.

| What you see | What to do |
|---|---|
| "asks for your permission" | **Plugins** in floon's bottom bar, or `floon plugin allow <id>` |
| "This needs the right …" | Add it to `rights` |
| "Not allowed to reach …" | Add the host to `net` |
| "… does not name the host" | Add it to `accounts`, as `github.com` for `api.github.com` |
| A file that is there is not found | Add its folder to `read`, or `"projects"` |
| "… is in no project" | floon finds and compares files in projects only; read others with `read` |
| A panel stays empty | Call `floon.view` for it as the program starts |
| "The plugin does not say what … does" | Call `floon.command` for it as the program starts |
| "did not initialize" | `main.ts` has to import `floon` |
| Nothing at all happens | Is it the right event? Print it, and see the log |

## Using and sharing it

**Plugins** in floon's bottom bar shows the plugins, what each may do, its
settings and its log, and adds, updates and removes them. **Discover** there
searches the plugins others published, and installs one with a click. In a
terminal:

```sh
floon plugin search github         # in the plugin list; without a word, all
floon plugin add ci-status         # from there, by its id
floon plugin add github.com/you/floon-plugin-ci-status  # from a repository; floon keeps a copy
floon plugin add ./floon-plugin-ci-status  # uses a folder where it is
floon plugin update                # all that have a newer version; or name one
floon plugin list
floon plugin run ci-status         # its commands; with one, runs it
floon plugin show ci-status        # its views; with one, prints what it shows
floon plugin guide                 # how agents use them; --agents off keeps it from yours
floon plugin set ci-status         # its settings
floon plugin disable ci-status     # and enable, restart
floon plugin remove ci-status      # forgets it and its data; your folder stays
```

**To share one, push its folder to a git repository** of its own, with
`plugin.toml` at the top. Others add it by its address, and allow what it
asks for. Any host does, over https or ssh, a private one too for those git
lets in.

- **Raise `version` with each release.** floon looks once a day whether the
  main branch has another one, and offers it; the user updates. A change
  without a new version is offered to nobody.
- **An update that asks for more** waits until the user allows that.
- **`#v1.2.0` after the address** stays with a tag, a branch or a commit.
- **Libraries** are fetched when it is installed, those of `bun.lock` if
  that is in the repository: put it there, and leave `node_modules` out.
- **Try it as others get it:** `floon plugin remove ci-status`, then add it by
  its address. In a copy, links lead nowhere and nothing is built.

## Publishing it

Listed plugins are found under **Discover** and with `floon plugin search`.
The code stays in your repository; the list,
[floon-dev/plugins](https://github.com/floon-dev/plugins), has one small file
for each plugin, which floon writes.

1. **Give it all that its page is made of,** `floon.dev/plugins/<id>`, which
   is how people find it with a search engine and see it in a chat. `floon
   plugin check` says what is missing:

   | Needed | For |
   |---|---|
   | `name` | The page's title and heading, with "plugin for floon" added |
   | `description`, 40 to 160 characters | Search results and links. One sentence on what it does for the user, with the words they would search for. It also announces the plugin on floon.dev/changelog |
   | `author`, `license` | The page's details |
   | `icon`, and `images`: the whole window, and the plugin from close by | [How to make them](#its-icon-and-pictures) |
   | `og-image.png` | [The picture that links to it show](#its-picture-for-links) |
   | `README.md`, 300 characters or more | The page's text: what it does, how to use it, what it may do and why |

   `categories` are worth adding: people look through them.
2. **Push it** to a public repository, over https, with `plugin.toml` at the
   top. Call it `floon-plugin-` and the plugin's id, as its folder: so all see
   what it is for, and find it. People still add it by its id alone.
3. **Publish it** from its folder:

```sh
floon plugin check                 # is it right?
floon plugin publish --print       # what would be listed; sends nothing
floon plugin publish               # asks, and opens the pull request
```

It checks the plugin, fetches it as others would, and opens the pull request
through GitHub's program `gh`, as you. Without `gh` it gives you a link that
does the same in the browser. A coding agent runs it too, and stops before
anything is sent: **the user has to agree**, then `floon plugin publish --yes`.

- **For a new version,** raise `version`, push, and publish again. Users get
  exactly the commit that is listed, never what you pushed since.
- **What it asks for is listed too,** and shown before it is installed. If the
  plugin asks for more than that, it is not started before the user allows it.

### Its icon and pictures

The website puts every icon on the same white, rounded tile, with a shadow.
**Draw only the symbol**; the tile makes it fit in with the others.

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48" fill="none" stroke-linecap="round" stroke-linejoin="round">
  <path d="M13 18v9a8 8 0 0 0 8 8h4" stroke="#A9C8FF" stroke-width="4.5"/>
  <circle cx="13" cy="12" r="7" fill="#2F7DF6"/>
  <circle cx="34" cy="34" r="10" fill="#1FA971"/>
  <path d="m29.500 34.500 3 3 6-6.500" stroke="#fff" stroke-width="3.500"/>
</svg>
```

- **An SVG with `viewBox="0 0 48 48"`** and no background: no box, no frame,
  no shadow. The symbol fills it but for about 5 on each side.
- **One idea,** of two to five simple shapes: what the plugin is about, not
  how it works. No letters, no words, no picture of a window.
- **Bold and round:** lines 3.5 to 5 wide, with round ends and corners. It has
  to be clear at 24 pixels.
- **One strong colour,** a light tint of it, and at most one or two more.
  All of them have to show on white. Flat, or a soft gradient.
- **Shapes and their attributes only.** Text, `<style>`, filters, scripts and
  embedded pictures are left out on the website.
- **Your own drawing.** Not floon's balloon, and another product's logo only
  if its owner allows that.

Colours that go well together, strong and light: blue `#2F7DF6` `#A9C8FF`,
violet `#7C5CFF` `#A893FF`, green `#1FA971` `#8FDDB9`, coral `#FF7A5C`
`#FFD9CC`, amber `#FFB84D` `#FFF0C9`, and `#2A2D35` for what is dark.

**Pictures** show the plugin at work, in floon:

- **The first one stands for the plugin:** the whole window, wider than high
  (about 16:9), at least 1600 pixels wide.
- **One shows the plugin from close by, for phones,** where the whole window is
  too small to read. It is a picture of its own in `images`, best the second:
  you choose what it shows, as only you know which part matters. The website
  takes the first one that is higher than wide, or nearly.
  - **What to show:** for a panel, the panel from its title down. For a page,
    one thing opened, or its upper part. For marks, notices and commands, the
    place in the window where one sees them.
  - **How:** cut that part out of a picture of the window, at least 700 pixels
    wide, higher than wide, and without half letters at its edges.
  - **Look at it 340 pixels wide,** as a phone shows it: what the plugin does
    has to be seen, and its text read.
- **Real use, with invented content:** some rows, one of them selected. No
  empty lists, no errors but those the plugin is about, and no names, paths or
  tokens of anyone.
- **Only the window's content:** no desktop, frame, shadow, arrows or slogans.
  Text has to be sharp and large enough to read.
- **No animation:** the website shows a GIF's first picture.

**Look at the icon** before you publish it, on white, at 24 and at 160 pixels.
An agent draws it as a PNG and looks at that.

### Its picture for links

`og-image.png`, beside `plugin.toml`, is what a chat or a social network shows
for a link to the plugin's page.

- **A PNG of 1200 × 630 pixels, or 2400 × 1260,** up to 5 MB.
- **The plugin's name, large,** and in a few words what it does. In a chat it
  is only about 400 pixels wide: what cannot be read then is not worth adding.
- **Its icon, and a part of its first picture** large enough to recognise.
- **Nothing within 60 pixels of the edge** that has to be seen: some crop it.

An agent makes it as an HTML page of that size and takes its picture with a
browser: `google-chrome --headless --window-size=1200,630
--screenshot=og-image.png page.html`. The ones of floon's own plugins are made
by [`plugin-og.py`](../../website/screenshots/plugin-og.py), which works for any
plugin's folder.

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
`tests/plugins/notifier-php` in floon's repository is an example. Its views are
the same for all who look: `floon plugin show` chooses in what the window shows.
