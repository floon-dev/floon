#!/usr/bin/env python3
"""An invented month of work in the staged home, for Logbook's pictures: the
commits of three projects, and the sessions of Claude Code and Codex that led
to them. Nothing of it is anyone's."""
import json, os, random, re, shutil, sqlite3, subprocess, uuid
from datetime import datetime, timedelta, timezone
from pathlib import Path
random.seed(11)
HOME = Path(os.environ["SHOTS_STAGE"]) / "home"
NOW = datetime.now().astimezone().replace(second=0, microsecond=0)
ENV = {"HOME": str(HOME), "PATH": os.environ["PATH"], "LANG": "C.UTF-8", "GIT_CEILING_DIRECTORIES": str(HOME.parent)}
def git(repo, *args, at=None):
    env = dict(ENV)
    if at: env["GIT_AUTHOR_DATE"] = env["GIT_COMMITTER_DATE"] = at.isoformat()
    subprocess.run(["git", "-C", HOME / repo, *args], check=True, env=env, stdout=subprocess.DEVNULL)
iso = lambda at: at.astimezone(timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.") + f"{at.microsecond // 1000:03d}Z"
ms = lambda at: int(at.timestamp() * 1000)

OPUS, SONNET, GPT = "claude-opus-5-6", "claude-sonnet-5-6", "gpt-5.6-terra"
# project, branch, agent, id, title of the session, days ago -> minutes of work, what was committed
WORK = [
 ("shop","feature/discount-codes-at-checkout","claude",OPUS,"#214","Discount codes at checkout",{9:70,8:115,7:95,6:130,5:60},
  ["Discount codes: look one up, whatever its case","Take a code in the cart","Show what a code saves on each line","Refuse a code that has ended","Discounts come off before tax","Cart remembers its discount code","Say why a code does not count","Codes for free shipping","Limit a code to one per customer","Discount codes in the order mail"]),
 ("shop","feature/discount-codes-at-checkout","codex",GPT,"#214","Tests for discount codes",{7:40,5:45},
  ["Test codes with several products","Test codes at the tax limit","Discounts never go below zero"]),
 ("shop","feature/discount-codes-at-checkout","claude",SONNET,"#214","Discount codes: texts and help",{5:35,4:20},
  ["Help page on discount codes","Clearer errors for a wrong code"]),
 ("shop","feature/pay-by-invoice","claude",OPUS,"#221","Pay by invoice",{4:85,3:120,2:75,1:50,0:40},
  ["Pay by invoice: ask for the company","Check the tax number","Invoice as a PDF","Remind of an open invoice","Invoices in the order list","Mark an invoice as paid","Pay by invoice for known customers only"]),
 ("shop","feature/faster-product-search","claude",OPUS,"#198","Faster product search",{17:70,16:75,15:110,14:65,13:45},
  ["Search the catalog by name","Index products when they change","Search finds typos","Suggest while typing","Rank by what is in stock"]),
 ("shop","feature/heavy-parcels-by-freight","codex",GPT,"#207","Ship heavy parcels by freight",{12:60,11:85,10:50},
  ["Shipping by weight","Freight from 30 kg on","Say when freight arrives","Split an order by parcel"]),
 ("shop","feature/sign-in-with-a-passkey","claude",OPUS,"#187","Sign in with a passkey",{24:60,23:95,22:70,20:40},
  ["Add a passkey to an account","Sign in with a passkey","Several passkeys, each with a name","Fall back to a mail"]),
 ("shop","fix/rounding-of-tax","claude",SONNET,"#230","Round VAT once per order",{1:35},["Round VAT once per order","Test VAT on mixed rates"]),
 ("api","rate-limit-per-key","claude",OPUS,"CORE-58","Rate limit per API key",{19:75,18:90,17:55},
  ["Count requests per key","Answer 429 with when to come back","Limits per plan","Show the limit in the headers"]),
 ("api","webhooks-try-again","codex",GPT,"CORE-63","Webhooks try again when they fail",{6:55,5:40,3:65,2:30},
  ["Send webhooks from a queue","Try again, later each time","Sign every webhook","List what failed"]),
 ("api","import-of-old-orders","claude",OPUS,"CORE-49","Import orders from the old shop",{29:45,28:80,27:65,26:50,25:40},
  ["Read the old orders","Match customers by mail","Import in steps","Report what was left out"]),
 ("docs","search-in-the-handbook","claude",SONNET,"","Search in the handbook",{22:30,21:45,10:35,8:30},
  ["A search field on every page","Search headings first","Open search with a key"]),
 ("docs","main","claude",SONNET,"","Guide for new shops",{13:30,4:25,0:20},[]),
 ("shop","main","claude",OPUS,"","Why is the build so slow?",{14:40,3:25},[]),
 ("api","main","codex",GPT,"","Compare ways to cache stock",{9:35,24:30},[]),
 ("shop","main","claude",OPUS,"","Plan the spring release",{1:45,0:15},[]),
]
PROMPTS = ["Go on with the next step","Looks good. Now the tests","That misses the case with two products","Can you make this simpler?","Please say it shorter on the page","Why this way and not in the cart?","Run everything once more","Commit it","It still fails on my side, look again"]

for repo in ("shop", "api", "docs"):  # Only the files: the history is this one.
    shutil.rmtree(HOME / repo / ".git"); (HOME / repo / ".env").unlink(missing_ok=True)
for repo, remote in (("shop","git@github.com:acorn-goods/shop.git"),("api","git@github.com:acorn-goods/api.git"),("docs","git@github.com:acorn-goods/docs.git")):
    git(repo,"init","-q","-b","main"); git(repo,"remote","add","origin",remote)
    git(repo,"add","-A"); git(repo,"commit","-qm","Start",at=NOW - timedelta(days=45))
for repo in ("shop","api","docs"):
    for branch in {w[1] for w in WORK if w[0]==repo and w[1]!="main"}: git(repo,"branch",branch)

codex = []; commits = []
busy = {}
for project, branch, agent, model, no, title, days, messages in WORK:
    cwd, sid = HOME / project, str(uuid.UUID(int=random.getrandbits(128), version=4))
    lines = []; n = 0
    add = lambda at, kind, **more: lines.append((at, {"type": kind, "timestamp": iso(at), **more}))
    left = list(messages); share = sum(days.values()) / max(len(left), 1); due = share
    done = 0
    for ago in sorted(days, reverse=True):
        # Two agents in one project often work side by side.
        at = (NOW - timedelta(days=ago)).replace(hour=random.choice((8, 9, 9, 10, 13)), minute=random.randrange(3, 50))
        if ago == 0: at = NOW - timedelta(minutes=days[ago] * 1.7 + random.randrange(5, 20))
        today = 0
        while today < days[ago]:
            turn = min(random.randrange(4, 19), days[ago] - today + 2)
            text = title if not lines else random.choice(PROMPTS)
            began = at
            if agent == "claude": add(at, "user", cwd=str(cwd), sessionId=sid, gitBranch=branch, message={"role": "user", "content": text})
            else: add(at, "event_msg", payload={"type": "item_completed", "started_at_ms": ms(at), "completed_at_ms": ms(at), "item": {"type": "UserMessage", "content": [{"type": "text", "text": text}]}})
            end = at + timedelta(minutes=turn); sent = random.randrange(45_000, 140_000)
            step = at
            while (step := step + timedelta(seconds=random.randrange(14, 48))) < end:
                n += 1; sent += random.randrange(300, 2600); out = random.randrange(250, 1500); new = random.randrange(900, 5200)
                if agent == "claude":
                    add(step, "assistant", cwd=str(cwd), sessionId=sid, gitBranch=branch, message={"id": f"m{n}", "role": "assistant", "model": model,
                        "usage": {"input_tokens": 4, "output_tokens": out, "cache_read_input_tokens": sent, "cache_creation_input_tokens": new}, "content": [{"type": "text", "text": "…"}]})
                else:
                    use = {"input_tokens": sent + new, "cached_input_tokens": sent, "output_tokens": out, "total_tokens": sent + new + out}
                    add(step, "token_usage_record", payload={"model": model, "usage": use})
            done += turn; today += turn
            last_turn = ago == min(days) and today >= days[ago]
            while left and (done >= due or last_turn):
                due += share; message = left.pop(0); when = end - timedelta(seconds=40 + 25 * len(left) if last_turn else 40)
                command = f"git commit -m {json.dumps(message)}"
                if agent == "claude":
                    add(when - timedelta(seconds=4), "assistant", cwd=str(cwd), sessionId=sid, gitBranch=branch, message={"id": f"c{n}{len(left)}", "role": "assistant", "model": model, "content": [{"type": "tool_use", "id": f"t{len(left)}", "name": "Bash", "input": {"command": command}}]})
                    add(when + timedelta(seconds=4), "user", cwd=str(cwd), sessionId=sid, gitBranch=branch, message={"role": "user", "content": [{"type": "tool_result", "tool_use_id": f"t{len(left)}", "content": "ok"}]})
                else:
                    add(when + timedelta(seconds=4), "event_msg", payload={"type": "item_completed", "started_at_ms": ms(when - timedelta(seconds=4)), "completed_at_ms": ms(when + timedelta(seconds=4)), "item": {"type": "CommandExecution", "cwd": f"file://{cwd}", "command": ["bash", "-lc", command]}})
                commits.append((when, project, branch, f"{message} ({no})" if no.startswith("#") else f"{no} {message}".strip()))
            if agent == "claude": add(end, "system", subtype="turn_duration", cwd=str(cwd), sessionId=sid)
            else: add(end, "event_msg", payload={"type": "task_complete"})
            # A short look at the answer, or away for a while.
            at = end + timedelta(minutes=random.choice((2, 3, 3, 3.5, 4, 4, 4.5, 4.8, 4.8, 25)))
    lines.sort(key=lambda one: one[0]); lines = [(at, line) for at, line in lines if at <= NOW]
    last = lines[-1][0].timestamp()
    if agent == "claude":
        file = HOME / ".claude/projects" / re.sub("[^A-Za-z0-9]", "-", str(cwd)) / f"{sid}.jsonl"
        head = [{"type": "custom-title", "customTitle": title, "sessionId": sid}]
    else:
        first = lines[0][0]
        file = HOME / ".codex/sessions" / first.strftime("%Y/%m/%d") / f"rollout-{first:%Y-%m-%dT%H-%M-%S}-{sid}.jsonl"
        head = [{"type": "session_meta", "timestamp": iso(first), "payload": {"id": sid, "cwd": str(cwd), "git": {"branch": branch}}}, {"type": "turn_context", "timestamp": iso(first), "payload": {"model": model}}]
        codex.append((sid, str(cwd), title, title, title, branch, int(last), str(file), 0, None, "user"))
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_text("".join(json.dumps(line) + "\n" for line in [*head, *(line for _, line in lines)])); os.utime(file, (last, last))
db = sqlite3.connect(HOME / ".codex/state_5.sqlite")
db.executescript("""CREATE TABLE threads (id TEXT, cwd TEXT, name TEXT, title TEXT, first_user_message TEXT, git_branch TEXT, updated_at INTEGER, rollout_path TEXT, archived INTEGER, attached_thread_parent_id TEXT, thread_source TEXT);
CREATE TABLE thread_spawn_edges (parent_thread_id TEXT, child_thread_id TEXT);""")
db.executemany("INSERT INTO threads VALUES (?,?,?,?,?,?,?,?,?,?,?)", codex); db.commit()
for when, project, branch, message in sorted(commits):
    git(project, "checkout", "-q", branch)
    with open(HOME / project / "CHANGELOG.md", "a") as log: log.write("".join(f"- {message}\n" for _ in range(random.randrange(4, 40))))
    git(project, "commit", "-qam" if (HOME / project / "CHANGELOG.md").exists() and subprocess.run(["git","-C",HOME/project,"ls-files","--error-unmatch","CHANGELOG.md"],env=ENV,capture_output=True).returncode==0 else "-qm", message, at=when) if subprocess.run(["git","-C",HOME/project,"add","CHANGELOG.md"],env=ENV).returncode==0 else None
git("shop","checkout","-q","feature/pay-by-invoice"); git("api","checkout","-q","webhooks-try-again"); git("docs","checkout","-q","main")
print(len(WORK), "sessions", len(commits), "commits")
