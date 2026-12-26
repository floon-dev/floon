# {name}, a plugin for floon

floon runs the plugin from this folder, and starts it again when a file
changes. Read the guide before you change anything: `floon plugin docs`.
`floon plugin docs --reference` has every event and method.

- `floon plugin check` checks the manifest and the types. Run it after each
  change.
- `floon plugin log {id}` shows what the plugin prints, and what went wrong.
- `floon plugin list` shows whether it runs.
- More in `rights`, `net`, `read` or `write` of `plugin.toml` only works once
  the user allowed it. Tell them to run `floon plugin allow {id}`; do not
  allow it yourself.
