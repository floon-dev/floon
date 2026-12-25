"""A plugin, as small as it can be: a program of its own that speaks floon's
protocol in lines of JSON, and knows nothing else of floon. It may see the
workspace and the agents, tries more than that, and tells what came of it."""

import json
import sys

told = set()


def say(message):
    print(json.dumps(message), flush=True)


def hear():
    message = json.loads(sys.stdin.readline())
    [kind] = message
    if kind == "event":
        told.add(message["event"]["type"])
    else:
        told.add(kind)
    return kind, message[kind]


def ask(number, command):
    """What floon answers: none where it did as asked."""
    say({"request": {"id": number, "command": command}})
    say({"request": {"id": number + 1000, "command": {"type": "settle"}}})
    refused = None
    while True:
        kind, event = hear()
        if kind != "event":
            continue
        if event["type"] == "error" and event.get("request") == number:
            refused = event["code"]
        if event["type"] == "taken" and event["request"] == number + 1000:
            return refused


say({"hello": {"protocol": 2, "client": "plugin", "version": "1"}})
assert hear()[0] == "welcome"
kind, model = hear()
tab = model["workspace"]["projects"][0]["tabs"][0]
pane = tab["panes"][0]["id"]
say({"watch_screens": {"panes": [pane]}})

answers = {
    "rename": ask(1, {"type": "rename", "target": {"tab": tab["id"]}, "name": "By a plugin"}),
    "type": ask(2, {"type": "pane", "pane": pane, "input": {"paste": "echo hi"}}),
    "find": ask(3, {"type": "find_files", "roots": ["/"], "query": "x"}),
    "stop": ask(4, {"type": "shutdown"}),
}
print(json.dumps({"answers": answers, "told": sorted(told)}), file=sys.stderr)
