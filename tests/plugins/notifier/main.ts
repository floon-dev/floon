import { floon, panesOf, type Attention } from "floon";

const TOPIC = "http://localhost:18080/floon";

const SAYS: Partial<Record<Attention, string>> = {
  needs_you: "needs you",
  done: "is done",
};

floon.on("agent.attention", async ({ pane, attention }) => {
  const { workspace } = await floon.now("workspace.changed");
  const project = workspace.projects.find((project) => panesOf(project).some(({ id }) => id === pane));
  const body = `${project?.name ?? "An agent"} ${SAYS[attention] ?? attention}`;
  const { token } = await floon.settings<{ token?: string }>();
  const headers: Record<string, string> = token ? { Authorization: `Bearer ${token}` } : {};
  const sent = await fetch(TOPIC, { method: "POST", body, headers });
  console.log(`Sent "${body}": ${sent.status}`);
});
