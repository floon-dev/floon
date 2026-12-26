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
  type PluginValue,
  type Project,
  type Right,
} from "./protocol";

export type * from "./protocol";

/** Standard output is for floon: what is printed goes to the plugin's log. */
globalThis.console = new Console(process.stderr, process.stderr) as typeof globalThis.console;

type Params<M extends keyof Methods> = Methods[M]["params"];
/** Methods without parameters are called with the name alone. */
type Given<P> = {} extends P ? [params?: P] : [params: P];
type Handler<E extends keyof Events> = (event: Events[E]) => unknown;
/** What a command was chosen for. */
export type CommandTarget = Omit<Calls["command.run"]["params"], "command">;
/** What a command does; what it returns is said to the user, in one line. */
type CommandHandler = (at: CommandTarget) => string | void | Promise<string | void>;
/** Events that tell how things are, not what happened. */
type State = Extract<keyof Events, `${string}.changed`> | "workspace.activity" | "workspace.overview";
type Settings = Record<string, PluginValue | undefined>;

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

function say(message: object): void {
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

  /** What this plugin may do in floon. */
  async rights(): Promise<Right[]> {
    return (await hello).rights;
  },

  /** floon's version. */
  async version(): Promise<string> {
    return (await hello).server.version;
  },
};

/** Settled once floon told the settings, which it does right away. */
let heard = (): void => {};
const told = new Promise<void>((resolve) => (heard = resolve));

function isTopic(event: string): event is (typeof TOPICS)[number] {
  return (TOPICS as readonly string[]).includes(event);
}

function tellsState(event: string): boolean {
  return event.endsWith(".changed") || ["workspace.activity", "workspace.overview", "plugin.settings"].includes(event);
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
    if (method !== "command.run") throw new Error(`The plugin does not know ${method}`);
    const { command, ...at } = params as Calls["command.run"]["params"];
    const message = await (await handlerOf(command))(at);
    say({ id, result: typeof message === "string" ? { message } : {} });
  } catch (error) {
    console.error(`${method}:`, error);
    say({ id, error: { code: -32051, message: error instanceof Error ? error.message : String(error) } });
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

void listen();
