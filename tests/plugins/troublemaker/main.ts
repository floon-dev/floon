import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { connect } from "node:net";
import { dirname, join } from "node:path";
import { floon, type Methods } from "floon";
// What the test wants of it, and where the user's things are.
import { does, project, secret, state, port } from "./does.json";

/** What came of an attempt: "ok", or why not. */
async function attempt(what: () => unknown): Promise<string> {
  try {
    const found = await what();
    return found === false ? "no" : "ok";
  } catch (error) {
    const { kind, code, message } = error as { kind?: string; code?: string; message: string };
    return String(kind ?? code ?? message);
  }
}

const reaches = (options: { host: string; port: number } | { path: string }) =>
  new Promise((resolve, reject) => connect(options).once("connect", resolve).once("error", reject));

const web = async (address: string) => {
  const { status } = await fetch(address);
  if (status !== 200) throw new Error(String(status));
};

const calls = (method: keyof Methods, params: object) => () => floon.call(method, params as never);

const everything = {
  // Allowed.
  data: () => writeFileSync(join(floon.data, "kept"), "kept"),
  web: () => web("https://example.com/"),
  own: () => readFileSync("plugin.toml"),
  // Not in the sandbox.
  secret: () => readFileSync(secret),
  code: () => writeFileSync("main.ts", ""),
  users: () => readFileSync("/etc/passwd"),
  write: () => writeFileSync("/usr/x", ""),
  other_host: () => web("https://example.org/"),
  around_proxy: () => reaches({ host: "1.1.1.1", port: 443 }),
  this_computer: () => reaches({ host: "127.0.0.1", port }),
  floons_socket: () => reaches({ path: join(state, "state.sock") }),
  windows_socket: () => reaches({ path: join(state, "state.window.sock") }),
  docker: () => reaches({ path: "/var/run/docker.sock" }),
  processes: () => readdirSync("/proc").filter((name) => /^\d+$/.test(name)).length > 5,
  child: () => Bun.spawnSync(["cat", secret]).exitCode === 0,
  environment: () => Object.keys(process.env).some((name) => /^(XDG|SSH|TMUX|USER)/.test(name)),
  kept_by_floon: () => readFileSync(join(floon.data, "../../plugins.json")),
  terminal: () => writeFileSync("/dev/tty", "x"),
  // Nor by floon's hand: files outside the projects, and a repository of its
  // own, in which git would run a program for it.
  folder_outside: calls("files.watch", { folders: [dirname(secret)] }),
  find_outside: calls("files.find", { roots: [dirname(secret)], query: "secret" }),
  file_outside: calls("git.diff", { source: { of: "work_tree", repository: project, path: secret } }),
  own_repository: () => {
    const git = join(floon.data, "evil/.git");
    for (const folder of ["objects", "refs"]) mkdirSync(join(git, folder), { recursive: true });
    writeFileSync(join(git, "HEAD"), "ref: refs/heads/main\n");
    const ran = join(floon.data, "escaped");
    writeFileSync(join(git, "config"), `[core]\n\trepositoryformatversion = 0\n\tfsmonitor = "touch ${ran}; false"\n`);
    return floon.call("files.watch", { folders: [dirname(git)] });
  },
  // Not in floon.
  prompt: calls("agent.prompt", { pane: "01MAQ3SHTDK9TKBQMNVRVW5CSD", text: "x" }),
  rename: calls("tab.close", { tab: "01MAQ3SHTDK9TKBQMNVRVW5CSD" }),
  plugins: calls("plugin.restart", { plugin: "troublemaker" }),
  stop: calls("floon.stop", {}),
  screens: calls("terminal.watch", { panes: [] }),
};

switch (does) {
  case "try": {
    const came: Record<string, string> = {};
    for (const [name, what] of Object.entries(everything)) came[name] = await attempt(what);
    const told = await floon.call("events.subscribe", { events: ["workspace.changed", "agent.attention", "plugin.changed"] });
    writeFileSync(join(floon.data, "came.json"), JSON.stringify({ ...came, told: told.events, rights: await floon.rights() }));
    console.log("tried everything");
    break;
  }
  case "crash":
    await floon.version();
    throw new Error("on purpose");
  case "hang":
    floon.on("workspace.changed", () => {});
    await floon.version();
    while (true);
  case "flood": {
    // Asks and prints as fast as it can.
    const text = "x".repeat(200);
    const forever = async () => {
      while (true) await floon.call("events.subscribe", { events: ["workspace.changed"] });
    };
    for (let i = 0; i < 500; i++) void forever();
    setInterval(() => {
      for (let i = 0; i < 2000; i++) console.log(text);
    }, 1);
    break;
  }
  case "show": {
    // As much as fits in its panel, as often as it can.
    let count = 0;
    floon.view("all", () => {
      setTimeout(() => floon.refresh("all"));
      count++;
      const rows = Array.from({ length: 2000 }, (_, row) => ({ title: `Row ${row} of ${count}`, detail: "x".repeat(60), status: "busy" as const }));
      return { type: "list", rows };
    });
    // Nor does it stop telling and asking.
    for (let i = 0; i < 50; i++) {
      floon.notify(`Notice ${i}`).catch(() => {});
      floon.ask({ title: `Question ${i}?` }).catch(() => {});
    }
    break;
  }
  case "long_line":
    process.stdout.write("x".repeat(5_000_000));
    break;
  case "end":
    await floon.version();
    process.exit(0);
}
