# Settings

<!-- Made from crates/config/src/lib.rs by its tests/guide.rs: do not edit. -->

floon works without any settings. What you want to be different goes into one
text file, `config.toml`. This command says where it is:

```sh
floon config path
```

The file may be missing or hold only the lines you need. floon reads it again
as soon as you save it.

```toml
[ui]
editor = "micro"

[keys]
new_tab = "alt+t"
quit = ""            # empty turns a shortcut off
```

> [!TIP]
> `floon config schema` prints all of this as a JSON schema. Your editor can
> complete the settings with it, and your agent can look them up.

## [ui]

Appearance and behaviour of the user interface.

| Setting | Default | What it does |
|---|---|---|
| `theme` | `"terminal"` | The colors of floon: `"terminal"` takes the text and the background of your terminal, dark or light; other themes bring colors of their own. |
| `animations` | `true` | Short animations for menus, dialogs, panels and tabs. Always off over SSH. |
| `icons` | `"auto"` | Icons of buttons: `"auto"` uses the icon font when it is installed (`floon font install`), `"icons"` always uses it, `"unicode"` uses symbols every font has. |
| `notifications` | `true` | A desktop notification when an agent needs you or finishes its work while the terminal window is in the background. |
| `editor` | `"nano"` | The editor the file browser opens files in, as typed into a shell, e.g. `"micro"` or `"hx"`; the file's path follows it. |

## [keys]

Keyboard shortcuts. Everything is also reachable with the mouse.

| Setting | Default | What it does |
|---|---|---|
| `quit` | `"ctrl+q"` | Opens the quit dialog. |
| `switch_tab` | `"ctrl+space"` | Switches to the project's tab shown before. Pressed again within a moment, it goes on to the tabs shown before that, in a list; the tab is chosen after a short pause, with Enter, or with Esc for the one shown at first. |
| `new_tab` | `"alt+n"` | Opens a new tab in the project shown, like its "+" button. |
| `close_terminal` | `"alt+w"` | Closes the active terminal, and with the last one its tab; asks first if something still runs in it. |
| `split_right` | `"alt+r"` | Splits the active terminal, the new one to the right. |
| `split_down` | `"alt+d"` | Splits the active terminal, the new one below. |
| `focus_left` | `"alt+left"` | Moves to the split terminal on the left. Where there is none, the key goes to the terminal, e.g. to jump between words. |
| `focus_right` | `"alt+right"` | The same to the right. |
| `focus_up` | `"alt+up"` | The same upwards. |
| `focus_down` | `"alt+down"` | The same downwards. |
| `previous_prompt` | `"ctrl+up"`, on a Mac `"alt+shift+up"` | Scrolls an agent's terminal to your last prompt, to read the answer from its beginning; pressed again, to the prompt before. In other terminals the key goes to the program. |
| `next_prompt` | `"ctrl+down"`, on a Mac `"alt+shift+down"` | Scrolls on to the prompt after that, and after the last one to the end. |
| `toggle_left` | `"ctrl+shift+left"` | Shows or hides the left sidebar. |
| `toggle_right` | `"ctrl+shift+right"` | Shows or hides the right sidebar. |
| `toggle_sides` | `"ctrl+shift+up"` | Hides both sidebars, or shows them if both are hidden. |
| `hide_projects` | `"ctrl+shift+down"` | Hides the projects marked to hide in their settings, or shows them again. |
| `screenshots` | `"alt+s"` | Shows or hides the screenshots taken since floon started, to paste them with a click. |
| `phone` | `"alt+p"` | Opens the Connect dialog: the devices paired, and the ways to connect. |
| `plugin_commands` | `"alt+x"` | Opens the list of your plugins' commands; without such commands, the key goes to the terminal. |
| `plugins` | none | Shortcuts of your plugins' commands, each as `<plugin>.<command>`, e.g. `"test-runner.run" = "alt+t"`. |

## [screenshots]

The screenshots listed to paste into terminals.

| Setting | Default | What it does |
|---|---|---|
| `folder` | `""` | The folder screenshots are saved in, and the folders right inside it. Empty: where the system saves them (the pictures folder on Linux, the folder set in the screenshot app on macOS). |

## [updates]

Update behaviour.

| Setting | Default | What it does |
|---|---|---|
| `check` | `true` | Look for new versions in the background, on every start and every hour; for those of plugins once a day. |
| `auto_install` | `true` | Install new versions in the background; they run from the next start. |

## [remote]

Working with floon's agents from other devices, such as a phone.

| Setting | Default | What it does |
|---|---|---|
| `relay` | `"wss://relay.floon.dev"` | The relay floon and its devices reach each other through, floon's own unless changed for development and tests. It passes on only what is encrypted end to end. Devices paired through another relay pair again. |

## [plugins]

Where floon finds plugins.

| Setting | Default | What it does |
|---|---|---|
| `list` | `"https://github.com/floon-dev/plugins"` | The address of the git repository with the list of plugins that Discover searches: the public one, or one of your own. |
