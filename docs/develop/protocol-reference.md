# Protocol reference

Every method and event of version 3, revision 11. [protocol.md](protocol.md) says how they are used. Generated from the code: do not edit.

The types named here are in [`openrpc.json`](../../crates/protocol/schema/openrpc.json), which also describes all of this for programs ([OpenRPC](https://open-rpc.org)).

## Methods

| Method | |
|---|---|
| [`initialize`](#initialize) | Says who connects: the first request, and only the first. |
| [`events.subscribe`](#eventssubscribe) | Chooses the events floon tells the client, in place of those chosen before; none until then. |
| [`project.create`](#projectcreate) | Creates a project for the folder `root`, with a tab, and shows it. |
| [`project.remove`](#projectremove) | Closes a project with all that runs in it. |
| [`project.move`](#projectmove) | Moves a project to `index` among the projects, counted without it. |
| [`project.set_color`](#projectset_color) | Gives a project another color. |
| [`project.set_hideable`](#projectset_hideable) | Marks a project to be hidden, or not, while projects are hidden; see `view.set_hiding`. |
| [`project.set_preview`](#projectset_preview) | Sets a project's web app, for devices to open, or turns it off; without `preview`, it is forgotten. |
| [`project.set_root`](#projectset_root) | Moves a project to another folder, e.g. after its folder was renamed: new tabs start there, the tools and saved sessions follow; open terminals stay where they are. |
| [`project.allow_preview_origin`](#projectallow_preview_origin) | Lets the pages of a project's web app reach `origin` too, as when one reached for it (`project.preview_refused`). |
| [`tab.create`](#tabcreate) | Opens a tab in the project: a shell, or one that starts an agent or continues an agent's session. |
| [`tab.close`](#tabclose) | Closes a tab with all that runs in it. |
| [`tab.move`](#tabmove) | Moves a tab to `index` among its project's tabs, counted without it: 0 makes it the first; past the end, the last. |
| [`tab.resize_split`](#tabresize_split) | Moves the divider of a split. |
| [`pane.split`](#panesplit) | Splits `pane`; the new pane runs `launch` if given. |
| [`pane.close`](#paneclose) | Closes a pane with what runs in it. |
| [`database.open_sheet`](#databaseopen_sheet) | Opens a tab that shows a database's table or console, or shows the one that does already. |
| [`database.connections`](#databaseconnections) | The databases of the project: the one its `.env` names, if any, and those saved for it. |
| [`database.tables`](#databasetables) | The tables of a database. |
| [`database.columns`](#databasecolumns) | The columns of a table. |
| [`database.table_details`](#databasetable_details) | The size of a table, and what else its database knows of it. |
| [`database.rows`](#databaserows) | Rows of a table. |
| [`database.count`](#databasecount) | How many rows of a table meet `filter`, as after `WHERE`; all when empty. |
| [`database.count_run`](#databasecount_run) | How many rows a statement gives, read on from `cursor`. |
| [`database.test_connection`](#databasetest_connection) | Connects with `settings`, without saving them, to see that they work. |
| [`database.save_connection`](#databasesave_connection) | Saves a connection for the project, or changes a saved one. |
| [`database.connection_settings`](#databaseconnection_settings) | The settings of a saved connection, to change them; its password is left out. |
| [`database.run`](#databaserun) | Runs a statement and reads a page of what it gives. |
| [`database.value`](#databasevalue) | A value whole, up to a million characters, where a page cut it. |
| [`database.console`](#databaseconsole) | The text of a database's console, as last saved. |
| [`database.begin`](#databasebegin) | Begins a transaction that statements run in, kept open until committed or rolled back, or left unused for half an hour. |
| [`database.change_rows`](#databasechange_rows) | Changes a table's rows, all in one transaction: all are made, or none. |
| [`database.submit_edits`](#databasesubmit_edits) | Makes the changes held for `tab`, as `database.change_rows` does, and is answered as it is: made, they are no longer held. |
| [`database.hold_edit`](#databasehold_edit) | Makes `edit` to the changes held for the table that `tab` shows, until submitted; the other interfaces are told with `database.edits`. |
| [`database.remove_connection`](#databaseremove_connection) | Forgets a saved connection of the project. |
| [`database.release`](#databaserelease) | Closes a cursor no longer read, letting go of its connection. |
| [`database.save_console`](#databasesave_console) | Keeps the text of a database's console, on this computer only. |
| [`database.trust_host`](#databasetrust_host) | Trusts an SSH server's key, as `unknown_host` told it: kept in `~/.ssh/known_hosts`, as `ssh` keeps it. |
| [`database.set_writable`](#databaseset_writable) | Allows changing a database, or makes it read only again. |
| [`database.commit`](#databasecommit) | Commits a transaction begun, ending it. |
| [`database.rollback`](#databaserollback) | Rolls a transaction back, ending it. |
| [`plugin.open_tab`](#pluginopen_tab) | Opens a tab that shows a plugin's page, or shows the one that does already. |
| [`plugin.allow`](#pluginallow) | Allows a plugin what it asks for: `access`, as it was shown to the user. |
| [`plugin.enable`](#pluginenable) | Turns a plugin on or off. |
| [`plugin.restart`](#pluginrestart) | Starts a plugin again, also one that failed. |
| [`plugin.update`](#pluginupdate) | Fetches the newest version of a plugin that floon keeps a copy of, and has it run instead. |
| [`plugin.look_for_updates`](#pluginlook_for_updates) | Looks whether there are newer versions of the plugins now, as floon does by itself once a day. |
| [`plugin.remove`](#pluginremove) | Removes a plugin and what it kept. |
| [`plugin.set`](#pluginset) | Sets one of a plugin's settings; without a value, back to its default. |
| [`plugin.watch_views`](#pluginwatch_views) | Sets the plugins' views the client shows, in place of those before: it is told what they show (`plugin.view`), now and after every change. |
| [`plugin.answer`](#pluginanswer) | Answers what a plugin asks the user; without `values`, they cancelled. |
| [`plugin.tell_agents`](#plugintell_agents) | Whether the user's coding agents are told how to use the plugins: by a skill, a small file where each agent looks for them. |
| [`plugin.add`](#pluginadd) | Adds a plugin. |
| [`plugin.search`](#pluginsearch) | Searches the public list of plugins. |
| [`plugin.read_log`](#pluginread_log) | Reads the end of what a plugin printed, and what floon had to say of it. |
| [`plugin.run`](#pluginrun) | Runs a command of a plugin's; one that starts when it is used starts for it. |
| [`plugin.act`](#pluginact) | Does something the user chose in one of a plugin's views. |
| [`sync.continue`](#synccontinue) | Continues `version` of the project's sessions here: brings it up to date and opens it in a new tab. |
| [`sync.set_project`](#syncset_project) | Sets how the agent sessions of a project sync, unless one is set on its own (`sync.set`). |
| [`sync.set`](#syncset) | Sets how the agent session in `pane` syncs after each turn; off, what was synced stays. |
| [`sync.now`](#syncnow) | Syncs the agent session in `pane` now, and pushes it at once. |
| [`sync.list`](#synclist) | Lists the versions on the projects' remotes again, now. |
| [`workspace.rename`](#workspacerename) | Names a project, a tab or a pane. |
| [`view.select_project`](#viewselect_project) | Shows a project. |
| [`view.select_tab`](#viewselect_tab) | Shows a tab. |
| [`view.preview_tab`](#viewpreview_tab) | Shows a tab while the user looks through the tabs, without counting it as shown; `view.select_tab` chooses one. |
| [`view.focus_pane`](#viewfocus_pane) | Gives a pane of the tab shown the focus. |
| [`view.reveal_pane`](#viewreveal_pane) | Focuses a pane and unfolds its project, to jump there from elsewhere. |
| [`view.set_project_expanded`](#viewset_project_expanded) | Unfolds or folds a project in the sidebar. |
| [`view.set_all_expanded`](#viewset_all_expanded) | Expands or collapses every project. |
| [`view.set_folder_expanded`](#viewset_folder_expanded) | Unfolds or folds a folder in the file browser. |
| [`view.reset_folders`](#viewreset_folders) | Folds every folder of the file browser back to how it starts. |
| [`view.group_changes_by_folder`](#viewgroup_changes_by_folder) | Lists the git panel's changed files in their folders, or plainly. |
| [`view.set_hiding`](#viewset_hiding) | Hides the projects marked hideable, or shows them again. |
| [`view.open_panel`](#viewopen_panel) | Opens a panel in the sidebars, or moves it there, and shows it: among the tabs of its area, and its sidebar. |
| [`view.close_panel`](#viewclose_panel) | Closes a panel, and its area if it was the only one there. |
| [`view.resize_panels`](#viewresize_panels) | Makes areas of the sidebars as high as these. |
| [`view.use_panels_everywhere`](#viewuse_panels_everywhere) | Gives every project the panels that show now, where they are and as they are. |
| [`view.bring_back_panels`](#viewbring_back_panels) | Gives the other projects back the panels they had before that. |
| [`view.set_sidebar`](#viewset_sidebar) | Shows a sidebar or folds it, and makes it wider or narrower. |
| [`view.use_plugin`](#viewuse_plugin) | Remembers what the user opened or ran of a plugin, to offer it first. |
| [`terminal.input`](#terminalinput) | Input for the terminal of a pane. |
| [`terminal.watch`](#terminalwatch) | The panes whose screens the client shows: floon tells each now and whenever it changes, in `terminal.screen`, and stops for those not named any more. |
| [`agent.prompt`](#agentprompt) | Writes a prompt to the agent in a pane and sends it off, as that agent takes one. |
| [`agent.answer`](#agentanswer) | Answers the question the agent in a pane asks. |
| [`agent.interrupt`](#agentinterrupt) | Stops the turn of the agent in a pane, as the user would. |
| [`agent.set_model`](#agentset_model) | Has the agent in a pane go on with `model` and `effort`, ones of `agent.models`, as the user would choose them there. |
| [`agent.show_prompt`](#agentshow_prompt) | Scrolls the terminal of the agent in a pane so that one of the user's prompts is at its top, or as far up as it goes, and answers once it shows. |
| [`agent.stop_seeking`](#agentstop_seeking) | Ends what `agent.show_prompt` began in a pane while it takes long, as `seeking` on its screen says: the terminal goes to its end. |
| [`agent.watch`](#agentwatch) | The panes whose agents' conversations the sender shows: the engine sends each now and whenever it goes on, in `agent.conversation`, and stops for those not named any more. |
| [`agent.read_earlier`](#agentread_earlier) | Reads the entries of the conversation in `pane` that came before the entry `before`, as many as floon sends at once. |
| [`agent.read_image`](#agentread_image) | Reads image `index` of what the tool call `tool` returned, as the agent saw it (a screenshot it took, a picture it opened). |
| [`agent.read_work`](#agentread_work) | Reads what the agent did in a saved session of `project`, one of `agent.sessions`: when it worked, with which tokens, and what was committed meanwhile. |
| [`agent.price_tokens`](#agentprice_tokens) | What `tokens` of `agent` cost at list prices, as `agent.read_work` prices them now: for tokens read before, or before floon knew the prices. |
| [`agent.models`](#agentmodels) | The models the agent in a pane offers, with their efforts, and the one its session uses. |
| [`agent.read_attachment`](#agentread_attachment) | Reads a file that came with a prompt, a `PromptFile.id`. |
| [`notifications.set`](#notificationsset) | How floon reaches a paired device while its app is not open: said on connecting and whenever the app goes to the background or comes back. |
| [`files.watch`](#fileswatch) | The folders whose entries the sender shows: the engine lists them now and again whenever they change, in `files.folder`, and stops watching those not named any more. |
| [`files.create_file`](#filescreate_file) | Creates an empty file, and the folders leading to it. |
| [`files.create_folder`](#filescreate_folder) | Creates a folder, and the folders leading to it. |
| [`files.rename`](#filesrename) | Renames or moves a file or folder. |
| [`files.trash`](#filestrash) | Moves a file or folder to the trash, where it can be restored from. |
| [`files.find`](#filesfind) | Finds files and folders in `roots` (and below) whose path matches `query`. |
| [`screenshot.dismiss`](#screenshotdismiss) | Takes a screenshot off the list; the file stays. |
| [`screenshot.clear`](#screenshotclear) | Empties the list of screenshots; the files stay. |
| [`sharing.cancel_invite`](#sharingcancel_invite) | Closes an invite before it expires. |
| [`sharing.allow`](#sharingallow) | Answers what waits: lets them join, or write. |
| [`sharing.deny`](#sharingdeny) | Answers what waits with no. |
| [`sharing.give_writing`](#sharinggive_writing) | Lets a guest write to `pane`, instead of whoever did. |
| [`sharing.take_writing`](#sharingtake_writing) | Lets no guest write to `pane`. |
| [`sharing.remove_guest`](#sharingremove_guest) | Takes a guest out of `pane`. |
| [`sharing.stop`](#sharingstop) | Takes every guest out of `pane` and closes its invites. |
| [`sharing.share_web_app`](#sharingshare_web_app) | Lets the guests of `pane` open its project's web app, or not. |
| [`sharing.ask_to_write`](#sharingask_to_write) | A guest asks the owner to let them write to `pane`. |
| [`sharing.give_back_writing`](#sharinggive_back_writing) | A guest stops writing to `pane`. |
| [`sharing.leave`](#sharingleave) | A guest leaves `pane`. |
| [`sharing.invite`](#sharinginvite) | Opens an invite to join `pane`, for `INVITE_FOR`, or keeps the open one that long again. |
| [`device.pair`](#devicepair) | Opens an invite to pair a device, in place of an earlier one. |
| [`device.stop_pairing`](#devicestop_pairing) | Closes the invite, and denies a device that waits. |
| [`device.answer`](#deviceanswer) | Allows the device that asks, or not. |
| [`device.remove`](#deviceremove) | Removes a paired device: it can no longer reach floon. |
| [`device.pause`](#devicepause) | Disconnects a paired device and keeps it out, or lets it in again; either way it stays paired. |
| [`visit.join`](#visitjoin) | Asks to join the session of `link`, going by `name`, in place of a join under way. |
| [`visit.cancel_join`](#visitcancel_join) | Cancels the join under way, or forgets why it failed. |
| [`visit.pair`](#visitpair) | Pairs this computer with the floon whose pairing link is `link`: it becomes one of that floon's devices, and is given its sync key. |
| [`visit.close_pairing`](#visitclose_pairing) | Stops pairing, or forgets how it ended. |
| [`visit.send`](#visitsend) | Has `floon` carry out `command`, as far as it lets a guest. |
| [`visit.watch_screens`](#visitwatch_screens) | Watches the screens of `panes` of `floon`, and of no others. |
| [`update.check`](#updatecheck) | Looks for a new version, and installs it. |
| [`ui.show`](#uishow) | Sets what one of the plugin's views shows, in place of what it showed. |
| [`ui.set_marks`](#uiset_marks) | Sets all marks of the plugin's, in place of those it had. |
| [`ui.notify`](#uinotify) | Tells the user something, in one line that goes away by itself. |
| [`ui.ask`](#uiask) | Asks the user something. |
| [`window.use`](#windowuse) | How the user is at the sender's window. |
| [`floon.stop`](#floonstop) | Save the workspace and stop all terminals. |
| [`account.fetch`](#accountfetch) | Makes a request to one of the hosts the plugin's manifest names under `accounts`, or to its `api.`, signed in as git is there. |
| [`disk.check_folder`](#diskcheck_folder) | Whether `folder`, as typed, can be a project's: `~` is the home folder. |
| [`disk.create_folder`](#diskcreate_folder) | Makes `folder`, as typed, and those it is in, unless it is there: `~` is the home folder. |
| [`disk.find_folders`](#diskfind_folders) | Folders `typed` may mean, for a project to be in: a part of a name, or a path, whose folders are told as it is typed. |
| [`disk.inspect_file`](#diskinspect_file) | Whether the file at `path` is text. |
| [`disk.read_screenshot`](#diskread_screenshot) | The screenshot at `path`, one of those listed, scaled to fit in `width` × `height` pixels. |
| [`git.check_update`](#gitcheck_update) | Fetches, then checks whether and how the branch can be updated with what came in. |
| [`git.check_push`](#gitcheck_push) | Checks what pushing would send. |
| [`git.check_switch`](#gitcheck_switch) | Checks what switching to `branch` does: a local branch, or with `remote` a remote's (e.g. |
| [`git.check_delete_branch`](#gitcheck_delete_branch) | Checks what deleting the local branch `branch` does. |
| [`git.update`](#gitupdate) | Brings in the incoming commits, as checked. |
| [`git.commit`](#gitcommit) | Commits `files` (changed files of `repository`, by absolute path) as they are on disk, with `message`; other changes, staged or not, stay as they are. |
| [`git.push`](#gitpush) | Pushes, as checked. |
| [`git.switch`](#gitswitch) | Switches, as checked. |
| [`git.create_branch`](#gitcreate_branch) | Makes a branch `name` from the commit checked out, and switches to it; uncommitted changes come along. |
| [`git.delete_branch`](#gitdelete_branch) | Deletes a branch, as checked. |
| [`git.branches`](#gitbranches) | The branches; with `fetch`, after fetching every remote. |
| [`git.history`](#githistory) | The commits of `branch`, a local branch or with `remote` a remote's, or without one of the commit checked out. |
| [`git.incoming`](#gitincoming) | The commits an update would bring in, as of the last fetch: those of the upstream the branch checked out lacks. |
| [`git.outgoing`](#gitoutgoing) | The commits a push would send, as of the last fetch: those of the branch checked out its upstream lacks, also while a push has to wait for an update. |
| [`git.describe`](#gitdescribe) | What is checked out in the repository a folder is in, and where its remotes are. |
| [`git.diff`](#gitdiff) | The changes of a file. |
| [`git.commit_files`](#gitcommit_files) | The files a commit changed, or the commits from `since` up to it together. |

## Events

| Event | |
|---|---|
| [`terminal.screen`](#terminalscreen) | The screen of a pane watched (`terminal.watch`): all of it first, then what changed. |
| [`visit.screen`](#visitscreen) | The screen of a session of another floon the user joined, while an interface watches it; none once it is no longer watched. |
| [`project.preview_refused`](#projectpreview_refused) | A page of the project's web app, opened on this device, reached for a server on floon's computer that the project does not allow: a Vite dev server or a WebSocket server not named in its settings. |
| [`plugin.settings`](#pluginsettings) | For a plugin: what its settings are, by id; those with neither a value nor a default are left out. |
| [`ui.shown`](#uishown) | For a plugin: which of its views show now, in any interface; it says with `ui.show` what they show. |
| [`workspace.changed`](#workspacechanged) | The workspace or the receiver's view of it changed; carries both, complete, so that they never disagree. |
| [`workspace.activity`](#workspaceactivity) | Programs in panes started or stopped. |
| [`workspace.overview`](#workspaceoverview) | What the receiver shows, worked out: each pane's and tab's status and label, the agents waiting, the projects shown. |
| [`workspace.focus`](#workspacefocus) | The terminal the user looks at in each project, in floon's own interface: the one with the focus in the tab shown, or the last one that was, while that tab has none. |
| [`agent.attention`](#agentattention) | An agent in a project the receiver shows started to wait for the user, or finished a long turn: worth a notification. |
| [`files.folder`](#filesfolder) | What a watched folder contains, first and after every change. |
| [`git.status`](#gitstatus) | What git says about the repository with the work tree `path`, one that watched folders are in; first and after every change. |
| [`files.found`](#filesfound) | What the client's latest `files.find` found so far, again as the folders were read further: until it is no longer `indexing`. |
| [`database.edits`](#databaseedits) | The changes held for the table that `tab` shows, not submitted yet: first, and after another interface changed or submitted them; to clients that may use databases. |
| [`git.busy`](#gitbusy) | The repositories where a git operation runs, and which; sent to all whenever it changes. |
| [`screenshot.changed`](#screenshotchanged) | The screenshots taken since floon started, the latest first; sent after every change. |
| [`agent.conversation`](#agentconversation) | The conversation of the agent in a pane the receiver watches (`agent.watch`): all of it first, then what changed. |
| [`agent.sessions`](#agentsessions) | Saved agent sessions changed. |
| [`floon.failed`](#floonfailed) | Something floon did on its own failed, such as saving the workspace. |
| [`floon.problem`](#floonproblem) | Something went wrong as floon started, e.g. the saved workspace was unusable; to its own interfaces, on connecting. |
| [`sharing.changed`](#sharingchanged) | The open invites, what waits for the owner, and who of the guests is connected; to the owner's clients, first and after every change. |
| [`sharing.joined`](#sharingjoined) | The owner answered a join: `person` joined, or none for no. |
| [`sharing.shared`](#sharingshared) | The sessions shared with the receiver, a guest; first and after every change. |
| [`sharing.unshared`](#sharingunshared) | The receiver, a guest, is no longer in `pane`. |
| [`sync.changed`](#syncchanged) | What syncs, and the versions to continue; to floon's own interface, first and after every change. |
| [`device.changed`](#devicechanged) | The user's own devices; to clients that may manage them, first and after every change. |
| [`visit.changed`](#visitchanged) | Others' floons the user joined; to clients that may join them, first and after every change. |
| [`update.changed`](#updatechanged) | How looking for a new version of floon goes; to floon's own interface, first and after every change. |
| [`plugin.changed`](#pluginchanged) | The user's plugins, and how they are; to clients that may manage them, first and after every change. |
| [`plugin.view`](#pluginview) | What a plugin's view shows; to clients that watch it, first and after every change. |
| [`plugin.notice`](#pluginnotice) | A plugin tells the user something, in one line that goes away by itself. |
| [`floon.stopped`](#floonstopped) | All terminals are stopped and the workspace and view are saved. |

## What floon asks of plugins

| Request | |
|---|---|
| [`command.run`](#commandrun) | Run a command of the plugin's, which the user chose. |
| [`ui.act`](#uiact) | Do what the user chose in one of the plugin's views. |

## Errors

| `data.kind` | `code` | |
|---|---|---|
| `cancelled` | -32005 | A newer request of the client's took its place. |
| `cannot_change_file` | -32012 | A file or folder could not be made, renamed, moved or deleted. |
| `cannot_read_file` | -32013 | A file could not be read as what was asked for. |
| `cannot_save` | -32014 | The workspace could not be saved. |
| `cannot_start` | -32011 | A terminal, an agent or a session could not be started. |
| `change_failed` | -32044 | A change to a row failed, and none was made: `data` says which. |
| `database_failed` | -32040 | The database failed; the message is what it said. |
| `declined` | -32053 | The user was asked, and said no. |
| `git_failed` | -32031 | Git failed; the message is what it said. |
| `git_refused` | -32030 | The git operation was not carried out: `data.refusal` says why. |
| `internal` | -32603 | floon ran into a bug. |
| `invalid_params` | -32602 | The parameters are not the method's. |
| `invalid_request` | -32600 | The message is JSON, but no request. |
| `method_not_found` | -32601 | There is no such method. |
| `needs_confirmation` | -32042 | It destroys data, runs in production or costs more: to be sent again with `confirmed`. |
| `no_agent` | -32020 | No agent runs in the pane. |
| `not_a_folder` | -32010 | A folder named is not one. |
| `not_allowed` | -32003 | The client may not do this. |
| `not_found` | -32004 | The project, tab, pane or whatever else is named is not there (any more). |
| `not_initialized` | -32000 | The first request must be `initialize`, and only the first. |
| `parse_error` | -32700 | The message is not JSON. |
| `plugin_failed` | -32051 | The plugin did not do it; the message is what it said. |
| `plugin_refused` | -32050 | The plugin cannot be used as it is, or asks for something else by now. |
| `question_gone` | -32021 | The agent no longer asks the question answered. |
| `transaction_over` | -32043 | The transaction ended before. |
| `unknown_host` | -32041 | The SSH server is not known yet: `data` has its key, to trust it. |
| `unreachable` | -32052 | A host on the web could not be reached. |
| `unsupported_protocol` | -32001 | floon speaks another version of the protocol: `data` says which. |
| `window_open` | -32002 | Another window shows the workspace already. |

Every method can fail with `parse_error`, `invalid_request`, `method_not_found`, `invalid_params`, `internal`, `not_initialized`, `not_allowed`; each names what else.

## Each method

### `initialize`

Says who connects: the first request, and only the first.

| Parameter | Type | |
|---|---|---|
| `client` | Program | |
| `protocol` | integer | The version of the protocol the client speaks. |
| `window` (optional) | boolean | The client is the window that shows the workspace on this computer: its view is saved, and it is told the screens its view shows without asking, those of a tab it chose before the event that shows it. There is one at a time. |

Result: Initialized · Errors: `unsupported_protocol`, `window_open`

### `events.subscribe`

Chooses the events floon tells the client, in place of those chosen before; none until then. Of each one new to it, it is told at once how things are, before the answer, which names those it has the right to.

| Parameter | Type | |
|---|---|---|
| `events` | Topic[] | |

Result: Subscribed

### `project.create`

Creates a project for the folder `root`, with a tab, and shows it. Named after its folder unless `name` says otherwise.

| Parameter | Type | |
|---|---|---|
| `root` | string | |
| `name` (optional) | string or null | |

Result: Opened · Right: `workspace` · Errors: `not_a_folder`, `cannot_start`

### `project.remove`

Closes a project with all that runs in it. Its folder stays.

| Parameter | Type | |
|---|---|---|
| `project` | ProjectId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `project.move`

Moves a project to `index` among the projects, counted without it.

| Parameter | Type | |
|---|---|---|
| `index` | integer | |
| `project` | ProjectId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `project.set_color`

Gives a project another color.

| Parameter | Type | |
|---|---|---|
| `color` | ProjectColor | |
| `project` | ProjectId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `project.set_hideable`

Marks a project to be hidden, or not, while projects are hidden; see `view.set_hiding`.

| Parameter | Type | |
|---|---|---|
| `hideable` | boolean | |
| `project` | ProjectId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `project.set_preview`

Sets a project's web app, for devices to open, or turns it off; without `preview`, it is forgotten. Connections open to it end at once.

| Parameter | Type | |
|---|---|---|
| `project` | ProjectId | |
| `preview` (optional) | Preview or null | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `project.set_root`

Moves a project to another folder, e.g. after its folder was renamed: new tabs start there, the tools and saved sessions follow; open terminals stay where they are. Refused unless `root` is a folder.

| Parameter | Type | |
|---|---|---|
| `project` | ProjectId | |
| `root` | string | |

Result: `{}` · Right: `workspace` · Errors: `not_found`, `not_a_folder`

### `project.allow_preview_origin`

Lets the pages of a project's web app reach `origin` too, as when one reached for it (`project.preview_refused`). Refused for a project without a web app, and for a server that controls the computer or holds its data, such as Docker or a database, which only floon allows.

| Parameter | Type | |
|---|---|---|
| `origin` | string | |
| `project` | ProjectId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `tab.create`

Opens a tab in the project: a shell, or one that starts an agent or continues an agent's session. A session open in a tab already is focused there instead.

| Parameter | Type | |
|---|---|---|
| `project` | ProjectId | |
| `cwd` (optional) | string or null | Where the tab starts; the project's folder if not given. |
| `launch` (optional) | Launch or null | |

Result: Opened · Right: `workspace` · Errors: `not_found`, `cannot_start`

### `tab.close`

Closes a tab with all that runs in it.

| Parameter | Type | |
|---|---|---|
| `tab` | TabId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `tab.move`

Moves a tab to `index` among its project's tabs, counted without it: 0 makes it the first; past the end, the last.

| Parameter | Type | |
|---|---|---|
| `index` | integer | |
| `tab` | TabId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `tab.resize_split`

Moves the divider of a split.

| Parameter | Type | |
|---|---|---|
| `path` | Branch[] | |
| `ratio` | number | |
| `tab` | TabId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `pane.split`

Splits `pane`; the new pane runs `launch` if given.

| Parameter | Type | |
|---|---|---|
| `axis` | Axis | |
| `pane` | PaneId | |
| `launch` (optional) | Launch or null | |

Result: Opened · Right: `workspace` · Errors: `not_found`, `cannot_start`

### `pane.close`

Closes a pane with what runs in it.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `database.open_sheet`

Opens a tab that shows a database's table or console, or shows the one that does already.

| Parameter | Type | |
|---|---|---|
| `project` | ProjectId | |
| `sheet` | Sheet | |

Result: Opened · Right: `databases` · Errors: `not_found`

### `database.connections`

The databases of the project: the one its `.env` names, if any, and those saved for it.

| Parameter | Type | |
|---|---|---|
| `project` | ProjectId | |

Result: DatabaseConnections · Right: `databases.read` · Errors: `database_failed`

### `database.tables`

The tables of a database.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `project` | ProjectId | |

Result: DatabaseTables · Right: `databases.read` · Errors: `database_failed`, `unknown_host`

### `database.columns`

The columns of a table.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `project` | ProjectId | |
| `table` | string | |

Result: DatabaseColumns · Right: `databases.read` · Errors: `database_failed`, `unknown_host`

### `database.table_details`

The size of a table, and what else its database knows of it.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `project` | ProjectId | |
| `table` | string | |

Result: DatabaseTableDetails · Right: `databases.read` · Errors: `database_failed`, `unknown_host`

### `database.rows`

Rows of a table.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `project` | ProjectId | |
| `query` | RowsQuery | |
| `table` | string | |

Result: DatabaseRows · Right: `databases.read` · Errors: `database_failed`, `unknown_host`

### `database.count`

How many rows of a table meet `filter`, as after `WHERE`; all when empty. Counting reads them all: asked for only when needed.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `project` | ProjectId | |
| `table` | string | |
| `filter` (optional) | string | |

Result: DatabaseCount · Right: `databases.read` · Errors: `database_failed`, `unknown_host`

### `database.count_run`

How many rows a statement gives, read on from `cursor`.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `project` | ProjectId | |
| `statement` | Statement | |
| `cursor` (optional) | integer or null | |

Result: DatabaseCount · Right: `databases` · Errors: `database_failed`, `unknown_host`, `transaction_over`

### `database.test_connection`

Connects with `settings`, without saving them, to see that they work. A saved connection's password is used unless one is given.

| Parameter | Type | |
|---|---|---|
| `project` | ProjectId | |
| `settings` | ConnectionSettings | |

Result: DatabaseTested · Right: `databases` · Errors: `database_failed`, `unknown_host`

### `database.save_connection`

Saves a connection for the project, or changes a saved one.

| Parameter | Type | |
|---|---|---|
| `project` | ProjectId | |
| `settings` | ConnectionSettings | |

Result: DatabaseSaved · Right: `databases` · Errors: `database_failed`

### `database.connection_settings`

The settings of a saved connection, to change them; its password is left out.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `project` | ProjectId | |

Result: DatabaseSettings · Right: `databases` · Errors: `database_failed`

### `database.run`

Runs a statement and reads a page of what it gives. The rows are read on from where `cursor` left them, while it is open: a page further on costs only its rows.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `limit` | integer | |
| `project` | ProjectId | |
| `statement` | Statement | |
| `cursor` (optional) | integer or null | |
| `offset` (optional) | integer | |

Result: DatabaseRan · Right: `databases` · Errors: `database_failed`, `unknown_host`, `needs_confirmation`, `transaction_over`

### `database.value`

A value whole, up to a million characters, where a page cut it.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `of` | ValueOf | |
| `project` | ProjectId | |

Result: DatabaseValue · Right: `databases` · Errors: `database_failed`, `unknown_host`, `transaction_over`

### `database.console`

The text of a database's console, as last saved.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `project` | ProjectId | |

Result: DatabaseConsole · Right: `databases` · Errors: `database_failed`

### `database.begin`

Begins a transaction that statements run in, kept open until committed or rolled back, or left unused for half an hour.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `project` | ProjectId | |

Result: DatabaseTransaction · Right: `databases` · Errors: `database_failed`, `unknown_host`

### `database.change_rows`

Changes a table's rows, all in one transaction: all are made, or none. Each update or delete is to find its one row.

| Parameter | Type | |
|---|---|---|
| `changes` | RowChange[] | |
| `connection` | string | |
| `project` | ProjectId | |
| `table` | string | |
| `confirmed` (optional) | boolean | |
| `preview` (optional) | boolean | Only says the statements it would run, as the result, running none. |

Result: DatabaseEdited · Right: `databases` · Errors: `database_failed`, `unknown_host`, `needs_confirmation`, `change_failed`

### `database.submit_edits`

Makes the changes held for `tab`, as `database.change_rows` does, and is answered as it is: made, they are no longer held.

| Parameter | Type | |
|---|---|---|
| `project` | ProjectId | |
| `tab` | TabId | |
| `confirmed` (optional) | boolean | |
| `preview` (optional) | boolean | |

Result: DatabaseEdited · Right: `databases` · Errors: `database_failed`, `unknown_host`, `needs_confirmation`, `change_failed`

### `database.hold_edit`

Makes `edit` to the changes held for the table that `tab` shows, until submitted; the other interfaces are told with `database.edits`.

| Parameter | Type | |
|---|---|---|
| `edit` | RowEdit | |
| `project` | ProjectId | |
| `tab` | TabId | |

Result: DatabaseEdits · Right: `databases` · Errors: `database_failed`

### `database.remove_connection`

Forgets a saved connection of the project.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `project` | ProjectId | |

Result: `{}` · Right: `databases` · Errors: `database_failed`

### `database.release`

Closes a cursor no longer read, letting go of its connection.

| Parameter | Type | |
|---|---|---|
| `cursor` | integer | |
| `project` | ProjectId | |

Result: `{}` · Right: `databases` · Errors: `database_failed`

### `database.save_console`

Keeps the text of a database's console, on this computer only.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `project` | ProjectId | |
| `text` | string | |

Result: `{}` · Right: `databases` · Errors: `database_failed`

### `database.trust_host`

Trusts an SSH server's key, as `unknown_host` told it: kept in `~/.ssh/known_hosts`, as `ssh` keeps it.

| Parameter | Type | |
|---|---|---|
| `host` | string | |
| `key` | string | |
| `port` | integer | |
| `project` | ProjectId | |

Result: `{}` · Right: `databases` · Errors: `database_failed`

### `database.set_writable`

Allows changing a database, or makes it read only again. Kept on this computer, for where the database is now: once its settings point elsewhere, it is read only again.

| Parameter | Type | |
|---|---|---|
| `connection` | string | |
| `project` | ProjectId | |
| `writable` | boolean | |

Result: `{}` · Right: `databases` · Errors: `database_failed`

### `database.commit`

Commits a transaction begun, ending it.

| Parameter | Type | |
|---|---|---|
| `project` | ProjectId | |
| `transaction` | integer | |

Result: `{}` · Right: `databases` · Errors: `database_failed`, `transaction_over`

### `database.rollback`

Rolls a transaction back, ending it.

| Parameter | Type | |
|---|---|---|
| `project` | ProjectId | |
| `transaction` | integer | |

Result: `{}` · Right: `databases` · Errors: `database_failed`, `transaction_over`

### `plugin.open_tab`

Opens a tab that shows a plugin's page, or shows the one that does already.

| Parameter | Type | |
|---|---|---|
| `plugin` | PluginId | |
| `project` | ProjectId | |
| `view` | string | Its id within the plugin. |

Result: Opened · Right: `plugins` · Errors: `not_found`

### `plugin.allow`

Allows a plugin what it asks for: `access`, as it was shown to the user. Refused if it asks for something else by now.

| Parameter | Type | |
|---|---|---|
| `access` | PluginAccess | |
| `plugin` | PluginId | |

Result: `{}` · Right: `plugins` · Errors: `not_found`, `plugin_refused`

### `plugin.enable`

Turns a plugin on or off.

| Parameter | Type | |
|---|---|---|
| `enabled` | boolean | |
| `plugin` | PluginId | |

Result: `{}` · Right: `plugins` · Errors: `not_found`

### `plugin.restart`

Starts a plugin again, also one that failed.

| Parameter | Type | |
|---|---|---|
| `plugin` | PluginId | |

Result: `{}` · Right: `plugins` · Errors: `not_found`

### `plugin.update`

Fetches the newest version of a plugin that floon keeps a copy of, and has it run instead. Where it asks for more than it was allowed, it waits for the user.

| Parameter | Type | |
|---|---|---|
| `plugin` | PluginId | |

Result: `{}` · Right: `plugins` · Errors: `not_found`, `plugin_refused`

### `plugin.look_for_updates`

Looks whether there are newer versions of the plugins now, as floon does by itself once a day. Answered once it knows.

Result: `{}` · Right: `plugins` · Errors: `plugin_refused`

### `plugin.remove`

Removes a plugin and what it kept. The folder of one used in place stays as it is.

| Parameter | Type | |
|---|---|---|
| `plugin` | PluginId | |

Result: `{}` · Right: `plugins` · Errors: `not_found`

### `plugin.set`

Sets one of a plugin's settings; without a value, back to its default.

| Parameter | Type | |
|---|---|---|
| `plugin` | PluginId | |
| `setting` | string | Its id. |
| `value` (optional) | PluginValue or null | |

Result: `{}` · Right: `plugins` · Errors: `not_found`, `plugin_refused`

### `plugin.watch_views`

Sets the plugins' views the client shows, in place of those before: it is told what they show (`plugin.view`), now and after every change.

| Parameter | Type | |
|---|---|---|
| `views` | PluginViewIn[] | |

Result: `{}` · Right: `plugins`

### `plugin.answer`

Answers what a plugin asks the user; without `values`, they cancelled. The first answer counts.

| Parameter | Type | |
|---|---|---|
| `question` | integer | |
| `values` (optional) | object or null | What they filled in, by field. |

Result: `{}` · Right: `plugins` · Errors: `not_found`, `plugin_refused`

### `plugin.tell_agents`

Whether the user's coding agents are told how to use the plugins: by a skill, a small file where each agent looks for them.

| Parameter | Type | |
|---|---|---|
| `tell` | boolean | |

Result: `{}` · Right: `plugins` · Errors: `plugin_refused`

### `plugin.add`

Adds a plugin. It runs once it is allowed what it asks for.

| Parameter | Type | |
|---|---|---|
| `source` | PluginSource | |
| `allow` (optional) | PluginAccess or null | What the user was shown that it asks for, and agreed to: it is allowed right away, unless it asks for more. |

Result: PluginAdded · Right: `plugins` · Errors: `not_a_folder`, `plugin_refused`

### `plugin.search`

Searches the public list of plugins. Without text, finds all. Where the list changed since, `Plugins.list` does, and a search finds what is new.

| Parameter | Type | |
|---|---|---|
| `text` | string | |

Result: PluginsFound · Right: `plugins` · Errors: `plugin_refused`

### `plugin.read_log`

Reads the end of what a plugin printed, and what floon had to say of it.

| Parameter | Type | |
|---|---|---|
| `plugin` | PluginId | |

Result: PluginLog · Right: `plugins` · Errors: `not_found`

### `plugin.run`

Runs a command of a plugin's; one that starts when it is used starts for it. Answered once the plugin is done with it.

| Parameter | Type | |
|---|---|---|
| `command` | string | Its id. |
| `plugin` | PluginId | |
| `file` (optional) | string or null | The file or folder. |
| `pane` (optional) | PaneId or null | The terminal. |
| `project` (optional) | ProjectId or null | The project it was chosen in. |
| `texts` (optional) | string[] | The texts it takes, in the order of its `takes`. |

Result: PluginRan · Right: `plugins` · Errors: `not_found`, `plugin_refused`, `plugin_failed`

### `plugin.act`

Does something the user chose in one of a plugin's views. Answered once the plugin is done with it.

| Parameter | Type | |
|---|---|---|
| `action` | string | As the plugin named it. |
| `plugin` | PluginId | |
| `project` | ProjectId | |
| `view` | string | Its id within the plugin. |
| `apart` (optional) | string or null | Names one of the client's own, beside the one that all others show: what is chosen in it changes nothing there. For a look from a script, say. |
| `before` (optional) | string or null | For a change of an `editor`'s text, the one that was changed. The plugin does nothing if it has another by now, and says so with `stale`. |
| `text` (optional) | string or null | What the user typed, for a field; the lines that are chosen, for a key that is about them. |

Result: PluginRan · Right: `plugins` · Errors: `not_found`, `plugin_refused`, `plugin_failed`

### `sync.continue`

Continues `version` of the project's sessions here: brings it up to date and opens it in a new tab.

| Parameter | Type | |
|---|---|---|
| `project` | ProjectId | |
| `version` | string | |

Result: Opened · Right: `sync` · Errors: `not_found`, `cannot_start`

### `sync.set_project`

Sets how the agent sessions of a project sync, unless one is set on its own (`sync.set`).

| Parameter | Type | |
|---|---|---|
| `mode` | SyncMode | |
| `project` | ProjectId | |

Result: `{}` · Right: `sync` · Errors: `not_found`

### `sync.set`

Sets how the agent session in `pane` syncs after each turn; off, what was synced stays. Turned on, it syncs at once. From floon's own interface only, as are the other sync commands.

| Parameter | Type | |
|---|---|---|
| `mode` | SyncMode | |
| `pane` | PaneId | |

Result: `{}` · Right: `sync` · Errors: `no_agent`

### `sync.now`

Syncs the agent session in `pane` now, and pushes it at once.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |

Result: `{}` · Right: `sync` · Errors: `no_agent`

### `sync.list`

Lists the versions on the projects' remotes again, now.

Result: `{}` · Right: `sync`

### `workspace.rename`

Names a project, a tab or a pane.

| Parameter | Type | |
|---|---|---|
| `name` | string | |
| `target` | Target | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `view.select_project`

Shows a project.

| Parameter | Type | |
|---|---|---|
| `project` | ProjectId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `view.select_tab`

Shows a tab.

| Parameter | Type | |
|---|---|---|
| `tab` | TabId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `view.preview_tab`

Shows a tab while the user looks through the tabs, without counting it as shown; `view.select_tab` chooses one.

| Parameter | Type | |
|---|---|---|
| `tab` | TabId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `view.focus_pane`

Gives a pane of the tab shown the focus.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `view.reveal_pane`

Focuses a pane and unfolds its project, to jump there from elsewhere.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `view.set_project_expanded`

Unfolds or folds a project in the sidebar.

| Parameter | Type | |
|---|---|---|
| `expanded` | boolean | |
| `project` | ProjectId | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `view.set_all_expanded`

Expands or collapses every project.

| Parameter | Type | |
|---|---|---|
| `expanded` | boolean | |

Result: `{}` · Right: `workspace`

### `view.set_folder_expanded`

Unfolds or folds a folder in the file browser.

| Parameter | Type | |
|---|---|---|
| `expanded` | boolean | |
| `folder` | string | |

Result: `{}` · Right: `workspace` · Errors: `not_found`

### `view.reset_folders`

Folds every folder of the file browser back to how it starts.

Result: `{}` · Right: `workspace`

### `view.group_changes_by_folder`

Lists the git panel's changed files in their folders, or plainly.

| Parameter | Type | |
|---|---|---|
| `by_folder` | boolean | |

Result: `{}` · Right: `workspace`

### `view.set_hiding`

Hides the projects marked hideable, or shows them again. Hidden projects keep running; the agents waiting in them are not counted until they show.

| Parameter | Type | |
|---|---|---|
| `hiding` | boolean | |

Result: `{}` · Right: `workspace`

### `view.open_panel`

Opens a panel in the sidebars, or moves it there, and shows it: among the tabs of its area, and its sidebar. Without a place it stays where it is, or comes below the others on the right.

| Parameter | Type | |
|---|---|---|
| `panel` | Panel | |
| `place` (optional) | PanelPlace or null | |

Result: `{}` · Right: `workspace`

### `view.close_panel`

Closes a panel, and its area if it was the only one there.

| Parameter | Type | |
|---|---|---|
| `panel` | Panel | |

Result: `{}` · Right: `workspace`

### `view.resize_panels`

Makes areas of the sidebars as high as these.

| Parameter | Type | |
|---|---|---|
| `areas` | AreaHeight[] | |

Result: `{}` · Right: `workspace`

### `view.use_panels_everywhere`

Gives every project the panels that show now, where they are and as they are. From then on each project changes on its own again.

Result: `{}` · Right: `workspace`

### `view.bring_back_panels`

Gives the other projects back the panels they had before that.

Result: `{}` · Right: `workspace`

### `view.set_sidebar`

Shows a sidebar or folds it, and makes it wider or narrower.

| Parameter | Type | |
|---|---|---|
| `side` | SidebarSide | |
| `open` (optional) | boolean or null | |
| `width` (optional) | integer or null | |

Result: `{}` · Right: `workspace`

### `view.use_plugin`

Remembers what the user opened or ran of a plugin, to offer it first.

| Parameter | Type | |
|---|---|---|
| `used` | PluginUse | |

Result: `{}` · Right: `workspace`

### `terminal.input`

Input for the terminal of a pane.

| Parameter | Type | |
|---|---|---|
| `input` | PaneInput | |
| `pane` | PaneId | |

Result: `{}` · Right: `terminals` · Errors: `not_found`

### `terminal.watch`

The panes whose screens the client shows: floon tells each now and whenever it changes, in `terminal.screen`, and stops for those not named any more.

| Parameter | Type | |
|---|---|---|
| `panes` | PaneId[] | |

Result: `{}` · Right: `terminals.read`

### `agent.prompt`

Writes a prompt to the agent in a pane and sends it off, as that agent takes one. An agent at work takes it after its turn.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |
| `text` | string | |
| `attachments` (optional) | Attachment[] | Files that come with it, such as photos, from a client that has them where floon cannot read them: floon keeps them, and the prompt names them where the agent reads them. |

Result: `{}` · Right: `agents` · Errors: `no_agent`, `cannot_change_file`

### `agent.answer`

Answers the question the agent in a pane asks. Refused when the agent no longer asks `question`, a `Question.id`.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |
| `question` | string | |
| `chosen` (optional) | integer[] | The options chosen, by their place in `Question.options`: one, or more where `Question.several` may be. |
| `own_answer` (optional) | string or null | The answer the user wrote, where `Question.own_answer` may be given. |

Result: `{}` · Right: `agents` · Errors: `no_agent`, `question_gone`, `not_found`

### `agent.interrupt`

Stops the turn of the agent in a pane, as the user would.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |

Result: `{}` · Right: `agents` · Errors: `no_agent`

### `agent.set_model`

Has the agent in a pane go on with `model` and `effort`, ones of `agent.models`, as the user would choose them there. Where the agent would read the whole conversation again for it, slower and with more tokens, it is refused with `needs_confirmation` until sent again with `confirmed`. Some agents keep the choice for their new sessions too.

| Parameter | Type | |
|---|---|---|
| `model` | string | |
| `pane` | PaneId | |
| `confirmed` (optional) | boolean | The user knows that the conversation is read again. |
| `effort` (optional) | string or null | The effort; without it, the agent's own for the model. |

Result: `{}` · Right: `agents` · Errors: `no_agent`, `not_found`, `needs_confirmation`, `cannot_start`

### `agent.show_prompt`

Scrolls the terminal of the agent in a pane so that one of the user's prompts is at its top, or as far up as it goes, and answers once it shows. Not found when the terminal has no such prompt (any more).

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |
| `prompt` | PromptSought | |

Result: `{}` · Right: `agents.read` · Errors: `not_found`, `no_agent`

### `agent.stop_seeking`

Ends what `agent.show_prompt` began in a pane while it takes long, as `seeking` on its screen says: the terminal goes to its end. Does nothing once the prompt shows.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |

Result: `{}` · Right: `agents.read` · Errors: `no_agent`

### `agent.watch`

The panes whose agents' conversations the sender shows: the engine sends each now and whenever it goes on, in `agent.conversation`, and stops for those not named any more.

| Parameter | Type | |
|---|---|---|
| `panes` | PaneId[] | |

Result: `{}` · Right: `agents.read`

### `agent.read_earlier`

Reads the entries of the conversation in `pane` that came before the entry `before`, as many as floon sends at once. Only for a pane the sender watches (`agent.watch`), while its agent works on `session`.

| Parameter | Type | |
|---|---|---|
| `before` | string | |
| `pane` | PaneId | |
| `session` | string | |

Result: Earlier · Right: `agents.read` · Errors: `not_found`

### `agent.read_image`

Reads image `index` of what the tool call `tool` returned, as the agent saw it (a screenshot it took, a picture it opened). Only for a pane the sender watches, while its agent works on `session`.

| Parameter | Type | |
|---|---|---|
| `index` | integer | |
| `pane` | PaneId | |
| `session` | string | |
| `tool` | string | |

Result: ImageData · Right: `agents.read` · Errors: `not_found`

### `agent.read_work`

Reads what the agent did in a saved session of `project`, one of `agent.sessions`: when it worked, with which tokens, and what was committed meanwhile. Asked again, it reads only what came since; ask again once the session's `updated` changed.

| Parameter | Type | |
|---|---|---|
| `agent` | AgentKind | |
| `project` | ProjectId | |
| `session` | string | |

Result: SessionWork · Right: `agents.read` · Errors: `not_found`

### `agent.price_tokens`

What `tokens` of `agent` cost at list prices, as `agent.read_work` prices them now: for tokens read before, or before floon knew the prices.

| Parameter | Type | |
|---|---|---|
| `agent` | AgentKind | |
| `tokens` | WorkTokens[] | |

Result: TokenCosts · Right: `agents.read`

### `agent.models`

The models the agent in a pane offers, with their efforts, and the one its session uses. The agent may take a few seconds to tell.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |

Result: AgentModels · Right: `agents.read` · Errors: `no_agent`, `cannot_start`

### `agent.read_attachment`

Reads a file that came with a prompt, a `PromptFile.id`. Only from paired devices, and only while floon keeps it.

| Parameter | Type | |
|---|---|---|
| `file` | string | |

Result: FileData · Right: `agents.read` · Errors: `not_found`

### `notifications.set`

How floon reaches a paired device while its app is not open: said on connecting and whenever the app goes to the background or comes back. While it is away or not connected, `agent.attention` becomes a push notification to `push`, sealed to the device's key.

| Parameter | Type | |
|---|---|---|
| `away` | boolean | The app is in the background: what it would show, it would show as a notification. |
| `push` (optional) | PushAddress or null | Where the device's push service reaches it; none to have no notifications, e.g. as the user did not allow them. |

Result: `{}` · Right: `agents`

### `files.watch`

The folders whose entries the sender shows: the engine lists them now and again whenever they change, in `files.folder`, and stops watching those not named any more.

| Parameter | Type | |
|---|---|---|
| `folders` | string[] | |

Result: `{}` · Right: `files.read`

### `files.create_file`

Creates an empty file, and the folders leading to it. Fails if it exists.

| Parameter | Type | |
|---|---|---|
| `path` | string | |

Result: `{}` · Right: `files` · Errors: `cannot_change_file`

### `files.create_folder`

Creates a folder, and the folders leading to it. Fails if it exists.

| Parameter | Type | |
|---|---|---|
| `path` | string | |

Result: `{}` · Right: `files` · Errors: `cannot_change_file`

### `files.rename`

Renames or moves a file or folder. Fails if `to` exists, instead of replacing it.

| Parameter | Type | |
|---|---|---|
| `from` | string | |
| `to` | string | |

Result: `{}` · Right: `files` · Errors: `cannot_change_file`

### `files.trash`

Moves a file or folder to the trash, where it can be restored from.

| Parameter | Type | |
|---|---|---|
| `path` | string | |

Result: `{}` · Right: `files` · Errors: `cannot_change_file`

### `files.find`

Finds files and folders in `roots` (and below) whose path matches `query`. Only the latest query is answered.

| Parameter | Type | |
|---|---|---|
| `query` | string | |
| `roots` | string[] | |

Result: Found · Right: `files.read` · Errors: `cancelled`

### `screenshot.dismiss`

Takes a screenshot off the list; the file stays.

| Parameter | Type | |
|---|---|---|
| `path` | string | |

Result: `{}` · Right: `screenshots`

### `screenshot.clear`

Empties the list of screenshots; the files stay.

Result: `{}` · Right: `screenshots`

### `sharing.cancel_invite`

Closes an invite before it expires.

| Parameter | Type | |
|---|---|---|
| `invite` | InviteId | |

Result: `{}` · Right: `sharing`

### `sharing.allow`

Answers what waits: lets them join, or write.

| Parameter | Type | |
|---|---|---|
| `ask` | AskId | |

Result: `{}` · Right: `sharing` · Errors: `not_found`

### `sharing.deny`

Answers what waits with no.

| Parameter | Type | |
|---|---|---|
| `ask` | AskId | |

Result: `{}` · Right: `sharing` · Errors: `not_found`

### `sharing.give_writing`

Lets a guest write to `pane`, instead of whoever did.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |
| `person` | PersonId | |

Result: `{}` · Right: `sharing` · Errors: `not_found`

### `sharing.take_writing`

Lets no guest write to `pane`.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |

Result: `{}` · Right: `sharing` · Errors: `not_found`

### `sharing.remove_guest`

Takes a guest out of `pane`.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |
| `person` | PersonId | |

Result: `{}` · Right: `sharing` · Errors: `not_found`

### `sharing.stop`

Takes every guest out of `pane` and closes its invites.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |

Result: `{}` · Right: `sharing` · Errors: `not_found`

### `sharing.share_web_app`

Lets the guests of `pane` open its project's web app, or not.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |
| `shared` | boolean | |

Result: `{}` · Right: `sharing` · Errors: `not_found`

### `sharing.ask_to_write`

A guest asks the owner to let them write to `pane`.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |

Result: `{}` · Right: `sharing`

### `sharing.give_back_writing`

A guest stops writing to `pane`.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |

Result: `{}` · Right: `sharing` · Errors: `not_found`

### `sharing.leave`

A guest leaves `pane`.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |

Result: `{}` · Right: `sharing` · Errors: `not_found`

### `sharing.invite`

Opens an invite to join `pane`, for `INVITE_FOR`, or keeps the open one that long again. Its link comes with `sharing.changed`. Only a pane running an agent is shared; its share ends when its agent ends, and a guest reaches it only while one runs there (see `SharedSession::waiting_for_agent`).

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |

Result: Invited · Right: `sharing` · Errors: `not_found`, `no_agent`

### `device.pair`

Opens an invite to pair a device, in place of an earlier one.

Result: `{}` · Right: `devices`

### `device.stop_pairing`

Closes the invite, and denies a device that waits.

Result: `{}` · Right: `devices`

### `device.answer`

Allows the device that asks, or not.

| Parameter | Type | |
|---|---|---|
| `allow` | boolean | |

Result: `{}` · Right: `devices`

### `device.remove`

Removes a paired device: it can no longer reach floon.

| Parameter | Type | |
|---|---|---|
| `device` | DeviceId | |

Result: `{}` · Right: `devices`

### `device.pause`

Disconnects a paired device and keeps it out, or lets it in again; either way it stays paired.

| Parameter | Type | |
|---|---|---|
| `device` | DeviceId | |
| `paused` | boolean | |

Result: `{}` · Right: `devices`

### `visit.join`

Asks to join the session of `link`, going by `name`, in place of a join under way.

| Parameter | Type | |
|---|---|---|
| `link` | string | |
| `name` | string | |

Result: `{}` · Right: `visits`

### `visit.cancel_join`

Cancels the join under way, or forgets why it failed.

Result: `{}` · Right: `visits`

### `visit.pair`

Pairs this computer with the floon whose pairing link is `link`: it becomes one of that floon's devices, and is given its sync key.

| Parameter | Type | |
|---|---|---|
| `link` | string | |

Result: `{}` · Right: `visits`

### `visit.close_pairing`

Stops pairing, or forgets how it ended.

Result: `{}` · Right: `visits`

### `visit.send`

Has `floon` carry out `command`, as far as it lets a guest.

| Parameter | Type | |
|---|---|---|
| `command` | Command | |
| `floon` | FloonId | |

Result: `{}` · Right: `visits`

### `visit.watch_screens`

Watches the screens of `panes` of `floon`, and of no others.

| Parameter | Type | |
|---|---|---|
| `floon` | FloonId | |
| `panes` | PaneId[] | |

Result: `{}` · Right: `visits`

### `update.check`

Looks for a new version, and installs it. Nothing while floon looks for one already.

Result: `{}` · Right: `host`

### `ui.show`

Sets what one of the plugin's views shows, in place of what it showed. Which show now, `ui.shown` tells; for others it counts for nothing.

| Parameter | Type | |
|---|---|---|
| `content` | PluginContent | |
| `project` | ProjectId | |
| `view` | string | Its id. |
| `apart` (optional) | string or null | As `ui.shown` told it. |

Result: `{}` · Right: `ui` · Errors: `not_found`, `plugin_refused`

### `ui.set_marks`

Sets all marks of the plugin's, in place of those it had.

| Parameter | Type | |
|---|---|---|
| `marks` | PluginMark[] | |

Result: `{}` · Right: `ui` · Errors: `plugin_refused`

### `ui.notify`

Tells the user something, in one line that goes away by itself.

| Parameter | Type | |
|---|---|---|
| `message` | string | |
| `tone` (optional) | PluginTone | |

Result: `{}` · Right: `ui`

### `ui.ask`

Asks the user something. Answered once they did, however long that takes.

| Parameter | Type | |
|---|---|---|
| `title` | string | The question, e.g. `Merge #12?` |
| `confirm` (optional) | string or null | What yes is called, e.g. `Merge`. |
| `fields` (optional) | PluginField[] | What the user fills in; none for a plain yes or no. |
| `text` (optional) | string or null | More about it. |

Result: PluginAnswered · Right: `ui` · Errors: `plugin_refused`

### `window.use`

How the user is at the sender's window.

| Parameter | Type | |
|---|---|---|
| `change` | WindowUse | |

Result: `{}` · Right: `host`

### `floon.stop`

Save the workspace and stop all terminals.

Result: `{}` · Right: `host`

### `account.fetch`

Makes a request to one of the hosts the plugin's manifest names under `accounts`, or to its `api.`, signed in as git is there. Where git has no sign-in, it is made without one. The user is asked before any but a `GET` or `HEAD`, however long that takes.

| Parameter | Type | |
|---|---|---|
| `url` | string | Where, e.g. `https://api.github.com/user/repos`. |
| `body` (optional) | string or null | |
| `headers` (optional) | object | What to say along, but for who asks: that is for floon. |
| `method` (optional) | string or null | `GET` where it is left out. |
| `why` (optional) | string or null | What it does, for the user who is asked, e.g. `Run the failed jobs of CI again`. |

Result: Fetched · Right: `ui` · Errors: `plugin_refused`, `unreachable`, `declined`

### `disk.check_folder`

Whether `folder`, as typed, can be a project's: `~` is the home folder.

| Parameter | Type | |
|---|---|---|
| `folder` | string | |

Result: CheckedFolder · Right: `disk` · Errors: `not_a_folder`

### `disk.create_folder`

Makes `folder`, as typed, and those it is in, unless it is there: `~` is the home folder.

| Parameter | Type | |
|---|---|---|
| `folder` | string | |

Result: CheckedFolder · Right: `disk` · Errors: `cannot_change_file`

### `disk.find_folders`

Folders `typed` may mean, for a project to be in: a part of a name, or a path, whose folders are told as it is typed. For nothing typed, those worked in lately that are no projects yet.

| Parameter | Type | |
|---|---|---|
| `typed` | string | |

Result: FoundFolders · Right: `disk`

### `disk.inspect_file`

Whether the file at `path` is text.

| Parameter | Type | |
|---|---|---|
| `path` | string | |

Result: InspectedFile · Right: `disk`

### `disk.read_screenshot`

The screenshot at `path`, one of those listed, scaled to fit in `width` × `height` pixels.

| Parameter | Type | |
|---|---|---|
| `height` | integer | |
| `path` | string | |
| `width` | integer | |

Result: Picture · Right: `disk` · Errors: `cannot_read_file`

### `git.check_update`

Fetches, then checks whether and how the branch can be updated with what came in.

| Parameter | Type | |
|---|---|---|
| `repository` | string | |

Result: UpdateCheck · Right: `git` · Errors: `git_refused`, `git_failed`

### `git.check_push`

Checks what pushing would send.

| Parameter | Type | |
|---|---|---|
| `repository` | string | |

Result: PushCheck · Right: `git` · Errors: `git_refused`, `git_failed`

### `git.check_switch`

Checks what switching to `branch` does: a local branch, or with `remote` a remote's (e.g. `origin/dev`), which gets a local branch.

| Parameter | Type | |
|---|---|---|
| `branch` | string | |
| `remote` | boolean | |
| `repository` | string | |

Result: SwitchCheck · Right: `git` · Errors: `git_refused`, `git_failed`

### `git.check_delete_branch`

Checks what deleting the local branch `branch` does.

| Parameter | Type | |
|---|---|---|
| `branch` | string | |
| `repository` | string | |

Result: DeleteCheck · Right: `git` · Errors: `git_refused`, `git_failed`

### `git.update`

Brings in the incoming commits, as checked.

| Parameter | Type | |
|---|---|---|
| `plan` | UpdatePlan | |

Result: GitDone · Right: `git` · Errors: `git_refused`, `git_failed`

### `git.commit`

Commits `files` (changed files of `repository`, by absolute path) as they are on disk, with `message`; other changes, staged or not, stay as they are.

| Parameter | Type | |
|---|---|---|
| `files` | string[] | |
| `message` | string | |
| `repository` | string | |

Result: GitDone · Right: `git` · Errors: `git_refused`, `git_failed`

### `git.push`

Pushes, as checked. Never forced.

| Parameter | Type | |
|---|---|---|
| `plan` | PushPlan | |

Result: GitDone · Right: `git` · Errors: `git_refused`, `git_failed`

### `git.switch`

Switches, as checked.

| Parameter | Type | |
|---|---|---|
| `plan` | SwitchPlan | |

Result: GitDone · Right: `git` · Errors: `git_refused`, `git_failed`

### `git.create_branch`

Makes a branch `name` from the commit checked out, and switches to it; uncommitted changes come along.

| Parameter | Type | |
|---|---|---|
| `name` | string | |
| `repository` | string | |

Result: GitDone · Right: `git` · Errors: `git_refused`, `git_failed`

### `git.delete_branch`

Deletes a branch, as checked.

| Parameter | Type | |
|---|---|---|
| `plan` | DeletePlan | |

Result: GitDone · Right: `git` · Errors: `git_refused`, `git_failed`

### `git.branches`

The branches; with `fetch`, after fetching every remote.

| Parameter | Type | |
|---|---|---|
| `fetch` | boolean | |
| `repository` | string | |

Result: Branches · Right: `git` · Errors: `git_failed`

### `git.history`

The commits of `branch`, a local branch or with `remote` a remote's, or without one of the commit checked out.

| Parameter | Type | |
|---|---|---|
| `repository` | string | |
| `branch` (optional) | string or null | |
| `remote` (optional) | boolean | |

Result: History · Right: `git.read` · Errors: `git_failed`

### `git.incoming`

The commits an update would bring in, as of the last fetch: those of the upstream the branch checked out lacks.

| Parameter | Type | |
|---|---|---|
| `repository` | string | |

Result: History · Right: `git.read` · Errors: `git_failed`

### `git.outgoing`

The commits a push would send, as of the last fetch: those of the branch checked out its upstream lacks, also while a push has to wait for an update. Only shows them.

| Parameter | Type | |
|---|---|---|
| `repository` | string | |

Result: History · Right: `git.read` · Errors: `git_failed`

### `git.describe`

What is checked out in the repository a folder is in, and where its remotes are.

| Parameter | Type | |
|---|---|---|
| `repository` | string | The repository, or a folder in it. |

Result: Described · Right: `git.read` · Errors: `git_failed`

### `git.diff`

The changes of a file.

| Parameter | Type | |
|---|---|---|
| `source` | DiffSource | |

Result: FileDiff · Right: `git.read` · Errors: `git_failed`

### `git.commit_files`

The files a commit changed, or the commits from `since` up to it together.

| Parameter | Type | |
|---|---|---|
| `commit` | string | |
| `repository` | string | |
| `since` (optional) | string or null | |

Result: CommitFiles · Right: `git.read` · Errors: `git_failed`

## Each event

### `terminal.screen`

The screen of a pane watched (`terminal.watch`): all of it first, then what changed. For devices a few times a second at most.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |
| `update` | ScreenUpdate | |

### `visit.screen`

The screen of a session of another floon the user joined, while an interface watches it; none once it is no longer watched.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |
| `update` (optional) | ScreenUpdate or null | |

### `project.preview_refused`

A page of the project's web app, opened on this device, reached for a server on floon's computer that the project does not allow: a Vite dev server or a WebSocket server not named in its settings. Told once per origin and connection, again if it was allowed and is taken back; not for servers that control the computer or hold its data, such as Docker or a database, which are allowed in floon only.

| Parameter | Type | |
|---|---|---|
| `origin` | string | |
| `project` | ProjectId | |

### `plugin.settings`

For a plugin: what its settings are, by id; those with neither a value nor a default are left out. Told once it is connected, and whenever the user changes one.

| Parameter | Type | |
|---|---|---|
| `settings` | object | |

### `ui.shown`

For a plugin: which of its views show now, in any interface; it says with `ui.show` what they show. Told whenever that changes, and once it is connected if any does.

| Parameter | Type | |
|---|---|---|
| `views` | ShownView[] | |

### `workspace.changed`

The workspace or the receiver's view of it changed; carries both, complete, so that they never disagree.

| Parameter | Type | |
|---|---|---|
| `view` | View | |
| `workspace` | Workspace | |

Subscribed to with `events.subscribe` · Right: `workspace.read`

### `workspace.activity`

Programs in panes started or stopped.

| Parameter | Type | |
|---|---|---|
| `activity` | Activity | |

Subscribed to with `events.subscribe` · Right: `workspace.read`

### `workspace.overview`

What the receiver shows, worked out: each pane's and tab's status and label, the agents waiting, the projects shown. Sent to clients in other processes whenever it changes, so that none works it out itself; floon's own interface asks a `Snapshot`.

| Parameter | Type | |
|---|---|---|
| `overview` | Overview | |

Subscribed to with `events.subscribe` · Right: `workspace.read`

### `workspace.focus`

The terminal the user looks at in each project, in floon's own interface: the one with the focus in the tab shown, or the last one that was, while that tab has none. None for a project without terminals. For what goes with a terminal, such as a plugin's panel.

| Parameter | Type | |
|---|---|---|
| `panes` | object | |

Subscribed to with `events.subscribe` · Right: `workspace.read`

### `agent.attention`

An agent in a project the receiver shows started to wait for the user, or finished a long turn: worth a notification.

| Parameter | Type | |
|---|---|---|
| `attention` | Attention | |
| `pane` | PaneId | |

Subscribed to with `events.subscribe` · Right: `agents.read`

### `files.folder`

What a watched folder contains, first and after every change.

| Parameter | Type | |
|---|---|---|
| `folder` | Folder | |
| `path` | string | |

### `git.status`

What git says about the repository with the work tree `path`, one that watched folders are in; first and after every change.

| Parameter | Type | |
|---|---|---|
| `path` | string | |
| `status` | GitStatus | |

### `files.found`

What the client's latest `files.find` found so far, again as the folders were read further: until it is no longer `indexing`.

| Parameter | Type | |
|---|---|---|
| `found` | Found | |
| `query` | string | |
| `roots` | string[] | |

### `database.edits`

The changes held for the table that `tab` shows, not submitted yet: first, and after another interface changed or submitted them; to clients that may use databases.

| Parameter | Type | |
|---|---|---|
| `edits` | Edits | |
| `tab` | TabId | |

Subscribed to with `events.subscribe` · Right: `databases`

### `git.busy`

The repositories where a git operation runs, and which; sent to all whenever it changes. Another one there waits until it ends.

| Parameter | Type | |
|---|---|---|
| `busy` | object | |

Subscribed to with `events.subscribe` · Right: `git.read`

### `screenshot.changed`

The screenshots taken since floon started, the latest first; sent after every change.

| Parameter | Type | |
|---|---|---|
| `screenshots` | Screenshot[] | |

Subscribed to with `events.subscribe` · Right: `screenshots`

### `agent.conversation`

The conversation of the agent in a pane the receiver watches (`agent.watch`): all of it first, then what changed. No `update` when there is none to show: no agent runs there, its session is not known yet, or floon cannot read its agent's conversations.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |
| `update` (optional) | ConversationUpdate or null | |

### `agent.sessions`

Saved agent sessions changed.

| Parameter | Type | |
|---|---|---|
| `sessions` | AgentSessions | |

Subscribed to with `events.subscribe` · Right: `agents.read`

### `floon.failed`

Something floon did on its own failed, such as saving the workspace.

| Parameter | Type | |
|---|---|---|
| `code` | ErrorCode | |
| `message` | string | Says what went wrong, for people. |

Subscribed to with `events.subscribe`

### `floon.problem`

Something went wrong as floon started, e.g. the saved workspace was unusable; to its own interfaces, on connecting.

| Parameter | Type | |
|---|---|---|
| `message` | string | |

Subscribed to with `events.subscribe` · Right: `host`

### `sharing.changed`

The open invites, what waits for the owner, and who of the guests is connected; to the owner's clients, first and after every change. Who is in which session is in the workspace, with each pane.

| Parameter | Type | |
|---|---|---|
| `asks` | Ask[] | |
| `invites` | Invite[] | |
| `presence` | Presence | |

Subscribed to with `events.subscribe` · Right: `sharing`

### `sharing.joined`

The owner answered a join: `person` joined, or none for no.

| Parameter | Type | |
|---|---|---|
| `ask` | AskId | |
| `person` (optional) | PersonId or null | |

Subscribed to with `events.subscribe` · Right: `sharing`

### `sharing.shared`

The sessions shared with the receiver, a guest; first and after every change. The only view of floon a guest has.

| Parameter | Type | |
|---|---|---|
| `sessions` | SharedSession[] | |

Subscribed to with `events.subscribe` · Right: `sharing`

### `sharing.unshared`

The receiver, a guest, is no longer in `pane`. Told without a subscription, as `sharing.shared` is.

| Parameter | Type | |
|---|---|---|
| `pane` | PaneId | |
| `why` | Unshare | |

Subscribed to with `events.subscribe` · Right: `sharing`

### `sync.changed`

What syncs, and the versions to continue; to floon's own interface, first and after every change.

| Parameter | Type | |
|---|---|---|
| `sync` | SyncState | |

Subscribed to with `events.subscribe` · Right: `sync`

### `device.changed`

The user's own devices; to clients that may manage them, first and after every change.

| Parameter | Type | |
|---|---|---|
| `devices` | Devices | |

Subscribed to with `events.subscribe` · Right: `devices`

### `visit.changed`

Others' floons the user joined; to clients that may join them, first and after every change.

| Parameter | Type | |
|---|---|---|
| `visits` | Visits | |

Subscribed to with `events.subscribe` · Right: `visits`

### `update.changed`

How looking for a new version of floon goes; to floon's own interface, first and after every change.

| Parameter | Type | |
|---|---|---|
| `updates` | Updates | |

Subscribed to with `events.subscribe` · Right: `host`

### `plugin.changed`

The user's plugins, and how they are; to clients that may manage them, first and after every change.

| Parameter | Type | |
|---|---|---|
| `plugins` | Plugins | |

Subscribed to with `events.subscribe` · Right: `plugins`

### `plugin.view`

What a plugin's view shows; to clients that watch it, first and after every change.

| Parameter | Type | |
|---|---|---|
| `content` | PluginContent | |
| `plugin` | PluginId | |
| `project` | ProjectId | |
| `view` | string | Its id within the plugin. |
| `apart` (optional) | string or null | Names one of the client's own, beside the one that all others show: what is chosen in it changes nothing there. For a look from a script, say. |

### `plugin.notice`

A plugin tells the user something, in one line that goes away by itself.

| Parameter | Type | |
|---|---|---|
| `message` | string | |
| `plugin` | PluginId | |
| `tone` | PluginTone | |

Subscribed to with `events.subscribe` · Right: `plugins`

### `floon.stopped`

All terminals are stopped and the workspace and view are saved.

## Each request to plugins

### `command.run`

Run a command of the plugin's, which the user chose.

| Parameter | Type | |
|---|---|---|
| `command` | string | Its id. |
| `file` (optional) | string or null | The file or folder. |
| `pane` (optional) | PaneId or null | The terminal. |
| `project` (optional) | ProjectId or null | The project it was chosen in. |
| `texts` (optional) | string[] | The texts it takes, in the order of its `takes`. |

Result: PluginRan

### `ui.act`

Do what the user chose in one of the plugin's views.

| Parameter | Type | |
|---|---|---|
| `action` | string | As the plugin named it. |
| `project` | ProjectId | |
| `view` | string | Its id. |
| `apart` (optional) | string or null | As `ui.shown` told it. |
| `before` (optional) | string or null | For a change of an `editor`'s text, the one that was changed. If that is no longer what it says, nothing is to be done but to answer `stale`. |
| `text` (optional) | string or null | What the user typed, for a field; the lines that are chosen, for a key that is about them. |

Result: PluginRan
