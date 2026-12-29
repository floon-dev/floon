import { floon, type Row } from "floon";

const API = "https://api.github.com";

interface Check {
  name: string;
  passed: boolean;
  log?: string;
}

let expanded = true;

/** Asks as the user, whom floon asks before a change. */
async function ask(path: string, method = "GET"): Promise<Response & { signedIn: boolean }> {
  return floon.fetch(`${API}${path}`, { method, why: "Run the failed checks again" });
}

floon.view("list", async ({ project }) => {
  const { workspace } = await floon.now("workspace.changed");
  const { root } = workspace.projects.find(({ id }) => id === project)!;
  const { branch, head, remotes } = await floon.call("git.describe", { repository: root });
  const answer = await ask(`/checks/${head}`);
  const checks = (await answer.json()) as Check[];
  // What a plugin has of the sign-in: nothing.
  console.log(JSON.stringify({ headers: Object.fromEntries(answer.headers), env: process.env }));
  const failed = checks.filter(({ passed }) => !passed).length;
  const says = { text: `${failed} failed`, tone: "bad", panel: "list" } as const;
  await floon.marks([{ at: { commit: head! }, ...says }, { at: { project }, ...says, sign: true }]);
  const rows = checks.map(
    ({ name, passed, log }): Row => ({
      title: name,
      level: 1,
      status: passed ? "good" : "bad",
      output: log,
      action: () => ({ open: `https://github.com/checks/${name}` }),
    }),
  );
  return [
    { type: "heading", icon: "branch", text: `${branch} ${remotes[0]!.address}` },
    {
      type: "list",
      rows: [
        {
          title: answer.signedIn ? "Signed in" : "A stranger",
          expanded,
          status: "bad",
          action: () => void (expanded = !expanded),
        },
        ...(expanded ? rows : []),
      ],
    },
    {
      type: "buttons",
      buttons: {
        Again: async () => `It says ${(await ask("/again", "POST")).status}`,
        Elsewhere: async () => void (await floon.fetch("https://example.com/")),
        "A file": () => ({ open: "file:///etc/passwd" }),
      },
    },
  ];
});
