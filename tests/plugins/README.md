# Test plugins

They prove floon's plugin system in `tests/e2e/plugins.py`, and are never
published. The guide for plugins is `docs/develop/plugins.md`.

| Plugin | What it shows |
|---|---|
| `notifier` | Events, a secret and one host: posts to a web address when an agent needs you |
| `notifier-php` | The same in PHP, without floon's module |
| `test-runner` | Commands, settings and prompts: runs a project's tests, sends an agent what failed, and stops after a few tries |
| `pull-requests` | A panel: data from GitHub's API, a list with actions and pages, marks, a question before merging, and what goes wrong on the way |
| `checks` | Asks a host with git's sign-in, and the user before a change; marks a commit; a tree with what was printed, and addresses it opens |
| `task-board` | A page of its own: forms, tasks kept in a file, a terminal program and an agent in a tab; runs only while it shows |
| `hours` | When agents worked, with their tokens and commits; figures, charts, a search with choices, and text it copies |
| `notebook` | A text the user writes while scripts add to it, with tasks and keys for its lines, a command that takes texts, and a dot at a panel's name |
| `troublemaker` | Tries what it was not allowed, and goes wrong in every way |
