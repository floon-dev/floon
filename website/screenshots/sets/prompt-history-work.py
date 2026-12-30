#!/usr/bin/env python3
"""Three invented days in a made-up shop: one Claude Code session, which
the real Claude Code opens. Nothing of it is anyone's."""
import json, os, re, shutil, subprocess, uuid
from datetime import datetime, timedelta, timezone
from pathlib import Path
HOME = Path(os.environ["SHOTS_STAGE"]) / "home"; SHOP = HOME / "shop"
SID = "5b0f3c1e-7a52-4c1b-9d6e-0a4d1f2e8c77"
ENV = {"HOME": str(HOME), "PATH": os.environ["PATH"], "LANG": "C.UTF-8", "GIT_CEILING_DIRECTORIES": str(HOME.parent)}
iso = lambda at: at.astimezone(timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.") + f"{at.microsecond // 1000:03d}Z"
def git(*args, at=None):
    env = dict(ENV)
    if at: env["GIT_AUTHOR_DATE"] = env["GIT_COMMITTER_DATE"] = at.isoformat()
    return subprocess.run(["git", "-C", SHOP, *args], check=True, env=env, capture_output=True, text=True).stdout
# When, prompt, minutes, requests, files changed, commit, answer
DAY = []
SAID = [
 (2, 9, 12, "Read the project and tell me how the shop is built", 3, 9, None), (2, 9, 31, "Which parts have no tests yet? List them, the most important first", 2, 7, None),
 (2, 9, 48, "Write tests for the cart, begin with the total", 9, 22, "Tests for the cart's total"), (2, 10, 15, "continue", 6, 14, None), (2, 10, 40, "yes", 2, 5, "Tests for discount codes"),
 (2, 11, 5, "The build takes 40 seconds, can we make that faster? Look at the bundler first", 11, 31, "Build in 12 seconds"), (2, 14, 2, "Why is the product page slow on phones?", 4, 12, None),
 (2, 14, 20, "[Image #1] this gap below the pictures should not be there", 3, 8, "No gap below product pictures"), (2, 14, 41, "good, commit", 1, 3, "Pictures load when they are seen"),
 (2, 15, 10, "Load the pictures of a product only once somebody scrolls to them", 7, 18, None), (2, 16, 22, "what about older browsers?", 1, 3, None), (2, 16, 30, "Then leave them out, nobody orders with those", 2, 6, "Older browsers are told to update"),
 (1, 9, 5, "Good morning. Where did we stop yesterday?", 1, 3, None), (1, 9, 14, "The order mail shows the wrong delivery date when it is sent after 16:00", 6, 17, "Delivery date counts from the next day after 16:00"),
 (1, 9, 40, "yes", 1, 3, None), (1, 10, 2, "Plan the one-page checkout with me. Ask me what you need to know before you start", 5, 14, None), (1, 10, 26, "Address and shipping first, payment stays as it is for now", 34, 96, "Address and shipping on one page"),
 (1, 11, 30, "continue", 12, 31, None), (1, 13, 15, "On a phone the button is below the keyboard", 4, 11, "Order button stays above the keyboard"), (1, 13, 40, "yes", 2, 5, "Checkout remembers the address"),
 (1, 14, 8, "Can we show the total while they type the address? Shipping depends on the country", 8, 21, "Total changes with the country"), (1, 15, 0, "What would you test before we go live?", 1, 4, None), (1, 15, 12, "Do all of them", 22, 61, "Tests for the one-page checkout"),
 (1, 18, 45, "The tests fail on CI but not here, find out why", 9, 26, "Tests use the shop's time zone"), (1, 19, 10, "thanks", 1, 1, None),
 (0, 8, 40, "How does the checkout work today? A short overview, please", 2, 5, None), (0, 9, 2, "Make payment part of the page too, now that the rest works", 26, 74, "Checkout on one page"),
 (0, 9, 45, "The discount code should still be there when I reload", 4, 13, "Cart remembers its discount code"), (0, 10, 3, "Round VAT once per order, not per line", 3, 10, "Round VAT once per order"),
 (0, 10, 21, "Why does the export break with umlauts?", 2, 6, None), (0, 10, 26, "Fix it as you suggest, and add a test", 3, 9, "Exports open with umlauts in Excel"), (0, 10, 38, "commit", 1, 3, "Notes for the release"),
 (0, 10, 50, "What else should we test before Friday?", 1, 4, None)]
for ago, hour, minute, prompt, minutes, requests, commit in SAID:
    files = ["src/cart/total.ts", "test/total.test.ts"] if commit else []
    DAY.append(((ago, hour, minute), prompt, minutes, max(requests, 6 if commit else 2), files, commit, "Done.\n\n## What changed\n\nOnly what you asked for.\n\n## What to try\n\nOrder something." if minutes > 2 else "Here is what I found."))
TODAY = [
 ((13, 12), "How does the checkout work today? A short overview, please", 2, 5, [], None, """The checkout has three pages, and each loads the cart again.

## The three pages

1. **Address:** saved as soon as it is complete
2. **Shipping:** priced by weight and country
3. **Payment:** sends the order, and waits for the bank

## Where prices are worked out

All in `src/cart/total.ts`. The pages only show what it returns, so the total is the same everywhere.

## What takes long

Each page asks for the cart, the rates and the customer again. That is about a second, three times."""),
 ((13, 20), "Make the checkout one page instead of three", 16, 58, ["src/checkout/page.ts", "src/checkout/address.ts", "src/checkout/shipping.ts", "src/checkout/payment.ts", "src/checkout/checkout.css", "test/checkout.test.ts"], "Checkout on one page", """The checkout is one page now, with the total beside it.

## What changed

- Address, shipping and payment are sections of one page
- The cart is loaded once
- The old addresses lead to the new page

## What to try

Order something with a second address: that part changed most."""),
 ((13, 47), "The discount code should still be there when I reload", 4, 13, ["src/cart/discount.ts", "test/discount.test.ts"], "Cart remembers its discount code", """The cart keeps its code now, also after a reload. A code that has ended is taken out, and the page says so."""),
 ((14, 3), "Round VAT once per order, not per line", 3, 10, ["src/cart/total.ts", "test/total.test.ts"], "Round VAT once per order", """VAT is rounded once, at the end. For the order in your example that is 39.90 instead of 39.92."""),
 ((14, 21), "Why does the export break with umlauts?", 2, 6, [], None, """The file is right, but Excel reads it wrong: it takes it for an old Windows file and shows `MÃ¼ller` instead of `Müller`.

## What happens

`src/orders/export.ts` writes UTF-8, as it should. Nothing in the file says so, and Excel then guesses from the settings of the computer.

| Opened in | Shows |
|---|---|
| Excel, German Windows | `MÃ¼ller` |
| Excel, macOS | `M√ºller` |
| LibreOffice | asks first, then `Müller` |

## Why only some orders

Names in plain ASCII look the same in both. Of last week's 412 orders, 37 have an umlaut in the name or the street.

## How to fix it

Begin the file with a byte order mark. Excel then knows it is UTF-8, and everything else skips it:

```ts
const BOM = "\\uFEFF";
return BOM + rows.map(toLine).join("\\r\\n");
```

The import of the warehouse reads the same file. It skips the mark too, I checked `src/orders/import.ts`."""),
 ((14, 26), "Fix it as you suggest, and add a test", 3, 9, ["src/orders/export.ts", "test/export.test.ts"], "Exports open with umlauts in Excel", """The export begins with the mark now. The new test writes an order for `Jörg Müller` and reads it back."""),
 ((14, 38), "What else should we test before Friday?", 1, 4, [], None, """Three things have no test yet, the most important first.

## Orders with two addresses

The one-page checkout changed how they are saved.

## A payment that is refused

The order has to stay in the cart.

## Free shipping with a discount code

Both change the total, in an order that matters."""),
]

DAY = [one for one in DAY if one[0][0]] + [((0, *at), *rest) for at, *rest in TODAY]
shutil.rmtree(SHOP / ".git"); (SHOP / ".env").unlink(missing_ok=True)
today = datetime.now().astimezone().replace(second=0, microsecond=0)
if today.hour < 15: today -= timedelta(days=1)
git("init", "-q", "-b", "main"); git("add", "-A"); git("commit", "-qm", "Start", at=today - timedelta(days=19))
lines, parent = [], None
def add(at, kind, **more):
    global parent
    me = str(uuid.uuid4())
    lines.append({"parentUuid": parent, "isSidechain": False, "type": kind, "uuid": me, "timestamp": iso(at), "userType": "external", "entrypoint": "cli",
                  "cwd": str(SHOP), "sessionId": SID, "version": "2.1.355", "gitBranch": "main", **more})
    parent = me
sent = 31_000; n = 0
for (ago, hour, minute), prompt, minutes, requests, files, commit, answer in DAY:
    at = today.replace(hour=hour, minute=minute) - timedelta(days=ago)
    add(at, "user", promptId=str(uuid.uuid4()), message={"role": "user", "content": prompt}, origin={"kind": "human"}, promptSource="typed")
    end = at + timedelta(minutes=minutes); step = (end - at) / (requests + 1)
    def say(when, content, stop):
        global n, sent
        n += 1; sent += 95
        add(when, "assistant", message={"id": f"msg_{n:04}", "type": "message", "role": "assistant", "model": "claude-opus-5-6", "content": content, "stop_reason": stop, "stop_sequence": None,
            "usage": {"input_tokens": 3, "output_tokens": 420 + 37 * (n % 9), "cache_read_input_tokens": sent, "cache_creation_input_tokens": 1900}})
    def use(when, name, given, result):
        ident = f"toolu_{n:04}"
        say(when, [{"type": "tool_use", "id": ident, "name": name, "input": given}], "tool_use")
        add(when + timedelta(seconds=1), "user", message={"role": "user", "content": [{"type": "tool_result", "tool_use_id": ident, "content": result}]})
    changes = len(files); reads = requests - changes - bool(commit) - 1
    for i in range(1, requests):
        when = at + step * i
        if i <= reads: use(when, "Read", {"file_path": str(SHOP / ("src/cart/total.ts" if i % 2 else "src/checkout/page.ts"))}, "1\t…")
        elif i <= reads + changes:
            file = SHOP / files[i - reads - 1]; file.parent.mkdir(parents=True, exist_ok=True)
            with open(file, "a") as out: out.write(f"// {prompt}\n")
            use(when, "Edit", {"file_path": str(file), "old_string": "a", "new_string": "b"}, "The file has been updated.")
        else:
            git("add", "-A"); git("commit", "-qm", commit, at=when)
            use(when - timedelta(seconds=1), "Bash", {"command": f"git commit -am '{commit}'"}, f"[main {git('rev-parse', '--short', 'HEAD').strip()}] {commit}")
    say(end, [{"type": "text", "text": answer}], "end_turn")
    add(end, "system", subtype="turn_duration", durationMs=minutes * 60_000, isMeta=False)
folder = HOME / ".claude/projects" / re.sub("[^A-Za-z0-9]", "-", str(SHOP)); folder.mkdir(parents=True, exist_ok=True)
lines.append({"type": "custom-title", "customTitle": "One-page checkout", "sessionId": SID})
(folder / f"{SID}.jsonl").write_text("".join(json.dumps(line) + "\n" for line in lines))
os.utime(folder / f"{SID}.jsonl", (end.timestamp(), end.timestamp()))
print(folder, len(lines))
