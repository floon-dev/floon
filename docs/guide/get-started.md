# Get started

floon runs inside the terminal you already use, on Linux and macOS. You need no
account, and nothing to set up first.

## Install

```sh
curl -fsSL https://floon.dev/install | bash
```

This puts floon into `~/.local/bin`, without `sudo`. From then on, floon keeps
itself up to date.

## Open a project

Go to a folder you work in and start floon:

```sh
cd ~/shop
floon
```

The folder becomes your first project. Add others in the **Projects** panel: each
keeps its own tabs, and you switch between them with a click.

## Start an agent

Press <kbd>Alt+N</kbd> and choose an agent. floon lists those it finds on your
computer, and the sessions you can continue.

![The list for a new tab: a terminal, the agents, and the saved sessions](../../website/img/sessions.webp)

You can also start an agent by its command in any terminal, as you always did.
floon notices.

> [!NOTE]
> floon works with Claude Code, Codex, OpenCode 2 or later and Antigravity. Install
> your agent and sign in to it as usual; floon does not bring it along.

## Find your way around

Everything takes the mouse, and a right click shows what else you can do. For what
you do all day there are [shortcuts](shortcuts.md).

You can quit at any time with <kbd>Ctrl+Q</kbd>. Your projects, tabs and agents'
sessions are there again when you come back.

## Uninstall

These commands remove what floon added to your computer, then floon itself:

```sh
floon service remove    # only if you run it in the background
floon launcher remove
floon font remove
rm ~/.local/bin/floon
```

Your projects are your own folders. They stay as they are.
