# Test plugins

They prove floon's plugin system in `tests/e2e/plugins.py`, and are never
published. The guide for plugins is `docs/develop/plugins.md`.

| Plugin | What it shows |
|---|---|
| `notifier` | Events, and one host: posts to a web address when an agent needs you |
| `notifier-php` | The same in PHP, without floon's module |
| `troublemaker` | Tries what it was not allowed, and goes wrong in every way |
