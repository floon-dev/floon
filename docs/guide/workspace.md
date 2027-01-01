# Projects, tabs and panels

A project is a folder you work in. It has its own tabs, its own split terminals
and its own panels, so each task stays where you left it.

## Projects

Have as many open as you like: their terminals and agents keep running while you
look at another one. Projects you don't need right now can be hidden, and removing
one from floon never touches its files.

## Tabs and splits

A tab holds a terminal, an agent or a session from before. Split it to see several
side by side, for example an agent next to your dev server.

| Press | To |
|---|---|
| <kbd>Alt+N</kbd> | open a tab |
| <kbd>Ctrl+Space</kbd> | go back to the tab before |
| <kbd>Alt+R</kbd> | split to the right |
| <kbd>Alt+D</kbd> | split downwards |
| <kbd>Alt+Arrows</kbd> | move to the next terminal that way |
| <kbd>Alt+W</kbd> | close a terminal |

## Panels

Your projects, files, Git changes and databases are panels, and
[plugins](https://floon.dev/plugins/) add more. Drag a panel by its name to where you
want it: to the other side, above or below another one, or into the same place as a
second tab.

![Three terminals in one tab, and the Git panel being dragged to another place](../../website/img/splits.webp)

Every project remembers its own arrangement.

Something is missing? Let your agent build it: the
[guide for plugins](https://github.com/floon-dev/floon/blob/main/docs/develop/plugins.md)
has all it needs.

## Databases

floon finds the databases your project names in its `.env`, and you can add others. They
are read only until you allow changes, and nothing is written before you submit it.

## Your own editor

floon opens files in an editor inside a tab. Say which one in the
[settings](settings.md):

```toml
[ui]
editor = "hx"
```

## What comes back

After a restart, floon opens your projects, tabs, splits and panels as they were,
and your agents' sessions continue. Other programs, such as a dev server, have to
be started again.

To keep everything running while floon's window is closed, run it
in the background:

```sh
floon service install
```
