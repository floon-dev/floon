# floon, tested as it is used

A real floon in a terminal of its own, driven by keys and clicks and read
off its screen. Each has folders, a relay and an SSH server of its own
under `target/e2e`: a floon in use on the computer is never touched.

| Command | What it does | Needs |
|---|---|---|
| `run.py [name…]` | Projects, tabs, splits, files, git, a database, screenshots, sharing, devices | tmux, `floon-relay` |
| `databases.py` | MySQL, MariaDB, PostgreSQL and SQLite read and changed, and MySQL through SSH | Docker, `seed.sh up`, sshd |
| `agents.py [name…]` | Claude, Codex, OpenCode and Antigravity prompted, answered, interrupted and continued | the agents, signed in |
| `notifications.py` | A phone told what Claude asks once the user left the window, not before | Claude, signed in |
| `phone.py [name…]` | The app in the emulator: paired, prompts, answers, a web app, removed | `emulator.sh up` |
| `speed.py` | Startup, key to screen, heavy output, tabs, a large table, memory | nothing else running |

First `cargo build --release --workspace`. `FLOON_BIN` tests another
binary, `FLOON_RELAY_BIN` another relay.

`agents.py`, `notifications.py` and `phone.py` use the user's own sign-ins and quota, with
harmless prompts, and delete the sessions they made, only those. A
provider that does not answer fails its agent: run that one again.

`speed.py --save NAME` keeps its results in `target/e2e/speed`, and
`--against NAME` shows them beside the new ones.
