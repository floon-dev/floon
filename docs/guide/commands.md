# Commands

<!-- Made from crates/cli/src/main.rs by src/guide.rs: do not edit. -->

`floon` alone opens the workspace. The commands below are for everything you
do from a shell, a script or a server. `--help` after any of them says the
same in your terminal.

## floon serve

Run floon without a window, for phones and servers.

`floon` then opens its window on it; closing that leaves everything running. Ctrl+C stops it.

```sh
floon serve
```

## floon service

Run floon in the background, started at login or boot.

### floon service install

Run floon in the background, now and from every login on.

On a computer without a desktop, such as a server, from every boot on, also while no one is logged in.

```sh
floon service install
```

| | |
|---|---|
| `--boot` | Start with the computer, also while no one is logged in |

### floon service remove

Stop it, and no longer start it.

```sh
floon service remove
```

| | |
|---|---|
| `--force` | Also if programs still run in it |

### floon service start

Start it.

```sh
floon service start
```

### floon service stop

Stop it, until the next login or boot.

```sh
floon service stop
```

| | |
|---|---|
| `--force` | Also if programs still run in it |

### floon service restart

Stop and start it, for example after an update.

```sh
floon service restart
```

| | |
|---|---|
| `--force` | Also if programs still run in it |

### floon service status

Show whether it runs, and when it starts.

```sh
floon service status
```

| | |
|---|---|
| `--json` | As JSON, for scripts |

### floon service logs

Show floon's log.

```sh
floon service logs
```

| | |
|---|---|
| `--follow` | Go on showing what is added, until Ctrl+C |
| `--lines <LINES>` | How many lines to begin with |

## floon device

Your phones and computers paired with the running floon.

### floon device add

Pair a phone or another computer: shows the code to scan.

```sh
floon device add
```

### floon device list

List the paired devices.

```sh
floon device list
```

| | |
|---|---|
| `--json` | As JSON, for scripts |

### floon device pause

Disconnect a device and keep it out, until it is resumed.

```sh
floon device pause <DEVICE>
```

| | |
|---|---|
| `<DEVICE>` | Its name or id |

### floon device resume

Let a paused device in again.

```sh
floon device resume <DEVICE>
```

| | |
|---|---|
| `<DEVICE>` | Its name or id |

### floon device remove

Remove a device: it can no longer reach floon.

```sh
floon device remove <DEVICE>
```

| | |
|---|---|
| `<DEVICE>` | Its name or id |

## floon project

The projects of the running floon.

### floon project add

Add a folder as a project.

```sh
floon project add [FOLDER]
```

| | |
|---|---|
| `[FOLDER]` | The project's folder |
| `--name <NAME>` | What to call it; else as the folder |

### floon project list

List the projects.

```sh
floon project list
```

| | |
|---|---|
| `--json` | As JSON, for scripts |

### floon project remove

Remove a project and close its terminals; its files stay.

```sh
floon project remove <PROJECT>
```

| | |
|---|---|
| `<PROJECT>` | Its name, folder or id |
| `--force` | Also if programs still run in it |

## floon plugin

Your plugins: make, add and remove them.

### floon plugin new

Make a new plugin, and turn it on.

```sh
floon plugin new <FOLDER>
```

| | |
|---|---|
| `<FOLDER>` | The folder to make, named after the plugin, e.g. floon-plugin-ci-status for the plugin ci-status |

### floon plugin search

Search the plugin list; without words, list all of it.

```sh
floon plugin search [WORDS]...
```

| | |
|---|---|
| `--json` | As JSON, for scripts |

### floon plugin add

Add a plugin: from the plugin list, a git repository, or a folder it is used in.

```sh
floon plugin add [FROM]
```

| | |
|---|---|
| `[FROM]` | The id it is listed as; an address, e.g. github.com/you/ci-status, with #v1.2.0 after it for a tag, branch or commit; or a folder, whose changes take effect at once |
| `--yes` | Allow what it asks for, without a question |

### floon plugin list

List your plugins, and how they are.

```sh
floon plugin list
```

| | |
|---|---|
| `--json` | As JSON, for scripts |

### floon plugin allow

Allow a plugin what it asks for.

```sh
floon plugin allow <PLUGIN>
```

| | |
|---|---|
| `<PLUGIN>` | Its id or name |
| `--yes` | Without a question |

### floon plugin enable

Turn a plugin on.

```sh
floon plugin enable <PLUGIN>
```

| | |
|---|---|
| `<PLUGIN>` | Its id or name |

### floon plugin disable

Turn a plugin off.

```sh
floon plugin disable <PLUGIN>
```

| | |
|---|---|
| `<PLUGIN>` | Its id or name |

### floon plugin restart

Start a plugin again.

```sh
floon plugin restart <PLUGIN>
```

| | |
|---|---|
| `<PLUGIN>` | Its id or name |

### floon plugin update

Update a plugin that floon fetched; without one, all.

```sh
floon plugin update [PLUGIN]
```

| | |
|---|---|
| `[PLUGIN]` | Its id or name |
| `--yes` | Allow what it asks for, without a question |

### floon plugin run

Run a command of a plugin's; without one, list its commands.

```sh
floon plugin run <PLUGIN> [COMMAND] [TEXTS]...
```

| | |
|---|---|
| `<PLUGIN>` | Its id or name |
| `[COMMAND]` | The command's id |
| `[TEXTS]...` | The texts the command takes, each in quotes |
| `--project <PROJECT>` | The project it is for, by name or id; else the one you are in |
| `--file <FILE>` | The file or folder it is for |
| `--answer <ANSWER>` | Answer what the plugin asks: yes, no, or its fields as JSON, {"title": "Milk"}. May be given again, for the next question |

### floon plugin show

Print what a plugin's view shows; without one, list its views.

```sh
floon plugin show <PLUGIN> [VIEW]
```

| | |
|---|---|
| `<PLUGIN>` | Its id or name |
| `[VIEW]` | The view's id |
| `--project <PROJECT>` | The project it is for, by name or id; else the one you are in |
| `--choose <TITLE>` | Choose something in it first, by its title; "row > title" in a row's menu, "/text" to search. May be given again |
| `--answer <ANSWER>` | Answer what the plugin asks: yes, no, or its fields as JSON, {"title": "Milk"}. May be given again, for the next question |
| `--json` | As JSON, for scripts |

### floon plugin set

Set a plugin's settings; without one, list them.

```sh
floon plugin set <PLUGIN> [SETTING] [VALUE]
```

| | |
|---|---|
| `<PLUGIN>` | Its id or name |
| `[SETTING]` | The setting's id |
| `[VALUE]` | Without it you are asked, so that a secret shows nowhere |
| `--unset` | Back to its default |

### floon plugin remove

Remove a plugin and what it kept; a folder it was used in stays.

```sh
floon plugin remove <PLUGIN>
```

| | |
|---|---|
| `<PLUGIN>` | Its id or name |

### floon plugin log

Show what a plugin prints, and what goes wrong with it.

```sh
floon plugin log <PLUGIN>
```

| | |
|---|---|
| `<PLUGIN>` | Its id |
| `--follow` | Go on as more comes, until Ctrl+C |

### floon plugin check

Check a plugin's manifest and types, and what it needs to be listed.

```sh
floon plugin check [FOLDER]
```

| | |
|---|---|
| `[FOLDER]` | The plugin's folder; or its file in the plugin list, which is checked against the plugin it names |

### floon plugin publish

Propose a plugin for the plugin list, or a new version of it.

```sh
floon plugin publish [FOLDER]
```

| | |
|---|---|
| `[FOLDER]` | The plugin's folder, the top of its git repository |
| `--yes` | Open the pull request without a question |
| `--print` | Print its file for the list instead |

### floon plugin guide

Print how your coding agents use your plugins, from their terminal.

```sh
floon plugin guide
```

| | |
|---|---|
| `--agents <ON\|OFF>` | Whether your agents use your plugins when you ask for it, on or off: a short guide where each agent looks for its skills. It is on unless you turn it off |

### floon plugin docs

Print the guide on making plugins.

```sh
floon plugin docs [NAMES]...
```

| | |
|---|---|
| `[NAMES]...` | What a method, event or type is made of instead, e.g. agent.prompt or Workspace |
| `--reference` | Every method and event instead |

## floon config

Show where the configuration is, or its schema.

### floon config path

Print the path of the configuration file.

```sh
floon config path
```

### floon config schema

Print the JSON schema of the configuration file.

```sh
floon config schema
```

## floon update

Update floon to the latest version.

```sh
floon update
```

| | |
|---|---|
| `--check` | Only report whether a newer version exists |

## floon stats

Show what floon counts and sends, anonymously, or turn it on or off.

### floon stats on

Count installs and opens, anonymously.

```sh
floon stats on
```

### floon stats off

Stop counting.

```sh
floon stats off
```

## floon launcher

Add floon to your apps and dock, or remove it.

### floon launcher install

Create the launcher entry.

```sh
floon launcher install
```

| | |
|---|---|
| `--pin` | Also pin it to the dock (GNOME, e.g. Ubuntu) |

### floon launcher remove

Remove the launcher entry.

```sh
floon launcher remove
```

## floon font

Install or remove the icon font, for sharp icons.

### floon font install

Install the icon font into the user's font folder.

```sh
floon font install
```

### floon font remove

Remove the icon font.

```sh
floon font remove
```
