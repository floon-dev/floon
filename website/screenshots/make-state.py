#!/usr/bin/env python3
"""Writes floon's saved workspace of a staged home: the projects, their
tabs and split terminals, their names and colors, and which panels stand
beside them, as floon itself would have saved them. Run it while the
staged floon is not running; it then starts with this layout, each
terminal with a fresh shell.

    SET=logbook ./make-state.py     (through a set's take.sh, usually)
"""
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
STAGE = os.environ["SHOTS_STAGE"]
SET = os.environ.get("SET", "website")
HOME = os.path.join(STAGE, "home")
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
    return {"split": {"axis": axis, "ratio": ratio, "first": leaf(first), "second": leaf(second)}}


def leaf(made):
    return {"pane": made["id"]} if "id" in made else made


def tab(name, layout, panes):
    return {"id": new_id(), "name": name, "layout": layout, "panes": panes}


def single(name, folder, pane_name=None):
    only = pane(folder, pane_name)
    return tab(name, leaf(only), [only])


def stacked(name, folder, ratio, upper=None, lower=None):
    """Two terminals, one above the other."""
    first, second = pane(folder, upper), pane(folder, lower)
    return tab(name, split("vertical", ratio, first, second), [first, second])


def project(name, color, tabs):
    return {"id": new_id(), "name": name, "root": os.path.join(HOME, name), "color": color, "tabs": tabs}


def plugin(identity, view):
    return {"plugin": {"plugin": identity, "view": view}}


def area(*panels, shown=0, height=20):
    return {"tabs": list(panels), "shown": shown, "height": height}


# Which tabs each set has, and its sidebars: columns of the left one, of
# the right one (None: folded), and the areas on the right.
def shop(*tabs):
    return project("shop", "orange", list(tabs))


def layout():
    small = "small" in sys.argv  # two shells, for the narrower window
    if SET == "website" and "splits" in sys.argv:  # three terminals in a tab, beside three panels
        left, right, below = pane("shop"), pane("shop"), pane("shop")
        cart = tab("cart", split("vertical", 0.42, split("horizontal", 0.5, left, right), below), [left, right, below])
        return [shop(cart, single("checkout", "shop"), single("tests", "shop"))], None, 31, [area("files", height=8), area("database", height=8), area("git", height=10)]
    if SET == "website":
        return [
            shop(stacked("discount codes", "shop", 0.5 if small else 0.755, None, None if small else "dev server"), single("checkout", "shop"), single("shell", "shop")),
            project("api", "sky", [single("rate limit", "api"), single("server", "api")]),
            project("docs", "emerald", [single("handbook", "docs")]),
            project("dotfiles", "violet", [single("dotfiles", "dotfiles")]),
        ], 31, 38, [area("files", "git", "database")]
    if SET == "github-actions":
        return [
            shop(stacked("discount codes", "shop", 0.63, "tests", "dev server"), single("checkout", "shop"), single("shell", "shop")),
            project("api", "sky", [single("rate limit", "api"), single("server", "api")]),
            project("docs", "emerald", [single("handbook", "docs")]),
        ], 32, 48, [area("files", "git", plugin("github-actions", "runs"), shown=2)]
    if SET == "logbook":
        return [
            shop(single("invoices", "shop"), single("discount codes", "shop"), single("shell", "shop")),
            project("api", "sky", [single("webhooks", "api"), single("server", "api")]),
            project("docs", "emerald", [single("handbook", "docs")]),
        ], 33, None, [area("files")]
    if SET == "prompt-history":
        return [
            shop(single("checkout", "shop"), single("server", "shop")),
            project("api", "sky", [single("webhooks", "api")]),
            project("docs", "emerald", [single("handbook", "docs")]),
        ], 28, 48, [area("files", "git", plugin("prompt-history", "prompts"), shown=2)]
    if SET == "notes":
        return [
            shop(single("checkout", "shop"), single("server", "shop")),
            project("api", "sky", [single("webhooks", "api")]),
            project("docs", "emerald", [single("handbook", "docs")]),
        ], 28, 50, [area(plugin("notes", "notes"))]
    if SET == "high-floon":
        return [
            shop(single("discount codes", "shop"), single("cart tests", "shop")),
            project("api", "sky", [single("webhooks", "api")]),
            project("docs", "emerald", [single("handbook", "docs")]),
        ], 30, 38, [area("files")]
    if SET == "phone":
        return [
            shop(single("discount codes", "Code/shop"), single("checkout", "Code/shop"), single("cart total", "Code/shop")),
            project("api", "sky", [single("rate limit", "Code/api")]),
            project("docs", "emerald", [single("handbook", "Code/docs")]),
        ], 31, 38, [area("files")]
    sys.exit(f"no layout for {SET}")


def main():
    projects, left, right, areas = layout()
    if SET == "phone":  # The app shows whole paths: ~/Code/shop reads as it would.
        for one in projects:
            one["root"] = os.path.join(HOME, "Code", one["name"])
        # Its web app: the app then offers to open it, with a globe.
        projects[0]["preview"] = {"address": "http://localhost:3001", "enabled": True}
    arrangement = {
        "left": {"areas": [area("projects")], "open": left is not None},
        "right": {"areas": areas, "open": right is not None},
    }
    state = {
        "version": 2,
        "workspace": {"projects": projects},
        "view": {
            "active_project": projects[0]["id"],
            "active_tabs": {},
            "focused": {},
            "collapsed": [one["id"] for one in projects if one["name"] == "dotfiles"],
            "sidebars": {
                "left_width": left or 28,
                "right_width": right or 38,
                "by_project": {one["id"]: arrangement for one in projects},
                "last": arrangement,
            },
            # Unfolded in the files, from the start.
            "folders": {os.path.join(HOME, *path): True for path in (("shop", "src"), ("shop", "src", "cart"))} if SET == "website" else {},
        },
    }
    os.makedirs(os.path.dirname(STATE), exist_ok=True)
    with open(STATE, "w") as file:
        json.dump(state, file, indent=1)
    print("wrote", STATE)


main()
