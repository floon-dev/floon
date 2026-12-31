# {name}, a plugin for floon

floon runs the plugin from this folder, and starts it again when a file
changes. Read the guide before you change anything: `floon plugin docs`.
`floon plugin docs --reference` lists every event and method, and
`floon plugin docs <name>` prints what one is made of, types too.

- `floon plugin check` checks the manifest and the types. Run it after each
  change.
- `floon plugin log {id}` shows what the plugin prints, and what went wrong.
- `floon plugin list` shows whether it runs.
- `floon plugin run {id}` and `floon plugin show {id}` list its commands and
  views. With the name of one they run it, or print what it shows: see for
  yourself that it works.
- Give it a few commands that answer in a line what is asked most: agents use the
  plugin through them. See "For agents" in the guide.
- For GitHub and other hosts the user is signed in to with git, use
  `accounts` and `floon.fetch`; do not ask for a token.
- More in `rights`, `accounts`, `net`, `read` or `write` of `plugin.toml` only works once
  the user allowed it. Tell them to run `floon plugin allow {id}`; do not
  allow it yourself.
- To share it, see "Publishing it" in the guide. `floon plugin check` says what is
  missing; make its icon and pictures by the rules there, one of them from close by
  for phones. Before you publish, ask the user: it is public, and in their name.
