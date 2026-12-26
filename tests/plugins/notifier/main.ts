import { floon, type Attention, type Workspace } from "floon";

const TOPIC = "http://localhost:18080/floon";

const SAYS: Partial<Record<Attention, string>> = {
  needs_you: "needs you",
  done: "is done",
};

let workspace: Workspace | undefined;
floon.on("workspace.changed", (changed) => {
  workspace = changed.workspace;
});

floon.on("agent.attention", async ({ pane, attention }) => {
  const project = workspace?.projects.find((project) => JSON.stringify(project.tabs).includes(pane));
  const body = `${project?.name ?? "An agent"} ${SAYS[attention] ?? attention}`;
  const sent = await fetch(TOPIC, { method: "POST", body });
  console.log(`Sent "${body}": ${sent.status}`);
});
