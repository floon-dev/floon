# floon, tested as it is used

A real floon in a terminal of its own, driven by keys and clicks and read
off its screen. Each has folders, a relay and an SSH server of its own
under `target/e2e`: a floon in use on the computer is never touched.

| Command | What it does | Needs |
|---|---|---|
| `run.py [name…]` | Projects, tabs, splits, light and dark, files, git, a database, screenshots, sharing, devices | tmux, `floon-relay` |
| `databases.py` | MySQL, MariaDB, PostgreSQL and SQLite read and changed, and MySQL through SSH | Docker, `seed.sh up`, sshd |
| `agents.py [--background] [name…]` | Claude, Codex, OpenCode and Antigravity prompted, answered, interrupted and continued; or in a floon that systemd runs | the agents, signed in |
| `notifications.py` | A phone told what Claude asks once the user left the window, not before | Claude, signed in |
| `phone.py [--service] [name…]` | The app in the emulator: paired, prompts, answers, a web app, removed; or with floon running without a window | `emulator.sh up` |
| `service.py [name…]` | `floon serve`: its window closed, killed and opened again, projects and devices from the command line, and what it counts | `floon-relay`, `floon-stats` |
| `plugins.py [--agents] [name…]` | Plugins made, allowed, limited, changed, gone wrong and removed; or told what the four agents do | bubblewrap, PHP, the internet; the agents, signed in |
| `guide.py [name…]` | The guide on making plugins: each agent makes one from it alone, which is then used | bubblewrap, the internet; the agents, signed in |
| `background.py` | `floon service` with this user's systemd, under a name of its own: installed, killed, restarted, removed | systemd |
| `server.py` | `floon service` on a server, in a container: goes on after the logout, starts at boot | Docker, and a build no newer than Ubuntu 26.04's glibc |
| `mac-desktop.sh` | On a Mac: the icon font, the entry among the apps and in the Dock, floon in Apple's Terminal, notifications, with pictures | GitHub's Mac |
| `speed.py` | Startup, key to screen, heavy output, tabs, a large table, memory | nothing else running |

First `cargo build --release --workspace --bins --example over_socket`.
`FLOON_BIN` tests another binary, `FLOON_RELAY_BIN` another relay.

Everything is tested twice: as it is, and with
`FLOON_BIN=target/release/examples/over_socket`, which runs floon as two
processes, the terminal interface connected to the service's socket. Not
`service.py` and `plugins.py`: they run floon both ways themselves.

On a Mac, all of this that needs no one's sign-in runs on GitHub: the
workflow *Mac* (`.github/workflows/mac.yml`), started by hand before a
release, or by a push to the branch `mac-tests`. Its pictures are kept with
the run. `FLOON_TEST_DIR` is where the tests keep their folders: a short
path, as a socket's may have only 103 characters there.

Not `plugins.py` beside `run.py`: Linux allows a user 128 file watchers at
once, and together they need more. Plugins then miss changes of their files.

`agents.py`, `notifications.py`, `phone.py`, `guide.py` and
`plugins.py --agents` use the
user's own sign-ins and quota, with harmless prompts, and delete the
sessions they made, only those. A provider that does not answer fails its
agent: run that one again.

`speed.py --save NAME` keeps its results in `target/e2e/speed`, and
`--against NAME` shows them beside the new ones.
