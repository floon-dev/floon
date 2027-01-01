# Working with agents

Run as many agents as you like, in as many projects as you like. floon keeps an eye
on them, so you don't have to look through your tabs.

![The list of projects beside an agent's session](../../website/img/pitch-agents.webp)

## See who needs you

Every tab shows whether its agent is working, is done or waits for you. Those that
wait are marked **Needs you** and listed together, across all projects, so the next
one is always one click away.

## Get a notification

While you work in another window, your desktop tells you when an agent needs you or
has finished longer work. If you don't want that, turn it off in the
[settings](settings.md):

```toml
[ui]
notifications = false
```

## Continue a session

Press <kbd>Alt+N</kbd> to find the saved sessions of this project, from all your
agents and also from before you used floon. Type to search, then choose one.

After a restart of floon, the sessions that were open continue by themselves.

## Read a long answer

<kbd>Ctrl+Up</kbd> goes back to your last prompt, so you can read the answer from its
beginning. Press it again for the prompt before. On a Mac, it is
<kbd>Alt+Shift+Up</kbd>.

## Show it screenshots

Take one or more screenshots as you always do, then press <kbd>Alt+S</kbd> and click
those you want. Each is pasted into the terminal you are in.

If floon looks in the wrong folder, [set yours](settings.md#screenshots).

## Let it use your plugins

Your agents can use your [plugins](https://floon.dev/plugins/) too. Just ask, for
example: *"Read my note about the checkout and do what it says."*

To keep your plugins to yourself:

```sh
floon plugin guide --agents off
```
