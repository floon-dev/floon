# floon's documentation

What floon is and how to install it is in the [README](../README.md).

| Folder | What it answers | For |
|---|---|---|
| [`guide/`](guide/README.md) | How to use floon; the same as [floon.dev/docs](https://floon.dev/docs/) | Everyone who uses floon, and their agents |
| [`develop/`](develop) | How to build on floon and work on it | Plugins, interfaces; people and agents changing floon |
| [`design/`](design) | How a feature works, and why that way | Whoever changes it, or wants to check what floon does with their data |
| [`roadmap.md`](roadmap.md) | What is not built yet | Everyone |

## Develop

- [AGENTS.md](../AGENTS.md): the rules, commands and checks for changing
  floon, for people and agents
- [Architecture](develop/architecture.md): the crates, who may do what, how
  floon runs. Start here.
- [Plugins](develop/plugins.md): the guide to making one
- [Protocol](develop/protocol.md): the messages between floon and an
  interface
- [End-to-end tests](../tests/e2e/README.md): floon tested as it is used
- [The app](https://github.com/floon-dev/floon-mobile/blob/main/docs/development.md):
  in a repository of its own

## Design

- [Connection](design/connection.md): how phones and other computers reach
  floon: keys, pairing, encryption, the relay
- [Conversations](design/conversations.md): how floon reads agents, and what
  the app shows of them
- [Prompts in the terminal](design/prompts.md): how floon finds them among
  the answers of an agent, and goes to them
- [What agents did](design/work.md): when they worked, with which tokens, and
  what they committed
- [Web apps](design/web-apps.md): a project's web app, opened on the phone
- [Notifications](design/notifications.md): when the phone is told, and what
  the push service sees
- [Sharing](design/sharing.md): a live agent session with a colleague
- [Panels](design/panels.md): what stands in the sidebars, and how the user
  arranges it
- [Themes](design/themes.md): where floon's colours come from, and how to add
  a theme
- [Plugins](design/plugins.md): how floon runs and limits them, and why
- [Counting](design/stats.md): what floon counts of itself, and how it keeps
  that anonymous
- [Sync](design/sync.md): an agent session continued on another of your
  computers

## Writing here

- A page says how floon **is**, in the present. What is not built is in
  the [roadmap](roadmap.md) and nowhere else.
- Each fact has one place; other pages link to it.
- A list that code decides, such as rights or messages, is generated or
  tested, not kept by hand.
- Reasons stay with the design they explain. The order things were built
  in is git's to tell.
