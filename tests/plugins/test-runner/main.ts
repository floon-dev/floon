import { spawn } from "node:child_process";

import { floon, panesOf, type Activity, type PaneId, type Project } from "floon";

type Settings = { tests: string; "after-turns": boolean; tries: number };

async function projects(): Promise<Project[]> {
  return (await floon.now("workspace.changed")).workspace.projects;
}

/** The end of what the tests said, if they failed. */
async function test(project: Project): Promise<string | undefined> {
  const { tests } = await floon.settings<Settings>();
  const running = spawn("sh", ["-c", tests], { cwd: project.root });
  let said = "";
  for (const output of [running.stdout, running.stderr]) output.on("data", (chunk) => (said += chunk));
  const code = await new Promise<number | null>((resolve) => running.on("close", resolve));
  console.log(`${project.name}: ${tests}: ${code === 0 ? "passed" : "failed"}`);
  return code === 0 ? undefined : said.trim().slice(-4000);
}

floon.command("run", async ({ project: id }) => {
  const project = (await projects()).find((project) => project.id === id);
  if (!project) throw new Error("Choose a project first");
  const failed = await test(project);
  if (failed !== undefined) throw new Error(`The tests of ${project.name} fail: ${failed.split("\n").at(-1)}`);
  return `The tests of ${project.name} pass`;
});

/** How often each agent was sent a failure since its tests last passed. */
const sent = new Map<PaneId, number>();
/** Agents at work on what they were sent. */
const fixing = new Set<PaneId>();
const testing = new Set<PaneId>();
let before: Activity | undefined;

floon.on("workspace.activity", async ({ activity }) => {
  const was = before;
  before = activity;
  const done = Object.keys(activity.panes).filter(
    (pane) => was?.panes[pane]?.agent?.state === "working" && activity.panes[pane]?.agent?.state === "idle",
  );
  const { "after-turns": wanted } = await floon.settings<Settings>();
  if (wanted) await Promise.all(done.map(afterTurn));
});

async function afterTurn(pane: PaneId): Promise<void> {
  const project = (await projects()).find((project) => panesOf(project).some(({ id }) => id === pane));
  if (!project || testing.has(pane)) return;
  // The user asked for something else: it counts anew.
  if (!fixing.delete(pane)) sent.delete(pane);
  testing.add(pane);
  try {
    const failed = await test(project);
    if (failed === undefined) return void sent.delete(pane);
    const times = (sent.get(pane) ?? 0) + 1;
    const { tries } = await floon.settings<Settings>();
    if (times > tries) return console.log(`Not sent again: sent ${tries} times in a row`);
    sent.set(pane, times);
    fixing.add(pane);
    await floon.call("agent.prompt", { pane, text: `The tests fail. Fix what is wrong:\n\n${failed}` });
    console.log(`Sent to the agent, ${times} of ${tries}`);
  } finally {
    testing.delete(pane);
  }
}
