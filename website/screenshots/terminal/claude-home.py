"""Claude Code's own file in a staged home: it was started before, and trusts
the folders there. claude-home.py <home>"""
import json
import os
import sys

home = sys.argv[1]
names = ("shop", "api", "docs", "dotfiles")
folders = [os.path.join(home, *at, name) for at in ((), ("Code",)) for name in names]
with open(os.path.join(home, ".claude.json"), "w") as file:
    json.dump({
        "hasCompletedOnboarding": True, "lastOnboardingVersion": "2.1.355", "theme": "dark", "numStartups": 40,
        "autoUpdates": False, "bypassPermissionsModeAccepted": True, "hasSeenTasksHint": True,
        "customApiKeyResponses": {"approved": ["staged-key-for-pictures-only"[-20:]], "rejected": []},
        "projects": {folder: {"hasTrustDialogAccepted": True, "hasCompletedProjectOnboarding": True, "projectOnboardingSeenCount": 4} for folder in folders},
    }, file)
