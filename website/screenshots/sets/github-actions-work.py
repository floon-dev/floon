#!/usr/bin/env python3
"""What GitHub Actions says of the invented shop: a copy of the plugin on the
stage whose requests are answered from here. GitHub is never asked. The shop's
last commit is made and pushed first, as its checks are what the picture shows."""
import json, os, re, shutil, subprocess
from pathlib import Path

STAGE = Path(os.environ["SHOTS_STAGE"]); HOME = STAGE / "home"; SHOP = HOME / "shop"
ENV = {"HOME": str(HOME), "PATH": os.environ["PATH"], "LANG": "C.UTF-8", "TZ": os.environ.get("TZ", "")}


def git(*args):
    return subprocess.run(["git", "-C", SHOP, *args], check=True, env=ENV, capture_output=True, text=True).stdout.strip()


git("add", "-A"); git("commit", "-qm", "Discounts come off before tax"); git("push", "-q")
sha = {line.split(" ", 1)[1]: line.split(" ", 1)[0] for line in git("log", "--all", "--format=%H %s").splitlines()}
BRANCH = "feature/discount-codes"
MINUTE, HOUR, DAY = 60, 3600, 86400
runs, jobs = [], {}


def run(name, title, ago, took, how="success", branch=BRANCH, commit=None):
    """A run that began `ago` seconds ago; `took` None: it still runs."""
    number = 9000 - len(runs)
    runs.append({"id": number, "name": name, "workflow_id": {"Tests": 1, "Preview": 2, "Lint": 3}[name], "head_branch": branch,
                 "head_sha": commit or sha[title], "head_commit": {"message": title}, "event": "push", "run_attempt": 1,
                 "status": "completed" if took else "in_progress", "conclusion": how if took else None, "ago": ago, "took": took,
                 "html_url": f"https://github.com/acme/shop/actions/runs/{number}"})
    return number


def job(of, name, ago, took, steps, how="success"):
    number = of * 10 + len(jobs.setdefault(of, []))
    jobs[of].append({"id": number, "name": name, "runner_id": 1, "html_url": f"https://github.com/acme/shop/actions/runs/{of}/job/{number}",
                     "status": "completed" if took else "in_progress", "conclusion": how if took else None, "ago": ago, "took": took,
                     "steps": [{"number": n + 1, "name": step, "status": state, "conclusion": end, "ago": since, "took": lasted}
                               for n, (step, state, end, since, lasted) in enumerate(steps)]})


done = lambda name, ago, took, how="success": (name, "completed", how, ago, took)
last = "Discounts come off before tax"
tests = run("Tests", last, 4 * MINUTE + 10, 2 * MINUTE, "failure")
job(tests, "test (node 22)", 230, 26, [done("Run actions/checkout@v7", 229, 2), done("Run npm ci", 226, 13), done("Run npm test", 212, 8, "failure")], "failure")
job(tests, "test (node 24)", 230, 28, [done("Run actions/checkout@v7", 229, 2), done("Run npm ci", 226, 13), done("Run npm test", 212, 10)])
preview = run("Preview", last, 4 * MINUTE + 10, None)
job(preview, "preview", 80, None, [done("Run actions/checkout@v7", 79, 2), ("Run npm run build", "in_progress", None, 76, None), ("Run scripts/upload.sh", "queued", None, None, None)])
run("Lint", last, 4 * MINUTE + 10, 31)
for title, ago, how in (("Cart remembers its discount code", HOUR + 300, "success"), ("Discount codes: look one up, work out what it takes off", 2 * HOUR + 300, "success"),
                        ("Search the catalog by name", DAY + HOUR, "failure"), ("Checkout: place an order and start its payment", DAY + 5 * HOUR, "success"),
                        ("Shipping by weight", 2 * DAY + HOUR, "cancelled"), ("Cart totals with VAT, and the cart page", 2 * DAY + 4 * HOUR, "success")):
    run("Tests", title, ago, 95, how); run("Lint", title, ago, 30, "success" if how == "failure" else how)
run("Tests", "Release notes for December", 2 * HOUR + 900, 93, branch="main", commit="4c1f" * 10)
run("Tests", "Webhook: refuse a payload that is not signed", 5 * HOUR + 600, 97, branch="feature/payment-webhook")
run("Tests", "Shipping: the surcharge starts above 1 kg, not at it", DAY + 7 * HOUR, 88, "failure", branch="fix/heavy-parcels")

LOG = """##[group]Run npm test
npm test
##[endgroup]
✔ codes are found whatever their case (0.4249ms)
✖ the discount comes off before tax (1.2071ms)
✖ failing tests:

test at test/discounts.test.ts:11:1
✖ the discount comes off before tax (1.2071ms)
  AssertionError [ERR_ASSERTION]: Expected values to be strictly equal:

  4142 !== 4070

      at TestContext.<anonymous> (file:///home/runner/work/shop/shop/test/discounts.test.ts:14:10)
      at Test.runInAsyncScope (node:async_hooks:214:14)
##[error]Process completed with exit code 1.
"""

ANSWERS = """
// On the stage: GitHub's answers, invented. Times count from when it starts.
const SAID = %s;
const BEGAN = Date.now();
const time = (ago: number | null) => (ago === null ? null : new Date(BEGAN - ago * 1000).toISOString());
const timed = ({ ago, took, steps, ...rest }: any): any => {
  const from = time(ago), to = took === null ? null : time(ago - took);
  return { ...rest, created_at: from, run_started_at: from, started_at: from, updated_at: to ?? time(0), completed_at: to, ...(steps && { steps: steps.map(timed) }) };
};
async function ask(path: string, _init: unknown = {}): Promise<Response> {
  const [, run] = /runs\\/(\\d+)\\/jobs/.exec(path) ?? [];
  if (path.endsWith("/logs")) return new Response(SAID.log);
  if (run) return Response.json({ jobs: (SAID.jobs[run] ?? []).map(timed) });
  const branch = new URLSearchParams(path.split("?")[1]).get("branch");
  return Response.json({ workflow_runs: SAID.runs.filter((one: any) => !branch || one.head_branch === branch).map(timed) });
}
"""
plugin = STAGE / "plugin"
shutil.rmtree(plugin, ignore_errors=True)
shutil.copytree(Path(os.environ["PLUGINS_AT"]) / "floon-plugin-github-actions", plugin, ignore=shutil.ignore_patterns(".git", "node_modules"))
source = (plugin / "github.ts").read_text()
begin = source.index("async function ask("); end = source.index("/** The latest runs, or undefined")
source = source[:begin] + (ANSWERS % json.dumps({"runs": runs, "jobs": jobs, "log": LOG})).strip() + "\n\n" + source[end:]
at = source.index("export function repositoryAt(")
source = source[:at] + 'export function repositoryAt(address: string): string | undefined {\n  if (/\\/shop\\.git$/.test(address)) return "acme/shop";\n' + source[at:].split("\n", 1)[1]
(plugin / "github.ts").write_text(source)
print("invented", len(runs), "runs")
