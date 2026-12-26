// What plugins import as "floon": it speaks floon's protocol over standard
// input and output, so that a plugin only calls and listens.

import { Console } from "node:console";

import { PROTOCOL_VERSION, type Events, type Methods, type Right } from "./protocol";

export type * from "./protocol";

/** Standard output is for floon: what is printed goes to the plugin's log. */
globalThis.console = new Console(process.stderr, process.stderr) as typeof globalThis.console;

type Params<M extends keyof Methods> = Methods[M]["params"];
/** Methods without parameters are called with the name alone. */
type Given<P> = {} extends P ? [params?: P] : [params: P];
type Handler<E extends keyof Events> = (event: Events[E]) => unknown;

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
let asked = 0;
let subscribing = false;

function send(method: string, params: unknown): Promise<never> {
  const id = ++asked;
  process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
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
    if (others) {
      others.push(handler as Handler<never>);
      if (last.has(event)) queueMicrotask(() => void handle(event, handler as Handler<never>, last.get(event)));
      return;
    }
    handlers.set(event, [handler as Handler<never>]);
    if (subscribing) return;
    subscribing = true;
    // Once for all that are added together.
    queueMicrotask(async () => {
      subscribing = false;
      const events = [...handlers.keys()] as Params<"events.subscribe">["events"];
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

  /** What this plugin may do in floon. */
  async rights(): Promise<Right[]> {
    return (await hello).rights;
  },

  /** floon's version. */
  async version(): Promise<string> {
    return (await hello).server.version;
  },
};

/** An error in a handler is printed, and the plugin goes on. */
async function handle(event: string, handler: Handler<never>, params: unknown): Promise<void> {
  try {
    await handler(params as never);
  } catch (error) {
    console.error(`${event}:`, error);
  }
}

interface Message {
  id?: number;
  method?: string;
  params?: unknown;
  result?: unknown;
  error?: { code: number; message: string; data?: { kind?: string } & Record<string, unknown> };
}

function receive({ id, method, params, result, error }: Message): void {
  if (method !== undefined) {
    if (method.endsWith(".changed")) last.set(method, params);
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
