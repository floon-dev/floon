import { floon } from "floon";

// Called with how things are, and again after every change.
floon.on("workspace.changed", ({ workspace }) => {
  const names = workspace.projects.map((project) => project.name);
  console.log("Projects:", names.join(", ") || "none");
});

// Called when an agent waits for the user, or finished a long turn.
floon.on("agent.attention", ({ pane, attention }) => {
  console.log(`The agent in ${pane}: ${attention}`);
});
