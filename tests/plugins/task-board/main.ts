import { floon, type AgentKind, type Outcome, type ProjectId, type Shown } from "floon";

const LANES = ["To do", "Doing", "Done"] as const;
type Lane = (typeof LANES)[number];
interface Task {
  id: number;
  title: string;
  lane: Lane;
  size: string;
  urgent: boolean;
}

const file = Bun.file(`${floon.data}/tasks.json`);
const all: Record<ProjectId, Task[]> = (await file.exists()) ? await file.json() : {};

async function keep(): Promise<void> {
  await Bun.write(file, JSON.stringify(all));
  const waiting = Object.entries(all).map(([project, tasks]) => ({
    at: { project },
    text: `${tasks.filter(({ lane }) => lane !== "Done").length} tasks`,
    tone: "quiet" as const,
  }));
  await floon.marks(waiting.filter(({ text }) => text !== "0 tasks"));
  floon.refresh();
}

async function edit(project: ProjectId, task?: Task): Promise<string | void> {
  const filled = await floon.ask<{ title?: string; lane: Lane; size?: string; urgent: boolean }>({
    title: task ? "Change the task" : "New task",
    fields: [
      { id: "title", title: "Title", value: task?.title },
      { id: "lane", title: "Lane", kind: "choice", options: [...LANES], value: task?.lane ?? "To do" },
      { id: "size", title: "Hours", kind: "number", value: Number(task?.size ?? 1) },
      { id: "urgent", title: "It is urgent", kind: "switch", value: task?.urgent ?? false },
    ],
    confirm: task ? "Change" : "Add",
  });
  if (!filled) return;
  if (!filled.title) throw new Error("A task needs a title");
  const tasks = (all[project] ??= []);
  const changed = { title: filled.title, lane: filled.lane, size: String(filled.size ?? 1), urgent: filled.urgent };
  if (task) Object.assign(task, changed);
  else tasks.push({ id: Math.max(0, ...tasks.map(({ id }) => id)) + 1, ...changed });
  await keep();
}

async function hand(project: ProjectId, task: Task): Promise<Outcome> {
  const { installed } = (await floon.now("agent.sessions")).sessions;
  const chosen = await floon.ask<{ agent: AgentKind }>({
    title: "Which agent?",
    text: task.title,
    fields: [{ id: "agent", title: "Agent", kind: "choice", options: installed, value: installed[0] }],
    confirm: "Start",
  });
  if (!chosen) return;
  const launch = { type: "agent", agent: chosen.agent, prompt: task.title } as const;
  const { pane } = await floon.call("tab.create", { project, launch });
  task.lane = "Doing";
  await keep();
  return { show: { pane: pane! } };
}

/** A terminal program in a tab of its own. */
async function notes(project: ProjectId, { id }: Task): Promise<Outcome> {
  const command = `echo notes-$((${id} + 1)); exec cat >> notes-${id}.md`;
  const launch = { type: "run", command, name: `Notes ${id}`, wide: true } as const;
  const { tab } = await floon.call("tab.create", { project, launch });
  return { show: { tab: tab! } };
}

function lane(project: ProjectId, name: Lane): Shown {
  const tasks = (all[project] ?? []).filter((task) => task.lane === name);
  const next = LANES[LANES.indexOf(name) + 1];
  return [
    { type: "heading", text: `${name} (${tasks.length})` },
    {
      type: "list",
      empty: "Nothing",
      rows: tasks.map((task) => ({
        title: task.title,
        detail: `${task.size} h`,
        status: name === "Done" ? "good" : task.urgent ? "warning" : "plain",
        action: () => edit(project, task),
        actions: {
          ...(next && { [`Move to ${next}`]: () => ((task.lane = next), keep()) }),
          "Write notes": () => notes(project, task),
          "Give to an agent": () => hand(project, task),
          Delete: () => ((all[project] = all[project]!.filter((other) => other !== task)), keep()),
        },
      })),
    },
  ];
}

floon.view("board", ({ project }) => [
  { type: "buttons", buttons: { "New task": () => edit(project) } },
  LANES.map((name) => lane(project, name)),
]);

floon.command("add", ({ project }) => {
  if (!project) throw new Error("Choose a project first");
  return edit(project);
});
