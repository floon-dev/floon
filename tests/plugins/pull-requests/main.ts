import { floon, type Block, type PluginMark, type PluginTone, type ProjectId, type Shown } from "floon";

const API = "https://api.github.com";
const PAGE = 20;
const EVERY = 60_000;

interface Pull {
  number: number;
  title: string;
  draft: boolean;
  user: { login: string };
  head: { sha: string };
}
interface Check {
  name: string;
  status: "queued" | "in_progress" | "completed";
  conclusion: string | null;
}
interface Known {
  pulls: Pull[];
  checks: Map<string, Check[]>;
  pages: number;
  more: boolean;
  at: number;
}

/** The repository of each project, as the user named it. */
const file = Bun.file(`${floon.data}/repositories.json`);
const repositories: Record<ProjectId, string> = (await file.exists()) ? await file.json() : {};
const known = new Map<ProjectId, Known>();
const open = new Set<number>();

async function github<T>(path: string, options: RequestInit = {}): Promise<T> {
  const { token } = await floon.settings<{ token?: string }>();
  const headers = { Accept: "application/vnd.github+json", ...(token && { Authorization: `Bearer ${token}` }) };
  const answer = await fetch(`${API}/repos/${path}`, { ...options, headers }).catch(() => {
    throw new Error("GitHub cannot be reached");
  });
  if (answer.headers.get("x-ratelimit-remaining") === "0" && !answer.ok) {
    throw new Error("GitHub's limit is reached: a token in the settings raises it");
  }
  if (!answer.ok) throw new Error(((await answer.json()) as { message?: string }).message ?? `GitHub says ${answer.status}`);
  return (await answer.json()) as T;
}

async function load(project: ProjectId, pages: number): Promise<Known> {
  const repository = repositories[project];
  const lists = Array.from({ length: pages }, (_, page) =>
    github<Pull[]>(`${repository}/pulls?per_page=${PAGE}&page=${page + 1}`),
  );
  const pulls = (await Promise.all(lists)).flat();
  const checks = new Map<string, Check[]>();
  await Promise.all(
    pulls.map(async ({ head: { sha } }) => {
      const { check_runs } = await github<{ check_runs: Check[] }>(`${repository}/commits/${sha}/check-runs`);
      checks.set(sha, check_runs);
    }),
  );
  const loaded = { pulls, checks, pages, more: pulls.length === pages * PAGE, at: Date.now() };
  known.set(project, loaded);
  await mark();
  return loaded;
}

function toneOf(checks: Check[]): PluginTone {
  if (checks.some(({ conclusion }) => conclusion === "failure")) return "bad";
  if (checks.some(({ status }) => status !== "completed")) return "busy";
  return checks.length > 0 ? "good" : "quiet";
}

async function mark(): Promise<void> {
  const marks: PluginMark[] = [];
  for (const [project, { pulls, checks }] of known) {
    const failed = pulls.filter(({ head }) => toneOf(checks.get(head.sha) ?? []) === "bad").length;
    if (failed > 0) marks.push({ at: { project }, text: `${failed} failed`, tone: "bad" });
  }
  const all = [...known.values()].reduce((sum, { pulls }) => sum + pulls.length, 0);
  if (all > 0) marks.push({ text: `${all} pulls`, tone: "quiet" });
  await floon.marks(marks);
}

async function choose(project: ProjectId): Promise<void> {
  const chosen = await floon.ask<{ repository?: string }>({
    title: "Which repository?",
    text: "On GitHub, as owner/name.",
    fields: [{ id: "repository", title: "Repository", value: repositories[project] }],
    confirm: "Show",
  });
  if (!chosen?.repository) return;
  repositories[project] = chosen.repository;
  known.delete(project);
  await Bun.write(file, JSON.stringify(repositories));
}

async function merge(project: ProjectId, { number, title }: Pull): Promise<string | void> {
  if (!(await floon.ask({ title: `Merge #${number}?`, text: title, confirm: "Merge" }))) return;
  await github(`${repositories[project]}/pulls/${number}/merge`, { method: "PUT" });
  known.delete(project);
  return `#${number} is merged`;
}

/** The checks of a pull request that is unfolded. */
function details({ number }: Pull, checks: Check[]): Shown {
  const done = checks.filter(({ status }) => status === "completed").length;
  return [
    { type: "heading", text: `Checks of #${number}` },
    done < checks.length && { type: "progress", title: "Checks", done: done / checks.length },
    {
      type: "table",
      columns: ["Check", "Result", { title: "#", number: true }],
      rows: checks.map(({ name, status, conclusion }, index) => ({ cells: [name, conclusion ?? status, index + 1] })),
    },
  ];
}

floon.view("list", async ({ project }) => {
  if (!repositories[project]) {
    return ["Shows the pull requests of a repository on GitHub.", { type: "buttons", buttons: { "Choose one": () => choose(project) } }];
  }
  const now = known.get(project);
  const { pulls, checks, pages, more } = now && Date.now() - now.at < EVERY ? now : await load(project, now?.pages ?? 1);
  const list: Block = {
    type: "list",
    empty: "No pull requests are open",
    rows: pulls.map((pull) => ({
      title: pull.title,
      detail: `#${pull.number} ${pull.user.login}`,
      status: pull.draft ? "quiet" : toneOf(checks.get(pull.head.sha) ?? []),
      action: () => void (open.delete(pull.number) || open.add(pull.number)),
      actions: { "Merge…": () => merge(project, pull) },
    })),
  };
  return [
    { type: "heading", text: repositories[project] },
    list,
    pulls.filter(({ number }) => open.has(number)).map((pull) => details(pull, checks.get(pull.head.sha) ?? [])),
    {
      type: "buttons",
      buttons: {
        ...(more && { "Show more": async () => void (await load(project, pages + 1)) }),
        Refresh: () => void known.delete(project),
        "Other repository": () => choose(project),
      },
    },
  ];
});

setInterval(() => floon.refresh("list"), EVERY);
