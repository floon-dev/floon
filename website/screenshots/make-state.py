#!/usr/bin/env python3
"""Writes floon's saved workspace of the staged home: the projects, their
tabs and split terminals, with names and colors, as floon itself would
have saved them. Run it while floon is not running; floon then starts
with this layout, each terminal with a fresh shell.

    make-state.py
"""
import json
import os
import random

HERE = os.path.dirname(os.path.abspath(__file__))
HOME = os.path.join(HERE, "stage", "home")
STATE = os.path.join(HOME, ".local", "state", "floon", "state.json")

random.seed(7)


def new_id():
    return "01M93Y" + "".join(random.choice("0123456789ABCDEFGHJKMNPQRSTVWXYZ") for _ in range(20))


def pane(folder, name=None):
    made = {"id": new_id(), "cwd": os.path.join(HOME, folder)}
    if name:
        made["name"] = name
    return made


def split(axis, ratio, first, second):
    return {"split": {"axis": axis, "ratio": ratio, "first": first, "second": second}}


def leaf(made):
    return {"pane": made["id"]}


def tab(name, layout, panes):
    return {"id": new_id(), "name": name, "layout": layout, "panes": panes}


def single(name, folder, pane_name=None):
    only = pane(folder, pane_name)
    return tab(name, leaf(only), [only])


def project(name, color, tabs):
    return {"id": new_id(), "name": name, "root": os.path.join(HOME, name), "color": color, "tabs": tabs}


# shop, first tab: an agent on the left, the dev server and the tests on
# the right, one above the other.
agent, server, tests = pane("shop"), pane("shop", "dev server"), pane("shop", "tests")
discounts = tab(
    "discount codes",
    split("horizontal", 0.58, leaf(agent), split("vertical", 0.5, leaf(server), leaf(tests))),
    [agent, server, tests],
)

projects = [
    project("shop", "orange", [discounts, single("checkout", "shop"), single("shell", "shop")]),
    project("api", "sky", [single("rate limit", "api"), single("server", "api", "api server")]),
    project("docs", "emerald", [single("handbook", "docs")]),
    project("dotfiles", "violet", [single("dotfiles", "dotfiles")]),
]

state = {
    "version": 2,
    "workspace": {"projects": projects},
    "view": {
        "active_project": projects[0]["id"],
        "active_tabs": {},
        "focused": {},
        "collapsed": [projects[3]["id"]],
        "panels": [
            {"kind": "projects", "side": "left", "size": 31, "visible": True},
            {"kind": "tools", "side": "right", "size": 33, "visible": True},
        ],
        "tool": "files",
        "folders": {},
    },
}
os.makedirs(os.path.dirname(STATE), exist_ok=True)
with open(STATE, "w") as file:
    json.dump(state, file, indent=1)
print("wrote", STATE)
