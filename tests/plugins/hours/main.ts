import { floon, FloonError } from "floon";

const MINUTE = 60_000;

// They are told again as an agent goes on.
floon.on("agent.sessions", () => floon.refresh("hours"));

floon.view("hours", async ({ project, keep }) => {
  const chosen = keep(() => ({ text: "", unit: "Minutes" }));
  const { text, unit } = chosen;
  const { sessions } = await floon.now("agent.sessions");
  const [session] = sessions.projects[project] ?? [];
  if (!session) return "No session yet";
  const { agent, id } = session;
  const { stretches, commits } = await floon.call("agent.read_work", { project, agent, session: id });
  const gone = await floon.call("agent.read_work", { project, agent, session: "gone" }).catch((error) => error);
  const minutes = stretches.map(({ began, ended }) => (ended - began) / MINUTE);
  const tokens = stretches.flatMap((stretch) => stretch.tokens).reduce((sum, { output }) => sum + output, 0);
  const units = ["Minutes", "Hours", "Days", "Weeks", "Months"];
  const found = commits.filter(({ message }) => message.toLowerCase().includes(text));
  return [
    {
      type: "filters",
      search: { text, hint: "Search commits", found: text && `${found.length} found`, action: (typed) => void (chosen.text = typed) },
      choices: [
        { title: "Unit", chosen: unit, options: Object.fromEntries(units.map((one) => [one, () => void (chosen.unit = one)])) },
        { title: "Kind", chosen: "Work", options: { Work: () => {}, Rest: () => "No rest" } },
      ],
    },
    `In ${unit}, of ${text || "all"}`,
    {
      type: "figures",
      figures: [
        { title: "Worked", value: `${minutes.reduce((sum, one) => sum + one, 0)} min` },
        { title: "Wrote", value: `${tokens} tokens`, detail: stretches[0]?.prompt ?? "" },
      ],
    },
    {
      type: "chart",
      over_time: true,
      series: ["Agents", "You"],
      points: minutes.map((one, at) => ({ title: `T${at}`, values: [one, 1], detail: `${one} min`, hint: "and more", action: () => `Chose T${at}` })),
    },
    { type: "chart", series: ["Lines"], points: commits.map(({ message, lines }) => ({ title: message, values: [lines], detail: `${lines} lines` })) },
    `${commits.length} commits, ${commits.filter((commit) => commit.by_agent).length} by the agent`,
    gone instanceof FloonError && `Of another: ${gone.kind}`,
    { type: "buttons", buttons: { Copy: () => ({ copy: `${minutes.join("+")}\u001b[2J minutes` }) } },
  ];
});
