# Privacy and problems

## Your data stays with you

floon has no account. Your projects, prompts and files stay on your computer; only your
agent sends its provider what it needs, as it does without floon.

These are the connections floon makes itself:

| To | What for |
|---|---|
| GitHub | New versions of floon, and the list of plugins |
| models.dev | The prices of the models, to show what a session costs. Nothing about you is sent |
| relay.floon.dev | Only with a phone, a shared session or another computer: passes messages on between them |
| stats.floon.dev | Installs and opens, [counted anonymously](https://floon.dev/privacy). `floon stats` shows what is sent, `floon stats off` ends it |
| Your git remote | Only if you sync sessions: keeps them, encrypted |

What goes through the relay is encrypted end to end, notifications too. The relay sees
which devices connect, when, from which address and how much they send. It can't read
any of it.

Plugins can have connections of their own. floon shows what a plugin may do before you
add it.

To look for new versions only when you want to, with `floon update`:

```toml
[updates]
check = false
```

## An icon is missing or looks odd

Install the icon font, then reopen your terminal:

```sh
floon font install
```

Or do without it:

```toml
[ui]
icons = "unicode"
```

## An agent is not in the list

floon finds the agents your shell finds. Open a new terminal and start the agent by its
command. If that works, restart floon. If not, the agent's own installation is not
finished.

## A shortcut does nothing

Your terminal or your desktop probably uses it already. Give it another key in the
[settings](settings.md#keys).

## Text can't be selected

Some programs use the mouse themselves. Hold <kbd>Shift</kbd> while you drag.

## The phone shows your computer as offline

The computer has to be on and online, with floon running. It keeps running without its
window if you [run it in the background](anywhere.md).

## Something else

[Tell us on GitHub](https://github.com/floon-dev/floon/issues). It helps to know your
version, from `floon --version`, and what the log says. It is in this folder:

| | |
|---|---|
| Linux | `~/.local/state/floon/logs` |
| macOS | `~/Library/Application Support/floon/logs` |

Look through the log before you post it: it can name your folders.
