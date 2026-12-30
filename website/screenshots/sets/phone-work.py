#!/usr/bin/env python3
"""The phone's stage: the app shows whole paths, so the projects lie in
~/Code as they would, and floon uses a relay on this computer; then come
the agents' sessions."""
import os
import subprocess
from pathlib import Path

SHOTS = Path(__file__).resolve().parent.parent; HOME = Path(os.environ["SHOTS_STAGE"]) / "home"
(HOME / "Code").mkdir()
for name in ("shop", "api", "docs"):
    (HOME / name).rename(HOME / "Code" / name)
with open(HOME / ".config/floon/config.toml", "a") as config:
    config.write('\n[remote]\nrelay = "ws://127.0.0.1:8797"\n')
subprocess.run([SHOTS / "make-sessions.py"], check=True)
