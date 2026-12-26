"""A plugin, as small as it can be: a program of its own that speaks floon's
protocol, JSON-RPC 2.0 in lines, and knows nothing else of floon. It may see
the workspace and the agents, tries more than that, and tells what came of
it."""

import itertools
import json
import sys

ids = itertools.count()
events = {}


class Refused(Exception):
    pass


def call(method, **params):
    """Calls a method; the events floon tells before it answers are kept."""
    request = next(ids)
    print(json.dumps({"jsonrpc": "2.0", "id": request, "method": method, "params": params}), flush=True)
    while True:
        message = json.loads(sys.stdin.readline())
        if "method" in message:
            events[message["method"]] = message["params"]
        elif message["id"] == request:
            if "error" in message:
                raise Refused(message["error"]["data"]["kind"])
            return message["result"]


def attempt(method, **params):
    try:
        return call(method, **params)
    except Refused as refused:
        return str(refused)


floon = call("initialize", protocol=3, client={"name": "plugin", "version": "1"})
wanted = ["workspace.changed", "workspace.overview", "agent.sessions", "git.busy", "device.changed"]
may = call("events.subscribe", events=wanted)["events"]
project = events["workspace.changed"]["workspace"]["projects"][0]
tab = project["tabs"][0]
pane = tab["panes"][0]["id"]

answers = {
    "rename": attempt("workspace.rename", target={"tab": tab["id"]}, name="By a plugin"),
    "watch": attempt("terminal.watch", panes=[pane]),
    "type": attempt("terminal.input", pane=pane, input={"paste": "echo hi"}),
    "find": attempt("files.find", roots=["/"], query="x"),
    "stop": attempt("floon.stop"),
}
opened = call("tab.create", project=project["id"])
report = {"rights": floon["rights"], "may": may, "answers": answers, "opened": opened, "told": sorted(events)}
print(json.dumps(report), file=sys.stderr)
