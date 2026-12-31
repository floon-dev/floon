// What plugins import as "floon": it speaks floon's protocol over standard
// input and output, so that a plugin only calls and listens.

import { Console } from "node:console";

import {
  PROTOCOL_VERSION,
  TOPICS,
  type Calls,
  type Events,
  type Methods,
  type Pane,
  type PluginBlock,
  type PluginContent,
  type PluginIcon,
  type PluginMark,
  type PluginQuestion,
  type PluginTone,
  type PluginValue,
  type Project,
  type ProjectId,
  type Right,
  type ShownView,
  type Target,
} from "./protocol";

export type * from "./protocol";

/** Standard output is for floon: what is printed goes to the plugin's log. */
globalThis.console = new Console(process.stderr, process.stderr) as typeof globalThis.console;

type Params<M extends keyof Methods> = Methods[M]["params"];
/** Methods without parameters are called with the name alone. */
type Given<P> = {} extends P ? [params?: P] : [params: P];
type Handler<E extends keyof Events> = (event: Events[E]) => unknown;
/** What a command was chosen for, and in `texts` what it was given on the command line: as many as it `takes`. */
export type CommandTarget = Omit<Calls["command.run"]["params"], "command" | "texts"> & { texts: string[] };
/** What came of it: said to the user in one line, and where to take them, such as a tab opened for them, or a page on the web. `copy` goes on their clipboard. */
export type Outcome = string | { message?: string; show?: Target; open?: string; copy?: string } | void;
/** What a command does. */
type CommandHandler = (at: CommandTarget) => Outcome | Promise<Outcome>;
/** These, as those that end with `.changed`, tell how things are, not what happened. */
const STATES = ["workspace.activity", "workspace.focus", "workspace.overview", "agent.sessions"] as const;
type State = Extract<keyof Events, `${string}.changed`> | (typeof STATES)[number];
type Settings = Record<string, PluginValue | undefined>;

/** A request made as the user. */
export interface SignedIn {
  /** GET if left out. */
  method?: string;
  headers?: Record<string, string>;
  body?: string;
  /** What it does, for the user who is asked before a change: "Run the failed jobs again". */
  why?: string;
}

/** What is done when the user chooses it. */
export type Action = () => Outcome | Promise<Outcome>;
/** A field the user types into, to find something. */
export interface Search {
  /** What is looked for now: what `action` was last called with. */
  text: string;
  /** What it is for, while empty: "Search tasks". */
  hint?: string;
  /** How much was found: "12 of 75", or how much there is while nothing is looked for. */
  found?: string;
  /** Called with what the user typed, as they type. */
  action: (text: string) => Outcome | Promise<Outcome>;
}
/** Several things of which one is chosen. */
export interface Choice {
  /** What is chosen: "Project". */
  title: string;
  /** What choosing each does, by what it is called. */
  options: Record<string, Action>;
  /** What the one that is chosen now is called. */
  chosen?: string;
}
/** A row of a list. */
export interface Row {
  title: string;
  /** How its title is meant: `quiet` for one that matters less than the others. */
  tone?: PluginTone;
  /** More about it, less visible. */
  detail?: string;
  /** How its detail is meant, where that says how the row stands: `busy`, `warning`. */
  detail_tone?: PluginTone;
  /** How much it is, at its end: "$1.80". */
  amount?: string | { text: string; tone?: PluginTone };
  /** How it stands, shown as a sign before its title. */
  status?: PluginTone;
  /** How deep it stands in a tree: 0 or left out at the top, 1 below a row of that. */
  level?: number;
  /** Whether what is in it shows, for a row with rows below it: its action has to open and close it, or `fold`. */
  expanded?: boolean;
  /** What a click on its arrow, Right and Left do, for a row that does something else when chosen: open and close it. */
  fold?: Action;
  /** Opens as a card: while it is `expanded`, it stands out with the rows below it that belong to it. Its detail and amount are at the end. Chosen again, it closes, by its `fold`. */
  card?: boolean;
  /** All of what its title is short for, such as a message: a card shows it in place of the title. */
  text?: string;
  /** What was printed, such as the end of a log, in lines below the row. */
  output?: string;
  /** What choosing the row does. */
  action?: Action;
  /** What else can be done with it, by what it is called: its menu. */
  actions?: Record<string, Action>;
}
/** Names what follows, up to the next heading. */
export interface Heading {
  type: "heading";
  text: string;
  /** Before the text, for what the view as a whole is about: the text then stands out, as in floon's own tabs. */
  icon?: PluginIcon;
  /** More about it, less visible, such as how much there is: "18 prompts". */
  detail?: string;
  /** Whether what it names shows, in a frame while it does: with an arrow, and `action` has to change it. Without one it stays as it is. */
  expanded?: boolean;
  /** How what it names stands, as a dot after its text: for what is under way or needs the user while that does not show. */
  status?: PluginTone;
  /** How deep it stands: 1 for one that names a part of what the heading before it names. */
  level?: number;
  /** What choosing it does. */
  action?: Action;
}
export interface List {
  type: "list";
  rows: Row[];
  /** What to say when there are no rows. */
  empty?: string;
  /**
   * For a list whose newest row is the last, as in a chat: the view begins at
   * its end and stays there while rows come, until the user scrolls away.
   * Says what the rows are of, such as the id of a session: with another one,
   * the view begins at its end again. Counts for a view's last list.
   */
  follow?: string;
}
/** A row of a table, with a cell for each column. */
export interface Cells {
  cells: (string | number)[];
  action?: Action;
  actions?: Record<string, Action>;
}
/** A column or a bar of a chart. */
export interface Point {
  /** What it is: "Mon". */
  title: string;
  /** How much, for each of the chart's series. */
  values: number[];
  /** How much, as it reads: "2 h 50". */
  detail?: string;
  /** More about it, told where the user points at it. */
  hint?: string;
  /** What a click on it does. Offer another way to the same: keys do not get there. */
  action?: Action;
}
/** A text of any number of lines that the user writes, such as a note. It has the room that is left: a view has one at most, and only `keys` after it. */
export interface Editor {
  type: "editor";
  /** Names the text: with another one, the cursor and what can be undone start anew. */
  id: string;
  /** What it says now: what `changed` was last called with, unless the plugin changed it since. */
  text: string;
  /** What it is for, while empty: "Write something". */
  hint?: string;
  /** Shows Markdown's titles, links and tasks as such: a task is ticked off with a click. */
  markdown?: boolean;
  /** The lines the user has not seen yet, from 0: they stand out until the user writes. */
  new?: number[];
  /** Called with all of the text, as the user types. Keep it as it is. Never called with a change of what the text no longer says: floon brings both changes together first. */
  changed: (text: string) => unknown;
  /** What Esc does, such as going back to a list. */
  leave?: Action;
}
/** Does something with the lines of the view's text that the user chose. */
export type LinesAction = (lines: string) => Outcome | Promise<Outcome>;
/** Something the user can do with a key, wherever they are in the view. */
export interface Key {
  /** With `{lines}` in it, it is about lines of the view's text: "Send {lines} to an agent" reads "Send 2 lines to an agent", and the action gets them. */
  title: string;
  /** With Ctrl or Alt: "alt+enter". floon's own come first. */
  key: string;
  action?: LinesAction;
  /** In place of an action, what the user chooses from first, the likely one first. */
  choices?: { title: string; detail?: string; divided?: boolean; action: LinesAction }[];
}
/** A part of what a view shows. */
export type Block =
  | Exclude<PluginBlock, { type: "heading" | "list" | "table" | "buttons" | "filters" | "chart" | "editor" | "keys" }>
  | Editor
  | { type: "keys"; keys: Key[] }
  | Heading
  | List
  | { type: "table"; columns: (string | { title: string; number?: boolean })[]; rows: Cells[] }
  | { type: "buttons"; buttons: Record<string, Action> }
  | { type: "chart"; series: string[]; points: Point[]; over_time?: boolean }
  | { type: "filters"; search?: Search; choices?: Choice[] };
/** What a view shows: blocks, or text. What is not there is left out, for `condition && block`. */
export type Shown = string | Block | false | null | undefined | Shown[];
/** Where a view shows. */
export interface ViewAt {
  project: ProjectId;
  /** Whether it is for one who looks on their own, such as an agent, and not what the user sees. */
  apart: boolean;
  /**
   * What the user chose in the view, such as what they search for: made by
   * `make` the first time, and the same from then on, to be changed by
   * actions. The windows of a project have it in common; one who looks on
   * their own, such as an agent with `floon plugin show`, has another.
   */
  keep<T extends object>(make: () => T): T;
}
/** Says what a view shows for a project. */
type Render = (at: ViewAt) => Shown | Promise<Shown>;

/** Why floon did not do what it was asked. */
export class FloonError extends Error {
  override name = "FloonError";

  constructor(
    message: string,
    /** What went wrong, e.g. "not_allowed" or "not_found". */
    readonly kind: string,
    readonly code: number,
    /** More about it, for some kinds. */
    readonly data: Record<string, unknown>,
  ) {
    super(message);
  }
}

interface Waiting {
  resolve(result: never): void;
  reject(error: Error): void;
  /** Where the plugin called, for an error to say. */
  called: Error;
}

const waiting = new Map<number, Waiting>();
const handlers = new Map<string, Handler<never>[]>();
/** The last of each event that tells how things are, for who asks later. */
const last = new Map<string, unknown>();
const commands = new Map<string, CommandHandler>();
/** Commands that came before the plugin said what they do. */
const early = new Map<string, () => void>();
let asked = 0;
let subscribing = false;
/** Settled once floon told what was subscribed to last. */
let subscribed: Promise<void> = Promise.resolve();

/** Whether floon runs this. In the plugin's own tests, nobody is there to talk to. */
const isRun = process.env.FLOON_PLUGIN !== undefined;

function say(message: object): void {
  if (!isRun) return;
  process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
}

function send(method: string, params: unknown): Promise<never> {
  const id = ++asked;
  say({ id, method, params });
  const called = new Error();
  return new Promise((resolve, reject) => waiting.set(id, { resolve, reject, called }));
}

interface Hello {
  server: { version: string };
  rights: Right[];
}

const hello: Promise<Hello> = send("initialize", {
  protocol: PROTOCOL_VERSION,
  client: { name: process.env.FLOON_PLUGIN ?? "plugin", version: process.env.FLOON_PLUGIN_VERSION ?? "0" },
});

export const floon = {
  /** The folder this plugin may keep files in. */
  data: process.env.FLOON_PLUGIN_DATA ?? ".",

  /** Has floon do something, or asks it: every method is in the reference. */
  call<M extends keyof Methods>(method: M, ...[params]: Given<Params<M>>): Promise<Methods[M]["result"]> {
    return send(method, params ?? {});
  },

  /**
   * Calls `handler` for each such event from now on. For those that tell how
   * things are, such as `workspace.changed`, it is called with that first.
   */
  on<E extends keyof Events>(event: E, handler: Handler<E>): void {
    const others = handlers.get(event);
    handlers.set(event, [...(others ?? []), handler as Handler<never>]);
    if (last.has(event)) queueMicrotask(() => void handle(event, handler as Handler<never>, last.get(event)));
    if (others || !isTopic(event) || subscribing) return;
    subscribing = true;
    // Once for all that are added together.
    subscribed = Promise.resolve().then(async () => {
      subscribing = false;
      const events = [...handlers.keys()].filter(isTopic);
      try {
        const told = await floon.call("events.subscribe", { events });
        for (const name of events) {
          if (!told.events.includes(name)) console.error(`Not told of ${name}: "rights" in plugin.toml does not allow it`);
        }
      } catch (error) {
        console.error(`Not told of ${events.join(", ")}:`, error);
      }
    });
  },

  /**
   * How things are now, such as the projects by `workspace.changed`. Also
   * right after the start, when no event came yet.
   */
  async now<E extends State>(event: E): Promise<Events[E]> {
    if (!handlers.has(event)) floon.on(event, () => {});
    if (!last.has(event)) await subscribed;
    if (!last.has(event)) throw new Error(`Not told of ${event}: "rights" in plugin.toml does not allow it`);
    return last.get(event) as Events[E];
  },

  /**
   * Says what the command `id` of plugin.toml does. What `handler` returns is
   * said to the user, and an error it throws too.
   */
  command(id: string, handler: CommandHandler): void {
    commands.set(id, handler);
    early.get(id)?.();
  },

  /**
   * The plugin's settings, by id, as they are now. One without a value or a
   * default is undefined. `plugin.settings` tells when the user changes one.
   */
  async settings<S extends Settings = Settings>(): Promise<S> {
    await told;
    return (last.get("plugin.settings") as Events["plugin.settings"]).settings as S;
  },

  /**
   * Says what the view `id` of plugin.toml shows. `render` is called when the
   * user opens it, after each of its actions, and by `floon.refresh`: never
   * for a view that nobody sees. An error it throws shows in its place.
   */
  view(id: string, render: Render): void {
    renders.set(id, render);
    floon.refresh(id);
  },

  /** Shows a view anew, or all, where they are open. */
  refresh(id?: string): void {
    for (const view of open.values()) if (id === undefined || view.view === id) void draw(view);
  },

  /** The projects a view is open for now: to look for news more often while somebody sees it. */
  openFor(id: string): ProjectId[] {
    const shown = [...open.values()].filter(({ view }) => view === id);
    return [...new Set(shown.map(({ project }) => project))];
  },

  /**
   * As `fetch`, but signed in as the user: with the sign-in git has for the
   * host, which the plugin never sees. For the hosts under `accounts` in
   * plugin.toml and their `api.`, e.g. api.github.com for github.com. The
   * answer's `signedIn` is false where git has none. Before anything but a
   * GET or HEAD, floon asks the user, who sees your `why`.
   */
  async fetch(url: string | URL, init: SignedIn = {}): Promise<Response & { signedIn: boolean }> {
    const headers = Object.fromEntries(new Headers(init.headers));
    const { status, headers: said, body, signed_in: signedIn } = await floon.call("account.fetch", {
      ...init,
      url: String(url),
      headers,
    });
    // Those have no body, not even an empty one.
    const bare = [204, 205, 304].includes(status);
    return Object.assign(new Response(bare ? null : body, { status, headers: said }), { signedIn });
  },

  /**
   * Asks the user, and waits until they answer. Gives what they filled in, by
   * field, and undefined if they cancelled. Without fields: a yes or no.
   */
  async ask<A extends Settings = Settings>(question: PluginQuestion): Promise<A | undefined> {
    const { confirmed, values } = await floon.call("ui.ask", question);
    return confirmed ? ((values ?? {}) as A) : undefined;
  },

  /** Tells the user something, in one line that goes away by itself. */
  async notify(message: string, tone: PluginTone = "plain"): Promise<void> {
    await floon.call("ui.notify", { message, tone });
  },

  /** Sets all of the plugin's marks, in place of those it had. */
  async marks(marks: PluginMark[]): Promise<void> {
    await floon.call("ui.set_marks", { marks });
  },

  /** What this plugin may do in floon. */
  async rights(): Promise<Right[]> {
    return (await hello).rights;
  },

  /** floon's version. */
  async version(): Promise<string> {
    return (await hello).server.version;
  },
};

/** What floon is told: that a change is of a text that says something else by now. */
type Done = Outcome | { stale: true };
/** What an action does, with what was typed for one of a field, and what a text said before. */
type Does = (text: string, before?: string | null) => Done | Promise<Done>;
/** Its actions by the name they have in it. */
type Named = [name: string, action: Does][];
/** The name of a field's action: always the same, as typing goes on while what is found changes. */
const SEARCH = "search";
/** Begins the name of the action for a text's changes: that is always the same too. */
const WRITE = "write:";
/** Changes of texts, one after the other: each is of what the one before made of it. */
let writing: Promise<unknown> = Promise.resolve();

/** A view that shows now. */
interface Open extends ShownView {
  /** What it shows, as last told, with actions named by their place. */
  told?: string;
  /** Which of all that was shown it is: an action is named by it too, so that a click on what showed before does what it said. */
  shows: number;
  actions: Map<string, Does>;
  /** Those of what it showed before, the last one first, and when that was replaced. */
  before: { actions: Map<string, Does>; at: number }[];
  drawing: boolean;
  again: boolean;
}

/** Milliseconds for which what a view showed before still counts: while the user types, it is another one with each letter. */
const RECENT = 2_000;
/** What `action` does in what the view shows, or showed a moment ago. */
function doesOf(at: Open | undefined, action: string): Does | undefined {
  return at?.actions.get(action) ?? at?.before.find(({ actions }) => actions.has(action))?.actions.get(action);
}

const renders = new Map<string, Render>();
const open = new Map<string, Open>();
/** What the views did that showed before: they show the same again until they are drawn anew. */
const closed = new Map<string, Map<string, Does>>();
/** Counts all that was shown. */
let shows = 0;
/** Names a view, for a project, and for one who looks at it on their own. */
const place = ({ view, project, apart = "" }: ShownView): string => `${view} ${project} ${apart}`;
/** What was chosen in each view. */
const kept = new Map<string, object>();

/** Takes the views that show now. */
function shown({ views }: { views: ShownView[] }): void {
  const now = new Set(views.map(place));
  for (const [key, { actions, apart }] of open) {
    if (now.has(key)) continue;
    open.delete(key);
    // Nobody comes back to one of somebody's own.
    if (apart === undefined) closed.set(key, actions);
    else kept.delete(key);
  }
  for (const { view, project, apart } of views) {
    const key = place({ view, project, apart });
    if (open.has(key)) continue;
    const actions = closed.get(key) ?? new Map<string, Does>();
    closed.delete(key);
    const opened = { view, project, apart, shows, actions, before: [], drawing: false, again: false };
    open.set(key, opened);
    void draw(opened);
  }
}

/** Shows a view, one time after the other. */
async function draw(at: Open): Promise<void> {
  if (!renders.has(at.view)) return;
  at.again = true;
  if (at.drawing) return;
  at.drawing = true;
  while (at.again && open.get(place(at)) === at) {
    at.again = false;
    try {
      await tell(at, await contentOf(at));
    } catch (error) {
      console.error(`${at.view}:`, error);
    }
  }
  at.drawing = false;
}

/** What a view is to show, and what its actions do. */
async function contentOf(at: ShownView): Promise<{ content: PluginContent; actions: Named }> {
  const actions: Named = [];
  try {
    const key = place(at);
    const keep = <T extends object>(make: () => T): T => {
      const chosen = (kept.get(key) as T | undefined) ?? make();
      kept.set(key, chosen);
      return chosen;
    };
    const blocks = await renders.get(at.view)!({ project: at.project, apart: at.apart != null, keep });
    return { content: { blocks: flat(blocks).map((block) => plain(block, actions)) }, actions };
  } catch (error) {
    console.error(`${at.view}:`, error);
    return { content: { failed: messageOf(error) }, actions: [] };
  }
}

/** Another one each time the plugin starts, so that what showed before does nothing else now. */
const started = Date.now().toString(36);
/** Names what a view shows now, for its actions. */
const nameOf = (at: Open): string => `${started}.${at.shows}`;

async function tell(at: Open, { content, actions }: { content: PluginContent; actions: Named }): Promise<void> {
  const told = JSON.stringify(content);
  const same = told === at.told;
  if (!same) at.shows = ++shows;
  const nameIn = (name: string) => (name === SEARCH || name.startsWith(WRITE) ? name : `${nameOf(at)}.${name}`);
  const named = new Map(actions.map(([name, action]) => [nameIn(name), action]));
  if (!same) {
    const now = Date.now();
    // The one before counts as long as this one shows.
    at.before = [{ actions: at.actions, at: now }, ...at.before.filter((one) => now - one.at < RECENT)];
  }
  at.actions = named;
  if (same) return;
  at.told = told;
  const names = ["action", "fold", "leave"];
  const prefixed = JSON.parse(told, (key, value) => (names.includes(key) ? nameIn(value) : value)) as PluginContent;
  const { view, project, apart } = at;
  await floon.call("ui.show", { view, project, apart, content: prefixed });
}

function flat(shown: Shown): Block[] {
  if (Array.isArray(shown)) return shown.flatMap(flat);
  if (typeof shown === "string") return shown === "" ? [] : [{ type: "text", text: shown }];
  return shown ? [shown] : [];
}

/** `text` as floon shows it, and has it in `before`: without control characters but for new lines and tabs. */
const readable = (text: string): string => text.replace(/(?![\n\t])\p{Cc}/gu, "");

/** `block` as floon takes it, its actions named by their place in `actions`. */
function plain(block: Block, actions: Named): PluginBlock {
  const name = (action: Does, as = String(actions.length)): string => {
    actions.push([as, action]);
    return as;
  };
  const menu = (of: Record<string, Action> = {}) =>
    Object.entries(of).map(([title, action]) => ({ title, action: name(action) }));
  const does = (of: { action?: Action; actions?: Record<string, Action> }) => ({
    ...(of.action && { action: name(of.action) }),
    ...(of.actions && { actions: menu(of.actions) }),
  });
  switch (block.type) {
    case "heading": {
      const { action, ...rest } = block;
      return { ...rest, ...does({ action }) };
    }
    case "list": {
      const { rows, ...rest } = block;
      const plainly = ({ amount, fold, ...row }: Row) => ({
        ...row,
        ...does(row),
        ...(amount && { amount: typeof amount === "string" ? { text: amount } : amount }),
        ...(fold && { fold: name(fold) }),
      });
      return { ...rest, rows: rows.map(plainly) as never };
    }
    case "table": {
      const columns = block.columns.map((column) => (typeof column === "string" ? { title: column } : column));
      return { type: "table", columns, rows: block.rows.map((row) => ({ cells: row.cells.map(String), ...does(row) })) };
    }
    case "buttons":
      return { type: "buttons", buttons: menu(block.buttons) };
    case "chart":
      return { ...block, points: block.points.map((point) => ({ ...point, ...does(point) })) as never };
    case "filters": {
      const { search, choices = [] } = block;
      return {
        type: "filters",
        ...(search && { search: { ...search, action: name(search.action, SEARCH) } }),
        choices: choices.map(({ title, options, chosen }) => {
          const at = Object.keys(options).indexOf(chosen ?? "");
          return { title, options: menu(options), ...(at >= 0 && { chosen: at }) };
        }),
      };
    }
    case "editor": {
      const { changed, leave, ...rest } = block;
      const write: Does = async (text, before) => {
        if (before != null && before !== readable(block.text)) return { stale: true };
        await changed(text);
      };
      return { ...rest, action: name(write, `${WRITE}${block.id}`), ...(leave && { leave: name(leave) }) };
    }
    case "keys": {
      const plainly = ({ action, choices, ...key }: Key) => ({
        ...key,
        ...(action && { action: name(action) }),
        ...(choices && { choices: choices.map((choice) => ({ ...choice, action: name(choice.action) })) }),
      });
      return { type: "keys", keys: block.keys.map(plainly) };
    }
    default:
      return block;
  }
}

/** Has the plugin take what the user wrote, unless its text says something else by now than what that is a change of. */
async function write(at: ShownView, { action, text, before }: Calls["ui.act"]["params"]): Promise<Done> {
  // As it is now: it may have changed since it was last shown.
  const now = new Map((await contentOf(at)).actions);
  const key = place(at);
  const does = now.get(action) ?? doesOf(open.get(key), action) ?? closed.get(key)?.get(action);
  if (!does) throw new Error("The text you wrote in is gone");
  return does(text ?? "", before);
}

/** Does what the user chose in a view, and shows it anew. */
async function act(params: Calls["ui.act"]["params"]): Promise<Done> {
  const { view, project, apart, action, text } = params;
  if (action.startsWith(WRITE)) {
    const written = writing.then(() => write({ view, project, apart }, params));
    writing = written.catch(() => {});
    return written.finally(() => floon.refresh(view));
  }
  const at = open.get(place({ view, project, apart }));
  const does = doesOf(at, action);
  if (!does) throw new Error("That has changed: choose again");
  try {
    return await does(text ?? "");
  } finally {
    floon.refresh(view);
  }
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Settled once floon told the settings, which it does right away. */
let heard = (): void => {};
const told = new Promise<void>((resolve) => (heard = resolve));

function isTopic(event: string): event is (typeof TOPICS)[number] {
  return (TOPICS as readonly string[]).includes(event);
}

function tellsState(event: string): boolean {
  return event.endsWith(".changed") || event === "plugin.settings" || (STATES as readonly string[]).includes(event);
}

/** The terminals of a project, in the order of its tabs. */
export function panesOf(project: Project): Pane[] {
  return project.tabs.flatMap((tab) => ("panes" in tab ? tab.panes : []));
}

/** An error in a handler is printed, and the plugin goes on. */
async function handle(event: string, handler: Handler<never>, params: unknown): Promise<void> {
  try {
    await handler(params as never);
  } catch (error) {
    console.error(`${event}:`, error);
  }
}

/** Does what floon asks, and answers it. */
async function answer(id: number, method: string, params: unknown): Promise<void> {
  try {
    let outcome: Done;
    if (method === "command.run") {
      const { command, texts = [], ...at } = params as Calls["command.run"]["params"];
      outcome = await (await handlerOf(command))({ ...at, texts });
    } else if (method === "ui.act") {
      outcome = await act(params as Calls["ui.act"]["params"]);
    } else {
      throw new Error(`The plugin does not know ${method}`);
    }
    say({ id, result: typeof outcome === "string" ? { message: outcome } : (outcome ?? {}) });
  } catch (error) {
    // The user knows that they said no.
    if (error instanceof FloonError && error.kind === "declined") return say({ id, result: {} });
    console.error(`${method}:`, error);
    say({ id, error: { code: -32051, message: messageOf(error) } });
  }
}

/** A plugin may still be starting, and say soon what its command does. */
async function handlerOf(command: string): Promise<CommandHandler> {
  if (!commands.has(command)) {
    await new Promise<void>((resolve) => {
      early.set(command, resolve);
      setTimeout(resolve, 10_000);
    });
    early.delete(command);
  }
  const handler = commands.get(command);
  if (!handler) throw new Error(`The plugin does not say what "${command}" does: floon.command("${command}", …)`);
  return handler;
}

interface Message {
  id?: number;
  method?: string;
  params?: unknown;
  result?: unknown;
  error?: { code: number; message: string; data?: { kind?: string } & Record<string, unknown> };
}

function receive({ id, method, params, result, error }: Message): void {
  if (method !== undefined && id !== undefined) return void answer(id, method, params);
  if (method !== undefined) {
    if (tellsState(method)) last.set(method, params);
    if (method === "plugin.settings") heard();
    if (method === "ui.shown") shown(params as Events["ui.shown"]);
    for (const handler of handlers.get(method) ?? []) void handle(method, handler, params);
    return;
  }
  const answered = waiting.get(id ?? 0);
  waiting.delete(id ?? 0);
  if (!error) return answered?.resolve(result as never);
  const { kind = "", ...data } = error.data ?? {};
  const failure = new FloonError(error.message, kind, error.code, data);
  // Not here, but in the plugin's own code.
  const lines = answered?.called.stack?.split("\n").filter((line) => !line.includes(import.meta.path)) ?? [];
  failure.stack = [`FloonError: ${error.message}`, ...lines.slice(1)].join("\n");
  answered?.reject(failure);
}

async function listen(): Promise<never> {
  const text = new TextDecoder();
  let line = "";
  for await (const chunk of process.stdin) {
    line += text.decode(chunk as Uint8Array, { stream: true });
    const lines = line.split("\n");
    line = lines.pop() ?? "";
    for (const message of lines) if (message) receive(JSON.parse(message) as Message);
  }
  // floon is done with this plugin.
  process.exit(0);
}

if (isRun) void listen();
