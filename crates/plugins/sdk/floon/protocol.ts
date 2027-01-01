// Made from crates/protocol/schema/openrpc.json by tests/types.rs: do not edit.

/** The version of floon's protocol. */
export const PROTOCOL_VERSION = 3;

/** What floon does when asked, by method. */
export interface Methods {
  /**
   * Says who connects: the first request, and only the first.
   * Fails with `unsupported_protocol`, `window_open`.
   */
  "initialize": { params: {
    client: Program;
    /** The version of the protocol the client speaks. */
    protocol: number;
    /**
     * The client is the window that shows the workspace on this computer:
     * its view is saved, and it is told the screens its view shows without
     * asking, those of a tab it chose before the event that shows it.
     * There is one at a time.
     */
    window?: boolean;
  }; result: Initialized };
  /** Chooses the events floon tells the client, in place of those chosen before; none until then. Of each one new to it, it is told at once how things are, before the answer, which names those it has the right to. */
  "events.subscribe": { params: {
    events: Array<Topic>;
  }; result: Subscribed };
  /**
   * Creates a project for the folder `root`, with a tab, and shows it. Named after its folder unless `name` says otherwise.
   * Needs the right `workspace`.
   * Fails with `not_a_folder`, `cannot_start`.
   */
  "project.create": { params: {
    name?: string | null;
    root: string;
  }; result: Opened };
  /**
   * Closes a project with all that runs in it. Its folder stays.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "project.remove": { params: {
    project: ProjectId;
  }; result: Done };
  /**
   * Moves a project to `index` among the projects, counted without it.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "project.move": { params: {
    index: number;
    project: ProjectId;
  }; result: Done };
  /**
   * Gives a project another color.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "project.set_color": { params: {
    color: ProjectColor;
    project: ProjectId;
  }; result: Done };
  /**
   * Marks a project to be hidden, or not, while projects are hidden; see `view.set_hiding`.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "project.set_hideable": { params: {
    hideable: boolean;
    project: ProjectId;
  }; result: Done };
  /**
   * Sets a project's web app, for devices to open, or turns it off; without `preview`, it is forgotten. Connections open to it end at once.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "project.set_preview": { params: {
    preview?: Preview | null;
    project: ProjectId;
  }; result: Done };
  /**
   * Moves a project to another folder, e.g. after its folder was renamed: new tabs start there, the tools and saved sessions follow; open terminals stay where they are. Refused unless `root` is a folder.
   * Needs the right `workspace`.
   * Fails with `not_found`, `not_a_folder`.
   */
  "project.set_root": { params: {
    project: ProjectId;
    root: string;
  }; result: Done };
  /**
   * Lets the pages of a project's web app reach `origin` too, as when one reached for it (`project.preview_refused`). Refused for a project without a web app, and for a server that controls the computer or holds its data, such as Docker or a database, which only floon allows.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "project.allow_preview_origin": { params: {
    origin: string;
    project: ProjectId;
  }; result: Done };
  /**
   * Opens a tab in the project: a shell, or one that starts an agent or continues an agent's session. A session open in a tab already is focused there instead.
   * Needs the right `workspace`.
   * Fails with `not_found`, `cannot_start`.
   */
  "tab.create": { params: {
    /** Where the tab starts; the project's folder if not given. */
    cwd?: string | null;
    launch?: Launch | null;
    project: ProjectId;
  }; result: Opened };
  /**
   * Closes a tab with all that runs in it.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "tab.close": { params: {
    tab: TabId;
  }; result: Done };
  /**
   * Moves a tab to `index` among its project's tabs, counted without it: 0 makes it the first; past the end, the last.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "tab.move": { params: {
    index: number;
    tab: TabId;
  }; result: Done };
  /**
   * Moves the divider of a split.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "tab.resize_split": { params: {
    path: Array<Branch>;
    ratio: number;
    tab: TabId;
  }; result: Done };
  /**
   * Splits `pane`; the new pane runs `launch` if given.
   * Needs the right `workspace`.
   * Fails with `not_found`, `cannot_start`.
   */
  "pane.split": { params: {
    axis: Axis;
    launch?: Launch | null;
    pane: PaneId;
  }; result: Opened };
  /**
   * Closes a pane with what runs in it.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "pane.close": { params: {
    pane: PaneId;
  }; result: Done };
  /**
   * Opens a tab that shows a database's table or console, or shows the one that does already.
   * Needs the right `databases`.
   * Fails with `not_found`.
   */
  "database.open_sheet": { params: {
    project: ProjectId;
    sheet: Sheet;
  }; result: Opened };
  /**
   * The databases of the project: the one its `.env` names, if any, and those saved for it.
   * Needs the right `databases.read`.
   * Fails with `database_failed`.
   */
  "database.connections": { params: {
    project: ProjectId;
  }; result: DatabaseConnections };
  /**
   * The tables of a database.
   * Needs the right `databases.read`.
   * Fails with `database_failed`, `unknown_host`.
   */
  "database.tables": { params: {
    connection: string;
    project: ProjectId;
  }; result: DatabaseTables };
  /**
   * The columns of a table.
   * Needs the right `databases.read`.
   * Fails with `database_failed`, `unknown_host`.
   */
  "database.columns": { params: {
    connection: string;
    project: ProjectId;
    table: string;
  }; result: DatabaseColumns };
  /**
   * The size of a table, and what else its database knows of it.
   * Needs the right `databases.read`.
   * Fails with `database_failed`, `unknown_host`.
   */
  "database.table_details": { params: {
    connection: string;
    project: ProjectId;
    table: string;
  }; result: DatabaseTableDetails };
  /**
   * Rows of a table.
   * Needs the right `databases.read`.
   * Fails with `database_failed`, `unknown_host`.
   */
  "database.rows": { params: {
    connection: string;
    project: ProjectId;
    query: RowsQuery;
    table: string;
  }; result: DatabaseRows };
  /**
   * How many rows of a table meet `filter`, as after `WHERE`; all when empty. Counting reads them all: asked for only when needed.
   * Needs the right `databases.read`.
   * Fails with `database_failed`, `unknown_host`.
   */
  "database.count": { params: {
    connection: string;
    filter?: string;
    project: ProjectId;
    table: string;
  }; result: DatabaseCount };
  /**
   * How many rows a statement gives, read on from `cursor`.
   * Needs the right `databases`.
   * Fails with `database_failed`, `unknown_host`, `transaction_over`.
   */
  "database.count_run": { params: {
    connection: string;
    cursor?: number | null;
    project: ProjectId;
    statement: Statement;
  }; result: DatabaseCount };
  /**
   * Connects with `settings`, without saving them, to see that they work. A saved connection's password is used unless one is given.
   * Needs the right `databases`.
   * Fails with `database_failed`, `unknown_host`.
   */
  "database.test_connection": { params: {
    project: ProjectId;
    settings: ConnectionSettings;
  }; result: DatabaseTested };
  /**
   * Saves a connection for the project, or changes a saved one.
   * Needs the right `databases`.
   * Fails with `database_failed`.
   */
  "database.save_connection": { params: {
    project: ProjectId;
    settings: ConnectionSettings;
  }; result: DatabaseSaved };
  /**
   * The settings of a saved connection, to change them; its password is left out.
   * Needs the right `databases`.
   * Fails with `database_failed`.
   */
  "database.connection_settings": { params: {
    connection: string;
    project: ProjectId;
  }; result: DatabaseSettings };
  /**
   * Runs a statement and reads a page of what it gives. The rows are read on from where `cursor` left them, while it is open: a page further on costs only its rows.
   * Needs the right `databases`.
   * Fails with `database_failed`, `unknown_host`, `needs_confirmation`, `transaction_over`.
   */
  "database.run": { params: {
    connection: string;
    cursor?: number | null;
    limit: number;
    offset?: number;
    project: ProjectId;
    statement: Statement;
  }; result: DatabaseRan };
  /**
   * A value whole, up to a million characters, where a page cut it.
   * Needs the right `databases`.
   * Fails with `database_failed`, `unknown_host`, `transaction_over`.
   */
  "database.value": { params: {
    connection: string;
    of: ValueOf;
    project: ProjectId;
  }; result: DatabaseValue };
  /**
   * The text of a database's console, as last saved.
   * Needs the right `databases`.
   * Fails with `database_failed`.
   */
  "database.console": { params: {
    connection: string;
    project: ProjectId;
  }; result: DatabaseConsole };
  /**
   * Begins a transaction that statements run in, kept open until committed or rolled back, or left unused for half an hour.
   * Needs the right `databases`.
   * Fails with `database_failed`, `unknown_host`.
   */
  "database.begin": { params: {
    connection: string;
    project: ProjectId;
  }; result: DatabaseTransaction };
  /**
   * Changes a table's rows, all in one transaction: all are made, or none. Each update or delete is to find its one row.
   * Needs the right `databases`.
   * Fails with `database_failed`, `unknown_host`, `needs_confirmation`, `change_failed`.
   */
  "database.change_rows": { params: {
    changes: Array<RowChange>;
    confirmed?: boolean;
    connection: string;
    /**
     * Only says the statements it would run, as
     * the result, running none.
     */
    preview?: boolean;
    project: ProjectId;
    table: string;
  }; result: DatabaseEdited };
  /**
   * Makes the changes held for `tab`, as `database.change_rows` does, and is answered as it is: made, they are no longer held.
   * Needs the right `databases`.
   * Fails with `database_failed`, `unknown_host`, `needs_confirmation`, `change_failed`.
   */
  "database.submit_edits": { params: {
    confirmed?: boolean;
    preview?: boolean;
    project: ProjectId;
    tab: TabId;
  }; result: DatabaseEdited };
  /**
   * Makes `edit` to the changes held for the table that `tab` shows, until submitted; the other interfaces are told with `database.edits`.
   * Needs the right `databases`.
   * Fails with `database_failed`.
   */
  "database.hold_edit": { params: {
    edit: RowEdit;
    project: ProjectId;
    tab: TabId;
  }; result: DatabaseEdits };
  /**
   * Forgets a saved connection of the project.
   * Needs the right `databases`.
   * Fails with `database_failed`.
   */
  "database.remove_connection": { params: {
    connection: string;
    project: ProjectId;
  }; result: Done };
  /**
   * Closes a cursor no longer read, letting go of its connection.
   * Needs the right `databases`.
   * Fails with `database_failed`.
   */
  "database.release": { params: {
    cursor: number;
    project: ProjectId;
  }; result: Done };
  /**
   * Keeps the text of a database's console, on this computer only.
   * Needs the right `databases`.
   * Fails with `database_failed`.
   */
  "database.save_console": { params: {
    connection: string;
    project: ProjectId;
    text: string;
  }; result: Done };
  /**
   * Trusts an SSH server's key, as `unknown_host` told it: kept in `~/.ssh/known_hosts`, as `ssh` keeps it.
   * Needs the right `databases`.
   * Fails with `database_failed`.
   */
  "database.trust_host": { params: {
    host: string;
    key: string;
    port: number;
    project: ProjectId;
  }; result: Done };
  /**
   * Allows changing a database, or makes it read only again. Kept on this computer, for where the database is now: once its settings point elsewhere, it is read only again.
   * Needs the right `databases`.
   * Fails with `database_failed`.
   */
  "database.set_writable": { params: {
    connection: string;
    project: ProjectId;
    writable: boolean;
  }; result: Done };
  /**
   * Commits a transaction begun, ending it.
   * Needs the right `databases`.
   * Fails with `database_failed`, `transaction_over`.
   */
  "database.commit": { params: {
    project: ProjectId;
    transaction: number;
  }; result: Done };
  /**
   * Rolls a transaction back, ending it.
   * Needs the right `databases`.
   * Fails with `database_failed`, `transaction_over`.
   */
  "database.rollback": { params: {
    project: ProjectId;
    transaction: number;
  }; result: Done };
  /**
   * Opens a tab that shows a plugin's page, or shows the one that does already.
   * Needs the right `plugins`.
   * Fails with `not_found`.
   */
  "plugin.open_tab": { params: {
    plugin: PluginId;
    project: ProjectId;
    /** Its id within the plugin. */
    view: string;
  }; result: Opened };
  /**
   * Allows a plugin what it asks for: `access`, as it was shown to the user. Refused if it asks for something else by now.
   * Needs the right `plugins`.
   * Fails with `not_found`, `plugin_refused`.
   */
  "plugin.allow": { params: {
    access: PluginAccess;
    plugin: PluginId;
  }; result: Done };
  /**
   * Turns a plugin on or off.
   * Needs the right `plugins`.
   * Fails with `not_found`.
   */
  "plugin.enable": { params: {
    enabled: boolean;
    plugin: PluginId;
  }; result: Done };
  /**
   * Starts a plugin again, also one that failed.
   * Needs the right `plugins`.
   * Fails with `not_found`.
   */
  "plugin.restart": { params: {
    plugin: PluginId;
  }; result: Done };
  /**
   * Fetches the newest version of a plugin that floon keeps a copy of, and has it run instead. Where it asks for more than it was allowed, it waits for the user.
   * Needs the right `plugins`.
   * Fails with `not_found`, `plugin_refused`.
   */
  "plugin.update": { params: {
    plugin: PluginId;
  }; result: Done };
  /**
   * Looks whether there are newer versions of the plugins now, as floon does by itself once a day. Answered once it knows.
   * Needs the right `plugins`.
   * Fails with `plugin_refused`.
   */
  "plugin.look_for_updates": { params: {}; result: Done };
  /**
   * Removes a plugin and what it kept. The folder of one used in place stays as it is.
   * Needs the right `plugins`.
   * Fails with `not_found`.
   */
  "plugin.remove": { params: {
    plugin: PluginId;
  }; result: Done };
  /**
   * Sets one of a plugin's settings; without a value, back to its default.
   * Needs the right `plugins`.
   * Fails with `not_found`, `plugin_refused`.
   */
  "plugin.set": { params: {
    plugin: PluginId;
    /** Its id. */
    setting: string;
    value?: PluginValue | null;
  }; result: Done };
  /**
   * Sets the plugins' views the client shows, in place of those before: it is told what they show (`plugin.view`), now and after every change.
   * Needs the right `plugins`.
   */
  "plugin.watch_views": { params: {
    views: Array<PluginViewIn>;
  }; result: Done };
  /**
   * Answers what a plugin asks the user; without `values`, they cancelled. The first answer counts.
   * Needs the right `plugins`.
   * Fails with `not_found`, `plugin_refused`.
   */
  "plugin.answer": { params: {
    question: number;
    /** What they filled in, by field. */
    values?: Record<string, PluginValue> | null;
  }; result: Done };
  /**
   * Whether the user's coding agents are told how to use the plugins: by a skill, a small file where each agent looks for them.
   * Needs the right `plugins`.
   * Fails with `plugin_refused`.
   */
  "plugin.tell_agents": { params: {
    tell: boolean;
  }; result: Done };
  /**
   * Adds a plugin. It runs once it is allowed what it asks for.
   * Needs the right `plugins`.
   * Fails with `not_a_folder`, `plugin_refused`.
   */
  "plugin.add": { params: {
    /**
     * What the user was shown that it asks for, and agreed to: it is
     * allowed right away, unless it asks for more.
     */
    allow?: PluginAccess | null;
    source: PluginSource;
  }; result: PluginAdded };
  /**
   * Searches the public list of plugins. Without text, finds all. Where the list changed since, `Plugins.list` does, and a search finds what is new.
   * Needs the right `plugins`.
   * Fails with `plugin_refused`.
   */
  "plugin.search": { params: {
    text: string;
  }; result: PluginsFound };
  /**
   * Reads the end of what a plugin printed, and what floon had to say of it.
   * Needs the right `plugins`.
   * Fails with `not_found`.
   */
  "plugin.read_log": { params: {
    plugin: PluginId;
  }; result: PluginLog };
  /**
   * Runs a command of a plugin's; one that starts when it is used starts for it. Answered once the plugin is done with it.
   * Needs the right `plugins`.
   * Fails with `not_found`, `plugin_refused`, `plugin_failed`.
   */
  "plugin.run": { params: {
    /** Its id. */
    command: string;
    /** The file or folder. */
    file?: string | null;
    /** The terminal. */
    pane?: PaneId | null;
    plugin: PluginId;
    /** The project it was chosen in. */
    project?: ProjectId | null;
    /** The texts it takes, in the order of its `takes`. */
    texts?: Array<string>;
  }; result: PluginRan };
  /**
   * Does something the user chose in one of a plugin's views. Answered once the plugin is done with it.
   * Needs the right `plugins`.
   * Fails with `not_found`, `plugin_refused`, `plugin_failed`.
   */
  "plugin.act": { params: {
    /** As the plugin named it. */
    action: string;
    /**
     * Names one of the client's own, beside the one that all others show:
     * what is chosen in it changes nothing there. For a look from a script,
     * say.
     */
    apart?: string | null;
    /**
     * For a change of an `editor`'s text, the one that was changed. The
     * plugin does nothing if it has another by now, and says so with
     * `stale`.
     */
    before?: string | null;
    plugin: PluginId;
    project: ProjectId;
    /**
     * What the user typed, for a field; the lines that are chosen, for
     * a key that is about them.
     */
    text?: string | null;
    /** Its id within the plugin. */
    view: string;
  }; result: PluginRan };
  /**
   * Continues `version` of the project's sessions here: brings it up to date and opens it in a new tab.
   * Needs the right `sync`.
   * Fails with `not_found`, `cannot_start`.
   */
  "sync.continue": { params: {
    project: ProjectId;
    version: string;
  }; result: Opened };
  /**
   * Sets how the agent sessions of a project sync, unless one is set on its own (`sync.set`).
   * Needs the right `sync`.
   * Fails with `not_found`.
   */
  "sync.set_project": { params: {
    mode: SyncMode;
    project: ProjectId;
  }; result: Done };
  /**
   * Sets how the agent session in `pane` syncs after each turn; off, what was synced stays. Turned on, it syncs at once. From floon's own interface only, as are the other sync commands.
   * Needs the right `sync`.
   * Fails with `no_agent`.
   */
  "sync.set": { params: {
    mode: SyncMode;
    pane: PaneId;
  }; result: Done };
  /**
   * Syncs the agent session in `pane` now, and pushes it at once.
   * Needs the right `sync`.
   * Fails with `no_agent`.
   */
  "sync.now": { params: {
    pane: PaneId;
  }; result: Done };
  /**
   * Lists the versions on the projects' remotes again, now.
   * Needs the right `sync`.
   */
  "sync.list": { params: {}; result: Done };
  /**
   * Names a project, a tab or a pane.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "workspace.rename": { params: {
    name: string;
    target: Target;
  }; result: Done };
  /**
   * Shows a project.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "view.select_project": { params: {
    project: ProjectId;
  }; result: Done };
  /**
   * Shows a tab.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "view.select_tab": { params: {
    tab: TabId;
  }; result: Done };
  /**
   * Shows a tab while the user looks through the tabs, without counting it as shown; `view.select_tab` chooses one.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "view.preview_tab": { params: {
    tab: TabId;
  }; result: Done };
  /**
   * Gives a pane of the tab shown the focus.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "view.focus_pane": { params: {
    pane: PaneId;
  }; result: Done };
  /**
   * Focuses a pane and unfolds its project, to jump there from elsewhere.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "view.reveal_pane": { params: {
    pane: PaneId;
  }; result: Done };
  /**
   * Unfolds or folds a project in the sidebar.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "view.set_project_expanded": { params: {
    expanded: boolean;
    project: ProjectId;
  }; result: Done };
  /**
   * Expands or collapses every project.
   * Needs the right `workspace`.
   */
  "view.set_all_expanded": { params: {
    expanded: boolean;
  }; result: Done };
  /**
   * Unfolds or folds a folder in the file browser.
   * Needs the right `workspace`.
   * Fails with `not_found`.
   */
  "view.set_folder_expanded": { params: {
    expanded: boolean;
    folder: string;
  }; result: Done };
  /**
   * Folds every folder of the file browser back to how it starts.
   * Needs the right `workspace`.
   */
  "view.reset_folders": { params: {}; result: Done };
  /**
   * Lists the git panel's changed files in their folders, or plainly.
   * Needs the right `workspace`.
   */
  "view.group_changes_by_folder": { params: {
    by_folder: boolean;
  }; result: Done };
  /**
   * Hides the projects marked hideable, or shows them again. Hidden projects keep running; the agents waiting in them are not counted until they show.
   * Needs the right `workspace`.
   */
  "view.set_hiding": { params: {
    hiding: boolean;
  }; result: Done };
  /**
   * Opens a panel in the sidebars, or moves it there, and shows it: among the tabs of its area, and its sidebar. Without a place it stays where it is, or comes below the others on the right.
   * Needs the right `workspace`.
   */
  "view.open_panel": { params: {
    panel: Panel;
    place?: PanelPlace | null;
  }; result: Done };
  /**
   * Closes a panel, and its area if it was the only one there.
   * Needs the right `workspace`.
   */
  "view.close_panel": { params: {
    panel: Panel;
  }; result: Done };
  /**
   * Makes areas of the sidebars as high as these.
   * Needs the right `workspace`.
   */
  "view.resize_panels": { params: {
    areas: Array<AreaHeight>;
  }; result: Done };
  /**
   * Gives every project the panels that show now, where they are and as they are. From then on each project changes on its own again.
   * Needs the right `workspace`.
   */
  "view.use_panels_everywhere": { params: {}; result: Done };
  /**
   * Gives the other projects back the panels they had before that.
   * Needs the right `workspace`.
   */
  "view.bring_back_panels": { params: {}; result: Done };
  /**
   * Shows a sidebar or folds it, and makes it wider or narrower.
   * Needs the right `workspace`.
   */
  "view.set_sidebar": { params: {
    open?: boolean | null;
    side: SidebarSide;
    width?: number | null;
  }; result: Done };
  /**
   * Remembers what the user opened or ran of a plugin, to offer it first.
   * Needs the right `workspace`.
   */
  "view.use_plugin": { params: {
    used: PluginUse;
  }; result: Done };
  /**
   * Input for the terminal of a pane.
   * Needs the right `terminals`.
   * Fails with `not_found`.
   */
  "terminal.input": { params: {
    input: PaneInput;
    pane: PaneId;
  }; result: Done };
  /**
   * The panes whose screens the client shows: floon tells each now and whenever it changes, in `terminal.screen`, and stops for those not named any more.
   * Needs the right `terminals.read`.
   */
  "terminal.watch": { params: {
    panes: Array<PaneId>;
  }; result: Done };
  /**
   * Writes a prompt to the agent in a pane and sends it off, as that agent takes one. An agent at work takes it after its turn.
   * Needs the right `agents`.
   * Fails with `no_agent`, `cannot_change_file`.
   */
  "agent.prompt": { params: {
    /**
     * Files that come with it, such as photos, from a client that has
     * them where floon cannot read them: floon keeps them, and the
     * prompt names them where the agent reads them.
     */
    attachments?: Array<Attachment>;
    pane: PaneId;
    text: string;
  }; result: Done };
  /**
   * Answers the question the agent in a pane asks. Refused when the agent no longer asks `question`, a `Question.id`.
   * Needs the right `agents`.
   * Fails with `no_agent`, `question_gone`, `not_found`.
   */
  "agent.answer": { params: {
    /**
     * The options chosen, by their place in
     * `Question.options`: one, or more where
     * `Question.several` may be.
     */
    chosen?: Array<number>;
    /**
     * The answer the user wrote, where
     * `Question.own_answer` may be given.
     */
    own_answer?: string | null;
    pane: PaneId;
    question: string;
  }; result: Done };
  /**
   * Stops the turn of the agent in a pane, as the user would.
   * Needs the right `agents`.
   * Fails with `no_agent`.
   */
  "agent.interrupt": { params: {
    pane: PaneId;
  }; result: Done };
  /**
   * Has the agent in a pane go on with `model` and `effort`, ones of `agent.models`, as the user would choose them there. Where the agent would read the whole conversation again for it, slower and with more tokens, it is refused with `needs_confirmation` until sent again with `confirmed`. Some agents keep the choice for their new sessions too.
   * Needs the right `agents`.
   * Fails with `no_agent`, `not_found`, `needs_confirmation`, `cannot_start`.
   */
  "agent.set_model": { params: {
    /** The user knows that the conversation is read again. */
    confirmed?: boolean;
    /** The effort; without it, the agent's own for the model. */
    effort?: string | null;
    model: string;
    pane: PaneId;
  }; result: Done };
  /**
   * Scrolls the terminal of the agent in a pane so that one of the user's prompts is at its top, or as far up as it goes, and answers once it shows. Not found when the terminal has no such prompt (any more).
   * Needs the right `agents.read`.
   * Fails with `not_found`, `no_agent`.
   */
  "agent.show_prompt": { params: {
    pane: PaneId;
    prompt: PromptSought;
  }; result: Done };
  /**
   * Ends what `agent.show_prompt` began in a pane while it takes long, as `seeking` on its screen says: the terminal goes to its end. Does nothing once the prompt shows.
   * Needs the right `agents.read`.
   * Fails with `no_agent`.
   */
  "agent.stop_seeking": { params: {
    pane: PaneId;
  }; result: Done };
  /**
   * The panes whose agents' conversations the sender shows: the engine sends each now and whenever it goes on, in `agent.conversation`, and stops for those not named any more.
   * Needs the right `agents.read`.
   */
  "agent.watch": { params: {
    panes: Array<PaneId>;
  }; result: Done };
  /**
   * Reads the entries of the conversation in `pane` that came before the entry `before`, as many as floon sends at once. Only for a pane the sender watches (`agent.watch`), while its agent works on `session`.
   * Needs the right `agents.read`.
   * Fails with `not_found`.
   */
  "agent.read_earlier": { params: {
    before: string;
    pane: PaneId;
    session: string;
  }; result: Earlier };
  /**
   * Reads image `index` of what the tool call `tool` returned, as the agent saw it (a screenshot it took, a picture it opened). Only for a pane the sender watches, while its agent works on `session`.
   * Needs the right `agents.read`.
   * Fails with `not_found`.
   */
  "agent.read_image": { params: {
    index: number;
    pane: PaneId;
    session: string;
    tool: string;
  }; result: ImageData };
  /**
   * Reads what the agent did in a saved session of `project`, one of `agent.sessions`: when it worked, with which tokens, and what was committed meanwhile. Asked again, it reads only what came since; ask again once the session's `updated` changed.
   * Needs the right `agents.read`.
   * Fails with `not_found`.
   */
  "agent.read_work": { params: {
    agent: AgentKind;
    project: ProjectId;
    session: string;
  }; result: SessionWork };
  /**
   * What `tokens` of `agent` cost at list prices, as `agent.read_work` prices them now: for tokens read before, or before floon knew the prices.
   * Needs the right `agents.read`.
   */
  "agent.price_tokens": { params: {
    agent: AgentKind;
    tokens: Array<WorkTokens>;
  }; result: TokenCosts };
  /**
   * The models the agent in a pane offers, with their efforts, and the one its session uses. The agent may take a few seconds to tell.
   * Needs the right `agents.read`.
   * Fails with `no_agent`, `cannot_start`.
   */
  "agent.models": { params: {
    pane: PaneId;
  }; result: AgentModels };
  /**
   * Reads a file that came with a prompt, a `PromptFile.id`. Only from paired devices, and only while floon keeps it.
   * Needs the right `agents.read`.
   * Fails with `not_found`.
   */
  "agent.read_attachment": { params: {
    file: string;
  }; result: FileData };
  /**
   * How floon reaches a paired device while its app is not open: said on connecting and whenever the app goes to the background or comes back. While it is away or not connected, `agent.attention` becomes a push notification to `push`, sealed to the device's key.
   * Needs the right `agents`.
   */
  "notifications.set": { params: {
    /**
     * The app is in the background: what it would show, it would
     * show as a notification.
     */
    away: boolean;
    /**
     * Where the device's push service reaches it; none to have no
     * notifications, e.g. as the user did not allow them.
     */
    push?: PushAddress | null;
  }; result: Done };
  /**
   * The folders whose entries the sender shows: the engine lists them now and again whenever they change, in `files.folder`, and stops watching those not named any more.
   * Needs the right `files.read`.
   */
  "files.watch": { params: {
    folders: Array<string>;
  }; result: Done };
  /**
   * Creates an empty file, and the folders leading to it. Fails if it exists.
   * Needs the right `files`.
   * Fails with `cannot_change_file`.
   */
  "files.create_file": { params: {
    path: string;
  }; result: Done };
  /**
   * Creates a folder, and the folders leading to it. Fails if it exists.
   * Needs the right `files`.
   * Fails with `cannot_change_file`.
   */
  "files.create_folder": { params: {
    path: string;
  }; result: Done };
  /**
   * Renames or moves a file or folder. Fails if `to` exists, instead of replacing it.
   * Needs the right `files`.
   * Fails with `cannot_change_file`.
   */
  "files.rename": { params: {
    from: string;
    to: string;
  }; result: Done };
  /**
   * Moves a file or folder to the trash, where it can be restored from.
   * Needs the right `files`.
   * Fails with `cannot_change_file`.
   */
  "files.trash": { params: {
    path: string;
  }; result: Done };
  /**
   * Finds files and folders in `roots` (and below) whose path matches `query`. Only the latest query is answered.
   * Needs the right `files.read`.
   * Fails with `cancelled`.
   */
  "files.find": { params: {
    query: string;
    roots: Array<string>;
  }; result: Found };
  /**
   * Takes a screenshot off the list; the file stays.
   * Needs the right `screenshots`.
   */
  "screenshot.dismiss": { params: {
    path: string;
  }; result: Done };
  /**
   * Empties the list of screenshots; the files stay.
   * Needs the right `screenshots`.
   */
  "screenshot.clear": { params: {}; result: Done };
  /**
   * Closes an invite before it expires.
   * Needs the right `sharing`.
   */
  "sharing.cancel_invite": { params: {
    invite: InviteId;
  }; result: Done };
  /**
   * Answers what waits: lets them join, or write.
   * Needs the right `sharing`.
   * Fails with `not_found`.
   */
  "sharing.allow": { params: {
    ask: AskId;
  }; result: Done };
  /**
   * Answers what waits with no.
   * Needs the right `sharing`.
   * Fails with `not_found`.
   */
  "sharing.deny": { params: {
    ask: AskId;
  }; result: Done };
  /**
   * Lets a guest write to `pane`, instead of whoever did.
   * Needs the right `sharing`.
   * Fails with `not_found`.
   */
  "sharing.give_writing": { params: {
    pane: PaneId;
    person: PersonId;
  }; result: Done };
  /**
   * Lets no guest write to `pane`.
   * Needs the right `sharing`.
   * Fails with `not_found`.
   */
  "sharing.take_writing": { params: {
    pane: PaneId;
  }; result: Done };
  /**
   * Takes a guest out of `pane`.
   * Needs the right `sharing`.
   * Fails with `not_found`.
   */
  "sharing.remove_guest": { params: {
    pane: PaneId;
    person: PersonId;
  }; result: Done };
  /**
   * Takes every guest out of `pane` and closes its invites.
   * Needs the right `sharing`.
   * Fails with `not_found`.
   */
  "sharing.stop": { params: {
    pane: PaneId;
  }; result: Done };
  /**
   * Lets the guests of `pane` open its project's web app, or not.
   * Needs the right `sharing`.
   * Fails with `not_found`.
   */
  "sharing.share_web_app": { params: {
    pane: PaneId;
    shared: boolean;
  }; result: Done };
  /**
   * A guest asks the owner to let them write to `pane`.
   * Needs the right `sharing`.
   */
  "sharing.ask_to_write": { params: {
    pane: PaneId;
  }; result: Done };
  /**
   * A guest stops writing to `pane`.
   * Needs the right `sharing`.
   * Fails with `not_found`.
   */
  "sharing.give_back_writing": { params: {
    pane: PaneId;
  }; result: Done };
  /**
   * A guest leaves `pane`.
   * Needs the right `sharing`.
   * Fails with `not_found`.
   */
  "sharing.leave": { params: {
    pane: PaneId;
  }; result: Done };
  /**
   * Opens an invite to join `pane`, for `INVITE_FOR`, or keeps the open one that long again. Its link comes with `sharing.changed`. Only a pane running an agent is shared; its share ends when its agent ends, and a guest reaches it only while one runs there (see `SharedSession::waiting_for_agent`).
   * Needs the right `sharing`.
   * Fails with `not_found`, `no_agent`.
   */
  "sharing.invite": { params: {
    pane: PaneId;
  }; result: Invited };
  /**
   * Opens an invite to pair a device, in place of an earlier one.
   * Needs the right `devices`.
   */
  "device.pair": { params: {}; result: Done };
  /**
   * Closes the invite, and denies a device that waits.
   * Needs the right `devices`.
   */
  "device.stop_pairing": { params: {}; result: Done };
  /**
   * Allows the device that asks, or not.
   * Needs the right `devices`.
   */
  "device.answer": { params: {
    allow: boolean;
  }; result: Done };
  /**
   * Removes a paired device: it can no longer reach floon.
   * Needs the right `devices`.
   */
  "device.remove": { params: {
    device: DeviceId;
  }; result: Done };
  /**
   * Disconnects a paired device and keeps it out, or lets it in again; either way it stays paired.
   * Needs the right `devices`.
   */
  "device.pause": { params: {
    device: DeviceId;
    paused: boolean;
  }; result: Done };
  /**
   * Asks to join the session of `link`, going by `name`, in place of a join under way.
   * Needs the right `visits`.
   */
  "visit.join": { params: {
    link: string;
    name: string;
  }; result: Done };
  /**
   * Cancels the join under way, or forgets why it failed.
   * Needs the right `visits`.
   */
  "visit.cancel_join": { params: {}; result: Done };
  /**
   * Pairs this computer with the floon whose pairing link is `link`: it becomes one of that floon's devices, and is given its sync key.
   * Needs the right `visits`.
   */
  "visit.pair": { params: {
    link: string;
  }; result: Done };
  /**
   * Stops pairing, or forgets how it ended.
   * Needs the right `visits`.
   */
  "visit.close_pairing": { params: {}; result: Done };
  /**
   * Has `floon` carry out `command`, as far as it lets a guest.
   * Needs the right `visits`.
   */
  "visit.send": { params: {
    command: Command;
    floon: FloonId;
  }; result: Done };
  /**
   * Watches the screens of `panes` of `floon`, and of no others.
   * Needs the right `visits`.
   */
  "visit.watch_screens": { params: {
    floon: FloonId;
    panes: Array<PaneId>;
  }; result: Done };
  /**
   * Looks for a new version, and installs it. Nothing while floon looks for one already.
   * Needs the right `host`.
   */
  "update.check": { params: {}; result: Done };
  /**
   * Sets what one of the plugin's views shows, in place of what it showed. Which show now, `ui.shown` tells; for others it counts for nothing.
   * Needs the right `ui`.
   * Fails with `not_found`, `plugin_refused`.
   */
  "ui.show": { params: {
    /** As `ui.shown` told it. */
    apart?: string | null;
    content: PluginContent;
    project: ProjectId;
    /** Its id. */
    view: string;
  }; result: Done };
  /**
   * Sets all marks of the plugin's, in place of those it had.
   * Needs the right `ui`.
   * Fails with `plugin_refused`.
   */
  "ui.set_marks": { params: {
    marks: Array<PluginMark>;
  }; result: Done };
  /**
   * Tells the user something, in one line that goes away by itself.
   * Needs the right `ui`.
   */
  "ui.notify": { params: {
    message: string;
    tone?: PluginTone;
  }; result: Done };
  /**
   * Asks the user something. Answered once they did, however long that takes.
   * Needs the right `ui`.
   * Fails with `plugin_refused`.
   */
  "ui.ask": { params: {
    /** What yes is called, e.g. `Merge`. */
    confirm?: string | null;
    /** What the user fills in; none for a plain yes or no. */
    fields?: Array<PluginField>;
    /** More about it. */
    text?: string | null;
    /** The question, e.g. `Merge #12?` */
    title: string;
  }; result: PluginAnswered };
  /**
   * How the user is at the sender's window.
   * Needs the right `host`.
   */
  "window.use": { params: {
    change: WindowUse;
  }; result: Done };
  /**
   * Save the workspace and stop all terminals.
   * Needs the right `host`.
   */
  "floon.stop": { params: {}; result: Done };
  /**
   * Makes a request to one of the hosts the plugin's manifest names under `accounts`, or to its `api.`, signed in as git is there. Where git has no sign-in, it is made without one. The user is asked before any but a `GET` or `HEAD`, however long that takes.
   * Needs the right `ui`.
   * Fails with `plugin_refused`, `unreachable`, `declined`.
   */
  "account.fetch": { params: {
    body?: string | null;
    /** What to say along, but for who asks: that is for floon. */
    headers?: Record<string, string>;
    /** `GET` where it is left out. */
    method?: string | null;
    /** Where, e.g. `https://api.github.com/user/repos`. */
    url: string;
    /**
     * What it does, for the user who is asked, e.g.
     * `Run the failed jobs of CI again`.
     */
    why?: string | null;
  }; result: Fetched };
  /**
   * Whether `folder`, as typed, can be a project's: `~` is the home folder.
   * Needs the right `disk`.
   * Fails with `not_a_folder`.
   */
  "disk.check_folder": { params: {
    folder: string;
  }; result: CheckedFolder };
  /**
   * Makes `folder`, as typed, and those it is in, unless it is there: `~` is the home folder.
   * Needs the right `disk`.
   * Fails with `cannot_change_file`.
   */
  "disk.create_folder": { params: {
    folder: string;
  }; result: CheckedFolder };
  /**
   * Folders `typed` may mean, for a project to be in: a part of a name, or a path, whose folders are told as it is typed. For nothing typed, those worked in lately that are no projects yet.
   * Needs the right `disk`.
   */
  "disk.find_folders": { params: {
    typed: string;
  }; result: FoundFolders };
  /**
   * Whether the file at `path` is text.
   * Needs the right `disk`.
   */
  "disk.inspect_file": { params: {
    path: string;
  }; result: InspectedFile };
  /**
   * The screenshot at `path`, one of those listed, scaled to fit in `width` × `height` pixels.
   * Needs the right `disk`.
   * Fails with `cannot_read_file`.
   */
  "disk.read_screenshot": { params: {
    height: number;
    path: string;
    width: number;
  }; result: Picture };
  /**
   * Fetches, then checks whether and how the branch can be updated with what came in.
   * Needs the right `git`.
   * Fails with `git_refused`, `git_failed`.
   */
  "git.check_update": { params: {
    repository: string;
  }; result: UpdateCheck };
  /**
   * Checks what pushing would send.
   * Needs the right `git`.
   * Fails with `git_refused`, `git_failed`.
   */
  "git.check_push": { params: {
    repository: string;
  }; result: PushCheck };
  /**
   * Checks what switching to `branch` does: a local branch, or with `remote` a remote's (e.g. `origin/dev`), which gets a local branch.
   * Needs the right `git`.
   * Fails with `git_refused`, `git_failed`.
   */
  "git.check_switch": { params: {
    branch: string;
    remote: boolean;
    repository: string;
  }; result: SwitchCheck };
  /**
   * Checks what deleting the local branch `branch` does.
   * Needs the right `git`.
   * Fails with `git_refused`, `git_failed`.
   */
  "git.check_delete_branch": { params: {
    branch: string;
    repository: string;
  }; result: DeleteCheck };
  /**
   * Brings in the incoming commits, as checked.
   * Needs the right `git`.
   * Fails with `git_refused`, `git_failed`.
   */
  "git.update": { params: {
    plan: UpdatePlan;
  }; result: GitDone };
  /**
   * Commits `files` (changed files of `repository`, by absolute path) as they are on disk, with `message`; other changes, staged or not, stay as they are.
   * Needs the right `git`.
   * Fails with `git_refused`, `git_failed`.
   */
  "git.commit": { params: {
    files: Array<string>;
    message: string;
    repository: string;
  }; result: GitDone };
  /**
   * Pushes, as checked. Never forced.
   * Needs the right `git`.
   * Fails with `git_refused`, `git_failed`.
   */
  "git.push": { params: {
    plan: PushPlan;
  }; result: GitDone };
  /**
   * Switches, as checked.
   * Needs the right `git`.
   * Fails with `git_refused`, `git_failed`.
   */
  "git.switch": { params: {
    plan: SwitchPlan;
  }; result: GitDone };
  /**
   * Makes a branch `name` from the commit checked out, and switches to it; uncommitted changes come along.
   * Needs the right `git`.
   * Fails with `git_refused`, `git_failed`.
   */
  "git.create_branch": { params: {
    name: string;
    repository: string;
  }; result: GitDone };
  /**
   * Deletes a branch, as checked.
   * Needs the right `git`.
   * Fails with `git_refused`, `git_failed`.
   */
  "git.delete_branch": { params: {
    plan: DeletePlan;
  }; result: GitDone };
  /**
   * The branches; with `fetch`, after fetching every remote.
   * Needs the right `git`.
   * Fails with `git_failed`.
   */
  "git.branches": { params: {
    fetch: boolean;
    repository: string;
  }; result: Branches };
  /**
   * The commits of `branch`, a local branch or with `remote` a remote's, or without one of the commit checked out.
   * Needs the right `git.read`.
   * Fails with `git_failed`.
   */
  "git.history": { params: {
    branch?: string | null;
    remote?: boolean;
    repository: string;
  }; result: History };
  /**
   * The commits an update would bring in, as of the last fetch: those of the upstream the branch checked out lacks.
   * Needs the right `git.read`.
   * Fails with `git_failed`.
   */
  "git.incoming": { params: {
    repository: string;
  }; result: History };
  /**
   * The commits a push would send, as of the last fetch: those of the branch checked out its upstream lacks, also while a push has to wait for an update. Only shows them.
   * Needs the right `git.read`.
   * Fails with `git_failed`.
   */
  "git.outgoing": { params: {
    repository: string;
  }; result: History };
  /**
   * What is checked out in the repository a folder is in, and where its remotes are.
   * Needs the right `git.read`.
   * Fails with `git_failed`.
   */
  "git.describe": { params: {
    /** The repository, or a folder in it. */
    repository: string;
  }; result: Described };
  /**
   * The changes of a file.
   * Needs the right `git.read`.
   * Fails with `git_failed`.
   */
  "git.diff": { params: {
    source: DiffSource;
  }; result: FileDiff };
  /**
   * The files a commit changed, or the commits from `since` up to it together.
   * Needs the right `git.read`.
   * Fails with `git_failed`.
   */
  "git.commit_files": { params: {
    commit: string;
    repository: string;
    since?: string | null;
  }; result: CommitFiles };
}

/** What floon tells, by event. */
export interface Events {
  /** The screen of a pane watched (`terminal.watch`): all of it first, then what changed. For devices a few times a second at most. */
  "terminal.screen": {
    pane: PaneId;
    update: ScreenUpdate;
  };
  /** The screen of a session of another floon the user joined, while an interface watches it; none once it is no longer watched. */
  "visit.screen": {
    pane: PaneId;
    update?: ScreenUpdate | null;
  };
  /** A page of the project's web app, opened on this device, reached for a server on floon's computer that the project does not allow: a Vite dev server or a WebSocket server not named in its settings. Told once per origin and connection, again if it was allowed and is taken back; not for servers that control the computer or hold its data, such as Docker or a database, which are allowed in floon only. */
  "project.preview_refused": {
    origin: string;
    project: ProjectId;
  };
  /** For a plugin: what its settings are, by id; those with neither a value nor a default are left out. Told once it is connected, and whenever the user changes one. */
  "plugin.settings": {
    settings: Record<string, PluginValue>;
  };
  /** For a plugin: which of its views show now, in any interface; it says with `ui.show` what they show. Told whenever that changes, and once it is connected if any does. */
  "ui.shown": {
    views: Array<ShownView>;
  };
  /**
   * The workspace or the receiver's view of it changed; carries both, complete, so that they never disagree.
   * Needs the right `workspace.read`.
   */
  "workspace.changed": {
    view: View;
    workspace: Workspace;
  };
  /**
   * Programs in panes started or stopped.
   * Needs the right `workspace.read`.
   */
  "workspace.activity": {
    activity: Activity;
  };
  /**
   * What the receiver shows, worked out: each pane's and tab's status and label, the agents waiting, the projects shown. Sent to clients in other processes whenever it changes, so that none works it out itself; floon's own interface asks a `Snapshot`.
   * Needs the right `workspace.read`.
   */
  "workspace.overview": {
    overview: Overview;
  };
  /**
   * The terminal the user looks at in each project, in floon's own interface: the one with the focus in the tab shown, or the last one that was, while that tab has none. None for a project without terminals. For what goes with a terminal, such as a plugin's panel.
   * Needs the right `workspace.read`.
   */
  "workspace.focus": {
    panes: Record<string, PaneId>;
  };
  /**
   * An agent in a project the receiver shows started to wait for the user, or finished a long turn: worth a notification.
   * Needs the right `agents.read`.
   */
  "agent.attention": {
    attention: Attention;
    pane: PaneId;
  };
  /** What a watched folder contains, first and after every change. */
  "files.folder": {
    folder: Folder;
    path: string;
  };
  /** What git says about the repository with the work tree `path`, one that watched folders are in; first and after every change. */
  "git.status": {
    path: string;
    status: GitStatus;
  };
  /** What the client's latest `files.find` found so far, again as the folders were read further: until it is no longer `indexing`. */
  "files.found": {
    found: Found;
    query: string;
    roots: Array<string>;
  };
  /**
   * The changes held for the table that `tab` shows, not submitted yet: first, and after another interface changed or submitted them; to clients that may use databases.
   * Needs the right `databases`.
   */
  "database.edits": {
    edits: Edits;
    tab: TabId;
  };
  /**
   * The repositories where a git operation runs, and which; sent to all whenever it changes. Another one there waits until it ends.
   * Needs the right `git.read`.
   */
  "git.busy": {
    busy: Record<string, GitAction>;
  };
  /**
   * The screenshots taken since floon started, the latest first; sent after every change.
   * Needs the right `screenshots`.
   */
  "screenshot.changed": {
    screenshots: Array<Screenshot>;
  };
  /** The conversation of the agent in a pane the receiver watches (`agent.watch`): all of it first, then what changed. No `update` when there is none to show: no agent runs there, its session is not known yet, or floon cannot read its agent's conversations. */
  "agent.conversation": {
    pane: PaneId;
    update?: ConversationUpdate | null;
  };
  /**
   * Saved agent sessions changed.
   * Needs the right `agents.read`.
   */
  "agent.sessions": {
    sessions: AgentSessions;
  };
  /** Something floon did on its own failed, such as saving the workspace. */
  "floon.failed": {
    code: ErrorCode;
    /** Says what went wrong, for people. */
    message: string;
  };
  /**
   * Something went wrong as floon started, e.g. the saved workspace was unusable; to its own interfaces, on connecting.
   * Needs the right `host`.
   */
  "floon.problem": {
    message: string;
  };
  /**
   * The open invites, what waits for the owner, and who of the guests is connected; to the owner's clients, first and after every change. Who is in which session is in the workspace, with each pane.
   * Needs the right `sharing`.
   */
  "sharing.changed": {
    asks: Array<Ask>;
    invites: Array<Invite>;
    presence: Presence;
  };
  /**
   * The owner answered a join: `person` joined, or none for no.
   * Needs the right `sharing`.
   */
  "sharing.joined": {
    ask: AskId;
    person?: PersonId | null;
  };
  /**
   * The sessions shared with the receiver, a guest; first and after every change. The only view of floon a guest has.
   * Needs the right `sharing`.
   */
  "sharing.shared": {
    sessions: Array<SharedSession>;
  };
  /**
   * The receiver, a guest, is no longer in `pane`. Told without a subscription, as `sharing.shared` is.
   * Needs the right `sharing`.
   */
  "sharing.unshared": {
    pane: PaneId;
    why: Unshare;
  };
  /**
   * What syncs, and the versions to continue; to floon's own interface, first and after every change.
   * Needs the right `sync`.
   */
  "sync.changed": {
    sync: SyncState;
  };
  /**
   * The user's own devices; to clients that may manage them, first and after every change.
   * Needs the right `devices`.
   */
  "device.changed": {
    devices: Devices;
  };
  /**
   * Others' floons the user joined; to clients that may join them, first and after every change.
   * Needs the right `visits`.
   */
  "visit.changed": {
    visits: Visits;
  };
  /**
   * How looking for a new version of floon goes; to floon's own interface, first and after every change.
   * Needs the right `host`.
   */
  "update.changed": {
    updates: Updates;
  };
  /**
   * The user's plugins, and how they are; to clients that may manage them, first and after every change.
   * Needs the right `plugins`.
   */
  "plugin.changed": {
    plugins: Plugins;
  };
  /** What a plugin's view shows; to clients that watch it, first and after every change. */
  "plugin.view": {
    /**
     * Names one of the client's own, beside the one that all others show:
     * what is chosen in it changes nothing there. For a look from a script,
     * say.
     */
    apart?: string | null;
    content: PluginContent;
    plugin: PluginId;
    project: ProjectId;
    /** Its id within the plugin. */
    view: string;
  };
  /**
   * A plugin tells the user something, in one line that goes away by itself.
   * Needs the right `plugins`.
   */
  "plugin.notice": {
    message: string;
    plugin: PluginId;
    tone: PluginTone;
  };
  /** All terminals are stopped and the workspace and view are saved. */
  "floon.stopped": {};
}

/** What floon asks of a plugin, by method. */
export interface Calls {
  /** Run a command of the plugin's, which the user chose. */
  "command.run": { params: {
    /** Its id. */
    command: string;
    /** The file or folder. */
    file?: string | null;
    /** The terminal. */
    pane?: PaneId | null;
    /** The project it was chosen in. */
    project?: ProjectId | null;
    /** The texts it takes, in the order of its `takes`. */
    texts?: Array<string>;
  }; result: PluginRan };
  /** Do what the user chose in one of the plugin's views. */
  "ui.act": { params: {
    /** As the plugin named it. */
    action: string;
    /** As `ui.shown` told it. */
    apart?: string | null;
    /**
     * For a change of an `editor`'s text, the one that was changed. If
     * that is no longer what it says, nothing is to be done but to
     * answer `stale`.
     */
    before?: string | null;
    project: ProjectId;
    /**
     * What the user typed, for a field; the lines that are chosen, for
     * a key that is about them.
     */
    text?: string | null;
    /** Its id. */
    view: string;
  }; result: PluginRan };
}

/** The events a plugin subscribes to; the others come by themselves. */
export const TOPICS: readonly Topic[] = [
  "workspace.changed",
  "workspace.activity",
  "workspace.overview",
  "workspace.focus",
  "agent.attention",
  "database.edits",
  "git.busy",
  "screenshot.changed",
  "agent.sessions",
  "floon.failed",
  "floon.problem",
  "sharing.changed",
  "sharing.joined",
  "sharing.shared",
  "sharing.unshared",
  "sync.changed",
  "device.changed",
  "visit.changed",
  "update.changed",
  "plugin.changed",
  "plugin.notice",
];

/** Whether a statement may change the database. */
export type Access = "read_only" | "read_write";

/** A request to make. */
export type AccountFetch = {
  body?: string | null;
  /** What to say along, but for who asks: that is for floon. */
  headers?: Record<string, string>;
  /** `GET` where it is left out. */
  method?: string | null;
  /** Where, e.g. `https://api.github.com/user/repos`. */
  url: string;
  /**
   * What it does, for the user who is asked, e.g.
   * `Run the failed jobs of CI again`.
   */
  why?: string | null;
};

/** What a plugin does with the user's sign-ins. Of plugins only. */
export type AccountRequest = {
  method: "account.fetch";
  params: AccountFetch;
};

/** Activity of all panes and projects. */
export type Activity = {
  /** Git branch of each project's root folder. */
  branches: Record<string, string>;
  /** Where projects' folders lead that are links, or are in one. */
  links?: Record<string, string>;
  /**
   * Projects whose folder does not exist, e.g. as it was renamed or
   * moved: their terminals start in the home folder.
   */
  missing?: Array<ProjectId>;
  panes: Record<string, PaneActivity>;
};

/** An agent running in a pane. */
export type AgentActivity = {
  kind: AgentKind;
  /**
   * What it asks, while it asks something floon can read from its
   * screen: a permission, a choice.
   */
  question?: Question | null;
  /**
   * Id of the session it works on, where known: from its command line,
   * or the session in its folder that changed since it started.
   */
  session?: string | null;
  state: AgentState;
};

/**
 * A coding agent floon supports: it recognises its process, starts it,
 * tells its state and continues its sessions. Antigravity
 * is Google's, `agy` on the command line.
 */
export type AgentKind = "claude_code" | "codex" | "antigravity" | "open_code";

/**
 * The models an agent offers in a session, and the one it uses: what
 * `agent.models` answers.
 */
export type AgentModels = {
  /** The model and effort the session uses, where floon can tell. */
  current?: ModelInUse | null;
  /** All the agent offers to this user, in its order. */
  models: Array<ModelChoice>;
};

/** A session an agent saved, which can be continued. */
export type AgentSession = {
  agent: AgentKind;
  /** Git branch it last worked on, if the agent records it. */
  branch?: string | null;
  /** Folder it runs in. */
  cwd: string;
  /** The agent's own id of the session. */
  id: string;
  /** Size of the agent's record of it, in bytes: how long it ran. */
  size?: number;
  /** The agent's title for it, or else its first prompt. */
  title: string;
  /** Last change, in seconds since the Unix epoch. */
  updated: number;
};

/** Saved agent sessions by project, and the agents that can start new ones. */
export type AgentSessions = {
  /** Agents the engine can start that are installed. */
  installed: Array<AgentKind>;
  /**
   * Sessions in each project's folder, most recent first; those open in
   * a pane included, see `AgentActivity.session`.
   */
  projects: Record<string, Array<AgentSession>>;
};

/** What an agent is doing. */
export type AgentState = "idle" | "working" | "needs_input";

/** An area of a sidebar. */
export type Area = {
  /**
   * Its part of the sidebar's height, compared with those of the areas
   * above and below it.
   */
  height: number;
  /** Which of them shows. */
  shown?: number;
  /** Its panels, from left to right; never none. */
  tabs: Array<Panel>;
};

/** How high the area of a panel is to be. */
export type AreaHeight = {
  height: number;
  /** Any of its panels. */
  panel: Panel;
};

/** What the sidebars have in a project. */
export type Arrangement = {
  left: Sidebar;
  right: Sidebar;
};

/** What waits for the owner's answer. */
export type Ask = {
  id: AskId;
  pane: PaneId;
} & ({
  /** Shown on both screens: allow only if they match. */
  code: string;
  /** Their device, e.g. `Pixel 9`. */
  device: string;
  kind: "join";
  /** As they named themselves. */
  name: string;
  /** The person, when their device joined a session before. */
  person?: PersonId | null;
  /** `android`, `ios`, `linux`, … */
  platform: string;
} | {
  kind: "write";
  person: PersonId;
});

/** Names what waits for the owner while it waits. */
export type AskId = number;

/** A file that comes with a prompt. */
export type Attachment = {
  /** Its content, in standard base64. */
  data: string;
  /** The file's name, as the agent will see it: `photo.jpg`. */
  name: string;
};

/** The files a connection takes with a prompt. */
export type AttachmentLimits = {
  /** The largest file, in bytes, decoded. */
  bytes: number;
  /** The most files one prompt brings. */
  files: number;
  /**
   * The most all of one prompt's files take together, in bytes,
   * decoded: what still fits in one message once encoded.
   */
  total: number;
};

/** Why an agent asks for attention. */
export type Attention = "needs_you" | "done";

export type Attrs = Array<"bold" | "faint" | "italic" | "underline" | "blink" | "inverse" | "invisible" | "strikethrough">;

/** Direction in which a split divides its area. */
export type Axis = "horizontal" | "vertical";

/** Child of a split. */
export type Branch = "first" | "second";

/** A branch, local or of a remote. */
export type Branch2 = {
  /** Commits it has that its upstream lacks, as of the last fetch. */
  ahead?: number;
  /** Commits its upstream has that it lacks. */
  behind?: number;
  /** Its upstream is gone from the remote. */
  gone?: boolean;
  /** As git names it, e.g. `main`, or `origin/main` for a remote's. */
  name: string;
  /** The remote it is on, for a remote's branch, e.g. `origin`. */
  remote?: string | null;
  /** When its last commit was made, in seconds since the Unix epoch. */
  time: number;
  /** The branch a local one tracks, e.g. `origin/main`. */
  upstream?: string | null;
};

/** The branches of a repository. */
export type Branches = {
  /** The branch checked out; `None` on a detached commit. */
  current?: string | null;
  /** The local branches, with the latest commit first. */
  local: Array<Branch2>;
  /** Local branches switched to lately, latest first; not the current. */
  recent: Array<string>;
  /**
   * The remotes' branches that have no local branch yet, with the latest
   * commit first: switching to one makes a local branch that tracks it.
   */
  remote: Array<Branch2>;
};

/** A value of a row. */
export type Cell = {
  type: "null";
} | {
  type: "number";
  value: string;
} | {
  type: "text";
  value: string;
} | {
  type: "cut";
  value: {
    chars: number;
    start: string;
  };
} | {
  type: "bytes";
  value: number;
};

/** More of `ErrorCode.ChangeFailed`. */
export type ChangeFailedData = {
  /** The change that failed, by its index. */
  change: number;
  /** The row it was of, where changes held were submitted. */
  row?: RowId | null;
  /** The statement that failed, as a person would write it. */
  statement: string;
};

/** A file a commit changed, and how. */
export type ChangedFile = {
  path: string;
  status: FileStatus;
};

/** A folder there is. */
export type CheckedFolder = {
  /** Its path, the home folder written out. */
  root: string;
};

/**
 * A cell color. `Default` and `Indexed` stay symbolic so that the renderer
 * can apply the theme of the outer terminal or of the pane.
 */
export type Color = "default" | {
  indexed: number;
} | {
  rgb: [number, number, number];
};

/**
 * A column's new value, and the value it had when read, if known
 * whole: the change is made only while it still has that value.
 */
export type ColumnChange = {
  column: string;
  value: Value;
  was?: Value | null;
};

/** A column of a table. */
export type ColumnInfo = {
  /**
   * Filled by the database when a new row leaves it out, as an
   * auto-increment or an identity.
   */
  auto?: boolean;
  /** Holds binary data: shown as its size. */
  binary?: boolean;
  default?: string | null;
  /** Computed by the database from other columns: never written. */
  generated?: boolean;
  /** Part of the primary key. */
  key?: boolean;
  name: string;
  nullable: boolean;
  /** Holds numbers: shown right-aligned. */
  numeric?: boolean;
  /**
   * The type its type is made over, of a type of the user's own, as a
   * PostgreSQL domain.
   */
  over?: string | null;
  /** Refers to a row of another table. */
  refers?: ForeignKey | null;
  /** Its type as the database writes it, e.g. `varchar(255)`. */
  type_name: string;
};

/**
 * A request to change the workspace or the view of it, or to interact
 * with a terminal.
 */
export type Command = {
  method: "events.subscribe";
  params: {
    events: Array<Topic>;
  };
} | {
  method: "project.create";
  params: {
    name?: string | null;
    root: string;
  };
} | {
  method: "project.remove";
  params: {
    project: ProjectId;
  };
} | {
  method: "project.set_color";
  params: {
    color: ProjectColor;
    project: ProjectId;
  };
} | {
  method: "project.set_hideable";
  params: {
    hideable: boolean;
    project: ProjectId;
  };
} | {
  method: "project.set_preview";
  params: {
    preview?: Preview | null;
    project: ProjectId;
  };
} | {
  method: "project.allow_preview_origin";
  params: {
    origin: string;
    project: ProjectId;
  };
} | {
  method: "project.set_root";
  params: {
    project: ProjectId;
    root: string;
  };
} | {
  method: "tab.create";
  params: {
    /** Where the tab starts; the project's folder if not given. */
    cwd?: string | null;
    launch?: Launch | null;
    project: ProjectId;
  };
} | {
  method: "database.open_sheet";
  params: {
    project: ProjectId;
    sheet: Sheet;
  };
} | {
  method: "plugin.open_tab";
  /** Names something a plugin shows: a panel or a page. */
  params: {
    plugin: PluginId;
    project: ProjectId;
    /** Its id within the plugin. */
    view: string;
  };
} | {
  method: "plugin.watch_views";
  params: {
    views: Array<PluginViewIn>;
  };
} | {
  method: "tab.close";
  params: {
    tab: TabId;
  };
} | {
  method: "project.move";
  params: {
    index: number;
    project: ProjectId;
  };
} | {
  method: "tab.move";
  params: {
    index: number;
    tab: TabId;
  };
} | {
  method: "pane.split";
  params: {
    axis: Axis;
    launch?: Launch | null;
    pane: PaneId;
  };
} | {
  method: "pane.close";
  params: {
    pane: PaneId;
  };
} | {
  method: "tab.resize_split";
  params: {
    path: Array<Branch>;
    ratio: number;
    tab: TabId;
  };
} | {
  method: "workspace.rename";
  params: {
    name: string;
    target: Target;
  };
} | {
  method: "files.watch";
  params: {
    folders: Array<string>;
  };
} | {
  method: "agent.watch";
  params: {
    panes: Array<PaneId>;
  };
} | {
  method: "agent.read_earlier";
  params: {
    before: string;
    pane: PaneId;
    session: string;
  };
} | {
  method: "agent.read_image";
  params: {
    index: number;
    pane: PaneId;
    session: string;
    tool: string;
  };
} | {
  method: "agent.read_work";
  params: {
    agent: AgentKind;
    project: ProjectId;
    session: string;
  };
} | {
  method: "agent.price_tokens";
  params: {
    agent: AgentKind;
    tokens: Array<WorkTokens>;
  };
} | {
  method: "files.find";
  params: {
    query: string;
    roots: Array<string>;
  };
} | {
  method: "screenshot.dismiss";
  params: {
    path: string;
  };
} | {
  method: "screenshot.clear";
} | {
  method: "terminal.watch";
  params: {
    panes: Array<PaneId>;
  };
} | {
  method: "notifications.set";
  params: {
    /**
     * The app is in the background: what it would show, it would
     * show as a notification.
     */
    away: boolean;
    /**
     * Where the device's push service reaches it; none to have no
     * notifications, e.g. as the user did not allow them.
     */
    push?: PushAddress | null;
  };
} | {
  method: "terminal.input";
  params: {
    input: PaneInput;
    pane: PaneId;
  };
} | {
  method: "agent.prompt";
  params: {
    /**
     * Files that come with it, such as photos, from a client that has
     * them where floon cannot read them: floon keeps them, and the
     * prompt names them where the agent reads them.
     */
    attachments?: Array<Attachment>;
    pane: PaneId;
    text: string;
  };
} | {
  method: "agent.answer";
  params: {
    /**
     * The options chosen, by their place in
     * `Question.options`: one, or more where
     * `Question.several` may be.
     */
    chosen?: Array<number>;
    /**
     * The answer the user wrote, where
     * `Question.own_answer` may be given.
     */
    own_answer?: string | null;
    pane: PaneId;
    question: string;
  };
} | {
  method: "agent.read_attachment";
  params: {
    file: string;
  };
} | {
  method: "agent.show_prompt";
  params: {
    pane: PaneId;
    prompt: PromptSought;
  };
} | {
  method: "agent.stop_seeking";
  params: {
    pane: PaneId;
  };
} | {
  method: "agent.interrupt";
  params: {
    pane: PaneId;
  };
} | {
  method: "agent.models";
  params: {
    pane: PaneId;
  };
} | {
  method: "agent.set_model";
  params: {
    /** The user knows that the conversation is read again. */
    confirmed?: boolean;
    /** The effort; without it, the agent's own for the model. */
    effort?: string | null;
    model: string;
    pane: PaneId;
  };
} | {
  method: "sharing.invite";
  params: {
    pane: PaneId;
  };
} | {
  method: "sharing.cancel_invite";
  params: {
    invite: InviteId;
  };
} | {
  method: "sharing.allow";
  params: {
    ask: AskId;
  };
} | {
  method: "sharing.deny";
  params: {
    ask: AskId;
  };
} | {
  method: "sharing.give_writing";
  params: {
    pane: PaneId;
    person: PersonId;
  };
} | {
  method: "sharing.take_writing";
  params: {
    pane: PaneId;
  };
} | {
  method: "sharing.remove_guest";
  params: {
    pane: PaneId;
    person: PersonId;
  };
} | {
  method: "sharing.stop";
  params: {
    pane: PaneId;
  };
} | {
  method: "sharing.share_web_app";
  params: {
    pane: PaneId;
    shared: boolean;
  };
} | {
  method: "sharing.ask_to_write";
  params: {
    pane: PaneId;
  };
} | {
  method: "sharing.give_back_writing";
  params: {
    pane: PaneId;
  };
} | {
  method: "sharing.leave";
  params: {
    pane: PaneId;
  };
} | {
  method: "sync.set_project";
  params: {
    mode: SyncMode;
    project: ProjectId;
  };
} | {
  method: "sync.set";
  params: {
    mode: SyncMode;
    pane: PaneId;
  };
} | {
  method: "sync.now";
  params: {
    pane: PaneId;
  };
} | {
  method: "sync.list";
} | {
  method: "sync.continue";
  params: {
    project: ProjectId;
    version: string;
  };
} | {
  method: "window.use";
  params: {
    change: WindowUse;
  };
} | {
  method: "floon.stop";
} | ViewCommand | FileOp | GitRequest | DatabaseRequest | DiskRequest | DeviceRequest | VisitRequest | UpdateRequest | PluginRequest | UiRequest | AccountRequest;

/** The files commits changed. */
export type CommitFiles = {
  files: Array<ChangedFile>;
  /** The commit's whole message, for one commit alone. */
  message?: string | null;
};

/** A commit, as lists show it. */
export type CommitInfo = {
  author: string;
  /** The full hash. */
  id: string;
  /** The first line of its message. */
  summary: string;
  /** When it was made, in seconds since the Unix epoch. */
  time: number;
};

/** A connection the user saves for a project: all of it, password too. */
export type ConnectionSettings = {
  /**
   * The database on the server, or the file's path, relative to the
   * project's folder or absolute.
   */
  database?: string;
  host?: string;
  /** The saved connection it replaces; none for a new one. */
  id?: string | null;
  kind?: DatabaseKind | null;
  name: string;
  /** Kept as it was when not given again. */
  password?: string | null;
  port?: number | null;
  /**
   * The SSH server the database is reached through; none to connect
   * directly. The host and port above are then as that server sees them.
   */
  ssh?: SshSettings | null;
  user?: string;
};

/** Where a connection comes from. */
export type ConnectionSource = {
  file: string;
  type: "env";
} | {
  type: "saved";
};

/** What changed in a conversation since the last one sent, or all of it. */
export type ConversationUpdate = {
  agent: AgentKind;
  /** Earlier entries were left out. */
  earlier: boolean;
  entries: Array<Entry>;
  /**
   * Whether `entries` holds the whole conversation, which replaces what
   * the client had: the first time, and when the conversation changed
   * other than by going on. Else `entries` holds the entries that
   * changed, which replace those with their id, and the new ones, which
   * follow in their order.
   */
  full: boolean;
  session: string;
  /**
   * `Conversation.waiting`, all of it, in every update: one without
   * it leaves none waiting.
   */
  waiting?: Array<Entry>;
};

/** Visible cursor in viewport coordinates. */
export type Cursor = {
  blinking: boolean;
  shape: CursorShape;
  x: number;
  y: number;
};

/** Cursor shape requested by the running program. */
export type CursorShape = "block" | "bar" | "underline";

/** The columns of a table. */
export type DatabaseColumns = {
  columns: Array<ColumnInfo>;
};

/** A database of a project, as floon tells of it: never with its password. */
export type DatabaseConnection = {
  /**
   * Where it is, in short, to tell it apart from others of its name:
   * `.env`, `127.0.0.1`, `db.example.com:3307`, `via deploy-box` or
   * `database/app.sqlite`.
   */
  detail?: string;
  /** Names it in requests, within its project. */
  id: string;
  kind: DatabaseKind;
  /** What it is called: the database's name, or the one the user gave. */
  name: string;
  /**
   * Its project runs in production, as its `.env` says: every change
   * asks first.
   */
  production?: boolean;
  source: ConnectionSource;
  /** Where it is, e.g. `root@127.0.0.1:3306/shop`, or a file's path. */
  target: string;
  /**
   * The user allowed changing it: statements that write run, and its
   * tables' rows can be edited. Read only until then.
   */
  writable?: boolean;
};

/** A project's databases. */
export type DatabaseConnections = {
  connections: Array<DatabaseConnection>;
};

/** The text of a console. */
export type DatabaseConsole = {
  text: string;
};

/** How many rows there are. */
export type DatabaseCount = {
  /** Of a statement: the cursor its rows are now read from. */
  cursor?: number | null;
  rows: number;
};

/** The rows changed; or, previewed, what would run. */
export type DatabaseEdited = {
  /** How long it took. */
  millis: number;
  /** As a person would write them. */
  statements: Array<string>;
};

/**
 * The changes now held for a tab. An edit asked for while they
 * were being submitted is not among them.
 */
export type DatabaseEdits = {
  edits: Edits;
};

/** The kind of database, which is the driver that reads it. */
export type DatabaseKind = "my_sql" | "maria_db" | "postgres" | "sqlite";

/** A statement ran. */
export type DatabaseRan = {
  /** Its rows are read on from this cursor. */
  cursor?: number | null;
  /** How long it took. */
  millis: number;
  result: StatementResult;
};

/** What a client asks of a project's databases. */
export type DatabaseRequest = {
  method: "database.connections";
  params: {
    project: ProjectId;
  };
} | {
  method: "database.tables";
  params: {
    connection: string;
    project: ProjectId;
  };
} | {
  method: "database.columns";
  params: {
    connection: string;
    project: ProjectId;
    table: string;
  };
} | {
  method: "database.table_details";
  params: {
    connection: string;
    project: ProjectId;
    table: string;
  };
} | {
  method: "database.rows";
  params: {
    connection: string;
    project: ProjectId;
    query: RowsQuery;
    table: string;
  };
} | {
  method: "database.count";
  params: {
    connection: string;
    filter?: string;
    project: ProjectId;
    table: string;
  };
} | {
  method: "database.test_connection";
  params: {
    project: ProjectId;
    settings: ConnectionSettings;
  };
} | {
  method: "database.save_connection";
  params: {
    project: ProjectId;
    settings: ConnectionSettings;
  };
} | {
  method: "database.remove_connection";
  params: {
    connection: string;
    project: ProjectId;
  };
} | {
  method: "database.connection_settings";
  params: {
    connection: string;
    project: ProjectId;
  };
} | {
  method: "database.run";
  params: {
    connection: string;
    cursor?: number | null;
    limit: number;
    offset?: number;
    project: ProjectId;
    statement: Statement;
  };
} | {
  method: "database.count_run";
  params: {
    connection: string;
    cursor?: number | null;
    project: ProjectId;
    statement: Statement;
  };
} | {
  method: "database.release";
  params: {
    cursor: number;
    project: ProjectId;
  };
} | {
  method: "database.value";
  params: {
    connection: string;
    of: ValueOf;
    project: ProjectId;
  };
} | {
  method: "database.console";
  params: {
    connection: string;
    project: ProjectId;
  };
} | {
  method: "database.save_console";
  params: {
    connection: string;
    project: ProjectId;
    text: string;
  };
} | {
  method: "database.trust_host";
  params: {
    host: string;
    key: string;
    port: number;
    project: ProjectId;
  };
} | {
  method: "database.set_writable";
  params: {
    connection: string;
    project: ProjectId;
    writable: boolean;
  };
} | {
  method: "database.begin";
  params: {
    connection: string;
    project: ProjectId;
  };
} | {
  method: "database.commit";
  params: {
    project: ProjectId;
    transaction: number;
  };
} | {
  method: "database.rollback";
  params: {
    project: ProjectId;
    transaction: number;
  };
} | {
  method: "database.change_rows";
  params: {
    changes: Array<RowChange>;
    confirmed?: boolean;
    connection: string;
    /**
     * Only says the statements it would run, as
     * the result, running none.
     */
    preview?: boolean;
    project: ProjectId;
    table: string;
  };
} | {
  method: "database.hold_edit";
  params: {
    edit: RowEdit;
    project: ProjectId;
    tab: TabId;
  };
} | {
  method: "database.submit_edits";
  params: {
    confirmed?: boolean;
    preview?: boolean;
    project: ProjectId;
    tab: TabId;
  };
};

/** Rows of a table. */
export type DatabaseRows = {
  page: Page;
};

/** The connection is saved. */
export type DatabaseSaved = {
  /** Its id. */
  connection: string;
};

/** How a connection is set up. */
export type DatabaseSettings = {
  settings: ConnectionSettings;
};

/** What a database knows of a table. */
export type DatabaseTableDetails = {
  details: TableDetails;
};

/** The tables and views of a database. */
export type DatabaseTables = {
  tables: Array<TableInfo>;
};

/** Connected. */
export type DatabaseTested = {
  /** How long it took. */
  millis: number;
  /** The server and its version, e.g. "MariaDB 11.4.2". */
  server: string;
};

/** A transaction begun, to run statements in. */
export type DatabaseTransaction = {
  transaction: number;
};

/** A value whole. */
export type DatabaseValue = {
  cell: Cell;
  /** Of a statement: the cursor its rows are now read from. */
  cursor?: number | null;
};

/** What deleting a branch does. */
export type DeleteCheck = {
  /** To carry out with `git.delete_branch`. */
  plan: DeletePlan;
};

/**
 * What deleting a local branch does, as checked: only its name goes, as
 * every commit of it is on another branch or tag too.
 */
export type DeletePlan = {
  branch: string;
  /** The commit it points at, when checked. */
  commit: string;
  /** The branch it tracked is gone from the remote. */
  gone?: boolean;
  /**
   * A branch or tag that has all its commits, e.g. `main` or
   * `origin/feature`.
   */
  kept_on: string;
  repository: string;
};

/** A repository in short. */
export type Described = {
  /** The branch checked out; none for a commit without one. */
  branch?: string | null;
  /** The folder it is checked out in. */
  folder: string;
  /** The commit checked out, by its full hash; none before the first. */
  head?: string | null;
  /** The one the branch is pushed to first. */
  remotes: Array<Remote>;
};

/** Names a paired device: its public key, as text. */
export type DeviceId = string;

/**
 * What the user does about their devices. What came of it shows in
 * `Devices`.
 */
export type DeviceRequest = {
  method: "device.pair";
} | {
  method: "device.stop_pairing";
} | {
  method: "device.answer";
  params: {
    allow: boolean;
  };
} | {
  method: "device.remove";
  params: {
    device: DeviceId;
  };
} | {
  method: "device.pause";
  params: {
    device: DeviceId;
    paused: boolean;
  };
};

/** The user's devices, and how floon reaches them. */
export type Devices = {
  /** The relay's address, e.g. `wss://relay.floon.dev`. */
  address: string;
  /** A device that paired and waits for the user's decision. */
  asking?: PairingAsk | null;
  devices: Array<PairedDevice>;
  /** The open invite to pair. */
  invite?: PairingInvite | null;
  /** What went wrong, for the user. */
  problem?: string | null;
  relay: RelayState;
  /**
   * Whether this floon serves devices: of several windows on a
   * computer, only the first does. Without, the rest is empty.
   */
  served: boolean;
};

export type DiffLine = {
  /**
   * The parts of a changed line that differ from the line it replaced
   * or that replaced it, as byte ranges of `text`; empty where the whole
   * line changed.
   */
  changed?: Array<[number, number]>;
  kind: LineKind;
  /** Its number after, if it is there. */
  new?: number | null;
  /** Its number before, if it was there. */
  old?: number | null;
  text: string;
};

/** Whose changes a diff shows. */
export type DiffSource = {
  of: "work_tree";
  path: string;
  repository: string;
} | {
  commit: string;
  of: "commit";
  path: string;
  repository: string;
  since?: string | null;
};

/**
 * Which way commits go between a branch and its remote branch, as of the
 * last fetch.
 */
export type Direction = {
  incoming: {
    upstream: string;
  };
} | {
  outgoing: {
    upstream?: string | null;
  };
};

/** A question about the disk. */
export type DiskRequest = {
  method: "disk.check_folder";
  params: {
    folder: string;
  };
} | {
  method: "disk.find_folders";
  params: {
    typed: string;
  };
} | {
  method: "disk.create_folder";
  params: {
    folder: string;
  };
} | {
  method: "disk.inspect_file";
  params: {
    path: string;
  };
} | {
  method: "disk.read_screenshot";
  params: {
    height: number;
    path: string;
    width: number;
  };
};

/** The result of a request there is nothing to say of: an empty object. */
export type Done = Record<string, unknown>;

/** Entries of a conversation that came before one. */
export type Earlier = {
  /** Whether more came before them. */
  earlier: boolean;
  /** In order, the oldest first. */
  entries: Array<Entry>;
};

/** The changes held for a table. */
export type Edits = {
  /** Rows added, each with the values set in it. */
  added: Array<[number, Array<Set>]>;
  /** Rows read marked to delete, each with its values as read. */
  deleted: Array<[Array<[string, string]>, Array<[string, Value]>]>;
  next: number;
  /** What was done, to undo it, the last last. */
  steps: Array<Step>;
  /** Values set in rows read, by their keys, in the order first set. */
  updates: Array<[Array<[string, string]>, Array<Set>]>;
};

/** How hard a model thinks, as the agent offers it. */
export type EffortChoice = {
  /** Names it in `agent.set_model`, e.g. `xhigh`. */
  id: string;
  /** What people call it, e.g. `Extra high`. */
  name: string;
};

/** One thing said or done in a conversation. */
export type Entry = {
  /** When, in milliseconds since 1970, where the agent records it. */
  at?: number | null;
  /**
   * Names the entry within its session: an entry that changes, like a
   * tool call that finished, keeps it.
   */
  id: string;
} & ({
  /**
   * The files that came with it from a device, which `text` no
   * longer names.
   */
  files?: Array<PromptFile>;
  /** How many images came with it. */
  images?: number;
  text: string;
  type: "prompt";
} | {
  text: string;
  type: "reply";
} | {
  /** What it changed in a file, where it edited or wrote one. */
  change?: FileChange | null;
  /**
   * How many images it returned: a screenshot the agent took, a
   * picture it opened. Each is read when shown (`agent.read_image`).
   */
  images?: number;
  /** The agent's name of the tool, e.g. `Bash` or `Edit`. */
  name: string;
  /** The start of what it returned. */
  output?: string | null;
  state: ToolState;
  /** What it works on, in a line: the command, the file, the pattern. */
  summary: string;
  type: "tool";
} | {
  note: Note;
  /** Says more, where there is more to say: an error's message. */
  text?: string | null;
  type: "note";
});

export type EntryKind = "folder" | "file";

/**
 * What kind of thing went wrong, for a client to react to; the
 * message says it for people. By name in an error's `data.kind`.
 */
export type ErrorCode = "parse_error" | "invalid_request" | "method_not_found" | "invalid_params" | "internal" | "not_initialized" | "unsupported_protocol" | "window_open" | "not_allowed" | "not_found" | "cancelled" | "not_a_folder" | "cannot_start" | "cannot_change_file" | "cannot_read_file" | "cannot_save" | "no_agent" | "question_gone" | "git_refused" | "git_failed" | "database_failed" | "unknown_host" | "needs_confirmation" | "transaction_over" | "change_failed" | "plugin_refused" | "plugin_failed" | "unreachable" | "declined";

/** What came back, also where the host says that it failed. */
export type Fetched = {
  /** As text; empty without one. */
  body: string;
  /** By their names in lower case. */
  headers: Record<string, string>;
  /** Whether git had a sign-in for the host. */
  signed_in: boolean;
  /** E.g. 200, or 404 where there is no such thing or it is hidden. */
  status: number;
};

/**
 * What a tool changed in a file: the parts that changed, with the lines
 * around them, as git's diffs show them.
 */
export type FileChange = {
  /** How many lines it added and removed, all told. */
  added: number;
  /** The file was made, not changed: every line is new. */
  created?: boolean;
  /** Lines were left out of `hunks`, the change being long. */
  cut?: boolean;
  hunks: Array<Hunk>;
  removed: number;
};

/** A file's content. */
export type FileData = {
  /** In standard base64. */
  data: string;
};

/** The changes of one file, in hunks of lines. */
export type FileDiff = {
  /** A binary file: no lines to show. */
  binary?: boolean;
  hunks: Array<Hunk>;
  /** Where it was before, if it moved. */
  old_path?: string | null;
  /** Too long to show whole: only its start is here. */
  truncated?: boolean;
};

/** A file or folder that matches. */
export type FileMatch = {
  kind: EntryKind;
  path: string;
  /**
   * Where the query matched: char indices into the path relative to
   * `root`, ascending.
   */
  positions: Array<number>;
  /** The searched folder it is in. */
  root: string;
};

/**
 * A change on disk. The engine reports failures as
 * `Event.Error`; file browsers see the result in the
 * listings of the folders they watch.
 */
export type FileOp = {
  method: "files.create_file";
  params: {
    path: string;
  };
} | {
  method: "files.create_folder";
  params: {
    path: string;
  };
} | {
  method: "files.rename";
  params: {
    from: string;
    to: string;
  };
} | {
  method: "files.trash";
  params: {
    path: string;
  };
};

/** How a file differs from what git last committed. */
export type FileStatus = "modified" | "added" | "untracked" | "renamed" | "deleted" | "conflicted";

/** Names another floon: its public key, as text. */
export type FloonId = string;

/**
 * What a folder contains, sorted for display: folders first, then files,
 * each by name as people read them ("file2" before "file10").
 */
export type Folder = {
  entries: Array<FolderEntry>;
  /** Why the folder could not be read, e.g. that access is denied. */
  error?: string | null;
};

export type FolderEntry = {
  /** Left out of version control, e.g. by `.gitignore`. */
  ignored?: boolean;
  kind: EntryKind;
  /** A symbolic link to what `kind` says. */
  link?: boolean;
  name: string;
};

/** The column of another table a column refers to, by a foreign key. */
export type ForeignKey = {
  column: string;
  table: string;
};

/** The best matches of a query. */
export type Found = {
  /** Some folder is still being read; more may match soon. */
  indexing?: boolean;
  /** Best first; at most a few hundred. */
  matches: Array<FileMatch>;
  /** How many entries matched in all. */
  total: number;
  /** Some folder holds too much to be searched completely. */
  truncated?: boolean;
};

/** A folder a project may be in. */
export type FoundFolder = {
  /**
   * When something was last done in it, in seconds since 1970; 0 where
   * that cannot be told.
   */
  changed: number;
  path: string;
  /** Which chars of `shown` matched what was typed. */
  positions: Array<number>;
  /** Whether it is a git repository. */
  repository: boolean;
  /** Its path to show, with `~` for the home folder. */
  shown: string;
};

/** Folders found. */
export type FoundFolders = {
  /**
   * The one typed, where there is none yet and it could be made:
   * its path, with `~` for the home folder.
   */
  create?: string | null;
  /** Best first. */
  folders: Array<FoundFolder>;
};

/** What a request changes, for showing that it runs and what failed. */
export type GitAction = "update" | "commit" | "push" | "fetch" | "switch" | "branch" | "delete";

/** A git operation was carried out. */
export type GitDone = {
  /** Says what it did, e.g. "Pushed 2 commits to origin/main". */
  summary: string;
};

/** More of `ErrorCode.GitRefused`. */
export type GitRefusedData = {
  refusal: Refusal;
};

/** What the user asks of git. */
export type GitRequest = {
  method: "git.check_update";
  params: {
    repository: string;
  };
} | {
  method: "git.update";
  params: {
    plan: UpdatePlan;
  };
} | {
  method: "git.commit";
  params: {
    files: Array<string>;
    message: string;
    repository: string;
  };
} | {
  method: "git.check_push";
  params: {
    repository: string;
  };
} | {
  method: "git.push";
  params: {
    plan: PushPlan;
  };
} | {
  method: "git.diff";
  params: {
    source: DiffSource;
  };
} | {
  method: "git.commit_files";
  params: {
    commit: string;
    repository: string;
    since?: string | null;
  };
} | {
  method: "git.describe";
  params: {
    /** The repository, or a folder in it. */
    repository: string;
  };
} | {
  method: "git.branches";
  params: {
    fetch: boolean;
    repository: string;
  };
} | {
  method: "git.check_switch";
  params: {
    branch: string;
    remote: boolean;
    repository: string;
  };
} | {
  method: "git.switch";
  params: {
    plan: SwitchPlan;
  };
} | {
  method: "git.create_branch";
  params: {
    name: string;
    repository: string;
  };
} | {
  method: "git.check_delete_branch";
  params: {
    branch: string;
    repository: string;
  };
} | {
  method: "git.delete_branch";
  params: {
    plan: DeletePlan;
  };
} | {
  method: "git.history";
  params: {
    branch?: string | null;
    remote?: boolean;
    repository: string;
  };
} | {
  method: "git.incoming";
  params: {
    repository: string;
  };
} | {
  method: "git.outgoing";
  params: {
    repository: string;
  };
};

/**
 * What git says about the files of one repository that differ from its
 * last commit.
 */
export type GitStatus = {
  /** The branch checked out, or the short commit hash when detached. */
  branch?: string | null;
  /** No branch is checked out: `branch` is a commit. */
  detached?: boolean;
  /**
   * By absolute path; a folder ends up here when nothing in it is
   * tracked.
   */
  files: Record<string, FileStatus>;
  /** The commit checked out, by its full hash; none before the first. */
  head?: string | null;
  /** What git is in the middle of, if anything. */
  operation?: Operation | null;
  /** Without an upstream, the commits a push would publish, if any. */
  unpublished?: Unpublished | null;
  /** How the branch stands against the one it tracks, if it tracks one. */
  upstream?: Upstream | null;
};

/**
 * Size of a terminal grid in cells, plus the pixel size of one cell
 * (needed for image protocols and size reports; `0` means unknown).
 */
export type GridSize = {
  cell_height_px: number;
  cell_width_px: number;
  cols: number;
  rows: number;
};

/**
 * The commits of a branch, newest first, for looking through them; or
 * only those that one side has of a branch and the remote branch it goes
 * with: incoming, which an update brings in, or outgoing, which a push
 * sends.
 */
export type History = {
  /**
   * The branch, e.g. `main`, or `origin/dev` for a remote's; `None` for
   * the commit checked out on no branch.
   */
  branch?: string | null;
  /** At most a few hundred. */
  commits: Array<CommitInfo>;
  /**
   * Which way the commits listed go, where they are incoming or
   * outgoing; `None` for all of a branch's.
   */
  direction?: Direction | null;
  /** Older commits are not listed. */
  more?: boolean;
  repository: string;
  /** The ids of those listed that no remote has yet: not pushed. */
  unpushed?: Array<string>;
};

/** Changed lines and the unchanged ones around them. */
export type Hunk = {
  /** The line git names it by, e.g. the function it is in. */
  context: string;
  lines: Array<DiffLine>;
  new_start: number;
  old_start: number;
};

/** An image. */
export type ImageData = {
  /** Its content, in standard base64. */
  data: string;
  /** Its type, e.g. `image/png`. */
  media_type: string;
};

/** To whom: the result of `initialize`. */
export type Initialized = {
  /** The files `agent.prompt` takes; none where it takes none. */
  attachments?: AttachmentLimits | null;
  /** The version of the protocol both speak. */
  protocol: number;
  /** Raised with every addition to that version. */
  revision: number;
  /** What the client may do and be told of. */
  rights: Array<Right>;
  /** floon, and its version. */
  server: Program;
};

/** What a file holds. */
export type InspectedFile = {
  /** Whether it is text, to open in an editor. */
  text: boolean;
};

/** An open invite to join a session. */
export type Invite = {
  id: InviteId;
  /** What to open on the guest's phone or floon, once floon made it. */
  link?: string | null;
  pane: PaneId;
  /** When it expires, in seconds since 1970. */
  until: number;
};

/** Names an invite while it is open. */
export type InviteId = number;

/**
 * An invite opened, or kept open. Its link comes with `sharing.changed`,
 * once the relay knows it.
 */
export type Invited = {
  invite: InviteId;
};

/** Where a join is. */
export type Joining = {
  state: "connecting";
} | {
  code: string;
  state: "asking";
} | {
  state: "failed";
  why: string;
};

/** A key, independent of the UI toolkit and the emulator backend. */
export type KeyCode = "enter" | "tab" | "backspace" | "escape" | "up" | "down" | "left" | "right" | "home" | "end" | "page_up" | "page_down" | "insert" | "delete" | {
  char: string;
} | {
  f: number;
};

/** A key press to be delivered to the program running in a terminal. */
export type KeyInput = {
  code: KeyCode;
  modifiers: Modifiers;
};

/** What a new tab or pane runs in its shell. */
export type Launch = {
  agent: AgentKind;
  prompt?: string | null;
  type: "agent";
} | {
  agent: AgentKind;
  id: string;
  type: "resume";
} | {
  editor: string;
  file: string;
  type: "edit";
} | {
  command: string;
  /** What the pane is called; without it, by what runs. */
  name?: string | null;
  type: "run";
  /**
   * Gives it all the room there is, e.g. for a game: the sidebars
   * are folded while its tab shows, and as before beside any other
   * and once the pane closes. The user can open them all the same.
   */
  wide?: boolean;
};

/** A layout tree: either a single pane or a split into two sub-layouts. */
export type Layout = {
  pane: PaneId;
} | {
  split: Split;
};

/**
 * A row of the screen, from its left edge. Columns after the last run are
 * blank in the default colors.
 */
export type Line = {
  runs: Array<Run>;
  y: number;
};

export type LineKind = "context" | "added" | "removed";

/** Why an installation does not update itself. */
export type Managed = {
  by: "development";
} | {
  by: "disabled";
} | {
  by: "package_manager";
  name: string;
};

/** A model an agent offers. */
export type ModelChoice = {
  /**
   * The efforts it takes, from the least; none where it takes no
   * choice of effort.
   */
  efforts?: Array<EffortChoice>;
  /**
   * The family it is shown under, e.g. `Opus`, after the models before
   * it of the same family, newest first; none where the agent offers no
   * family of more than one model.
   */
  group?: string | null;
  /** Names it in `agent.set_model`. */
  id: string;
  /** What people call it, e.g. `Opus 5.6`. */
  name: string;
};

/** The model a session uses, and its effort. */
export type ModelInUse = {
  /**
   * An `EffortChoice.id` of it, where it takes one and floon can
   * tell.
   */
  effort?: string | null;
  /** A `ModelChoice.id`. */
  model: string;
};

export type Modifiers = Array<"shift" | "alt" | "ctrl" | "super">;

/** What happened with the mouse. */
export type MouseAction = "scroll_up" | "scroll_down" | {
  press: MouseButton;
} | {
  release: MouseButton;
} | {
  drag: MouseButton;
} | "move";

/** Mouse buttons a program can receive. */
export type MouseButton = "left" | "middle" | "right";

/** A mouse event in cell coordinates relative to the terminal grid. */
export type MouseInput = {
  action: MouseAction;
  modifiers: Modifiers;
  x: number;
  y: number;
};

/** A later sync from another computer. */
export type Newer = {
  /** When, in seconds since the Unix epoch. */
  at: number;
  /** That computer's name. */
  computer: string;
};

/** More of `ErrorCode.NotAllowed`. */
export type NotAllowedData = {
  /** The right the client lacks, if it is that. */
  right?: Right | null;
};

/** What happened in a conversation besides what was said. */
export type Note = "compacted" | "interrupted" | "error";

/** Something to tell the user once. */
export type Notice = {
  /** Counts up, so that an interface tells only the new ones. */
  number: number;
  text: string;
};

/** What a request opened. */
export type Opened = {
  /** The pane made; none for a tab that shows a table or a console. */
  pane?: PaneId | null;
  project: ProjectId;
  /** Its tab; none for a project without one. */
  tab?: TabId | null;
};

/**
 * An operation git is in the middle of. floon leaves finishing it to git
 * tools, and does nothing else in the repository meanwhile.
 */
export type Operation = "merge" | "rebase" | "cherry_pick" | "revert" | "bisect";

/** A column to sort rows by. */
export type Order = {
  column: string;
  descending?: boolean;
};

/** What the receiver shows, from its view of the workspace. */
export type Overview = {
  /** How many projects are hidden. */
  hidden: number;
  /** Every pane's status and label. */
  panes: Record<string, Summary>;
  /** The projects shown, in their order; the others are hidden. */
  projects: Array<ProjectId>;
  /** Every tab's: its most urgent pane's status, and its label. */
  tabs: Record<string, Summary>;
  /**
   * The agents waiting for the user, in the projects shown, in the
   * workspace's order.
   */
  waiting: Array<PaneId>;
  /** The agents working, in the projects shown. */
  working: Array<PaneId>;
};

/** Rows of a table, as asked for. */
export type Page = {
  columns: Array<ColumnInfo>;
  /** The columns of its primary key, by index; empty if it has none. */
  key?: Array<number>;
  /** More rows follow. */
  more: boolean;
  /** Rows skipped before these. */
  offset: number;
  /** Each row's values, a value per column. */
  rows: Array<Array<Cell>>;
};

/** A paired device. */
export type PairedDevice = {
  connected: boolean;
  id: DeviceId;
  name: string;
  /** Disconnected by the user, until let in again. */
  paused: boolean;
  platform: string;
  /** When it was last connected, in seconds since 1970. */
  seen?: number | null;
};

/** Where pairing this computer with another floon is. */
export type Pairing = {
  state: "connecting";
} | {
  code: string;
  state: "asking";
} | {
  floon: string;
  state: "paired";
} | {
  state: "failed";
  why: string;
};

/** A device that asks to work with floon. */
export type PairingAsk = {
  /** Shown on both screens: allow only if they match. */
  code: string;
  name: string;
  platform: string;
  /** A floon on another computer, which is given the sync key too. */
  syncs: boolean;
};

/** An invite to pair a device. */
export type PairingInvite = {
  /** What the phone scans as a QR code, or the other computer is given. */
  link: string;
  /** When it expires, in seconds since 1970. */
  until: number;
};

/** One terminal. */
export type Pane = {
  /** Working directory to start in (kept up to date while running). */
  cwd: string;
  /**
   * Whether it is there for one program alone, which took the place of
   * its shell: it closes with the program, and is gone when floon starts
   * again.
   */
  fleeting?: boolean;
  id: PaneId;
  /** Name given by the user; otherwise the UI shows the running program. */
  name?: string | null;
  /**
   * The agent session that runs in the pane, where known: continued in
   * it when floon starts again.
   */
  session?: SessionRef | null;
  /** Who else works in it, if anyone. */
  share?: Share | null;
  /**
   * Whether what runs in it wants all the room there is: the sidebars
   * are folded while its tab shows, unless the user opens them there.
   */
  wide?: boolean;
};

/** What the program in a pane is doing. */
export type PaneActivity = {
  /** The foreground program is a coding agent. */
  agent?: AgentActivity | null;
  /** Git branch of the pane's folder. */
  branch?: string | null;
  /** A program other than the shell runs in the foreground. */
  busy: boolean;
  /** Name of the foreground program, e.g. `bash` or `claude`. */
  program: string;
};

/** Identifies a pane (one terminal). */
export type PaneId = string;

/** Input for a single terminal. */
export type PaneInput = {
  key: KeyInput;
} | {
  mouse: MouseInput;
} | {
  paste: string;
} | {
  resize: GridSize;
} | {
  scroll: Scroll;
};

/** Something an area of a sidebar can show. */
export type Panel = "projects" | "files" | "git" | "database" | {
  plugin: PluginView;
};

/** Where a panel opens. */
export type PanelPlace = {
  tab_before: Panel;
} | {
  tab_after: Panel;
} | {
  new_area: {
    /**
     * A panel of the area it goes above, which may be its own; below
     * all without one.
     */
    above?: Panel | null;
    side: SidebarSide;
  };
};

/** Someone a session was shared with, as they named themselves. */
export type Person = {
  id: PersonId;
  name: string;
};

/** Identifies a person a session is shared with. */
export type PersonId = string;

/** A picture. */
export type Picture = {
  /** Its content, in standard base64. */
  data: string;
  /** Its type, e.g. `image/png`. */
  media_type: string;
};

/** A plugin the user added. */
export type Plugin = {
  about: PluginAbout;
  /** What it asks for. */
  access: PluginAccess;
  commands?: Array<PluginCommand>;
  /** Whether the user turned it on. */
  enabled: boolean;
  /**
   * Whether that lets it do all the user may, if only in a roundabout
   * way: an agent it may prompt runs as the user.
   */
  full_access: boolean;
  id: PluginId;
  /** What it says about projects, tabs and terminals. */
  marks?: Array<PluginMark>;
  settings?: Array<PluginSetting>;
  source: PluginSource;
  state: PluginState;
  /** A newer version there is, if floon found one. */
  update?: string | null;
  /** What it can show. */
  views?: Array<PluginViewInfo>;
};

/** What a plugin says of itself, for a list or a page about it. */
export type PluginAbout = {
  author?: string | null;
  categories?: Array<PluginCategory>;
  /** In one sentence. */
  description: string;
  /** Its website. */
  homepage?: string | null;
  /** Its logo, a file in its folder. */
  icon?: string | null;
  /** Pictures of it, files in its folder; the first stands for it. */
  images?: Array<string>;
  /** As an SPDX identifier, e.g. `MIT`. */
  license?: string | null;
  name: string;
  /** Where its code is. */
  repository?: string | null;
  version: string;
};

/** What a plugin may do, beside its own folder and what it keeps. */
export type PluginAccess = {
  /**
   * The hosts where it may do things as the user, e.g. `github.com`, by
   * `account.fetch`: with the sign-in git has there. floon asks the user
   * before it changes something.
   */
  accounts?: Array<string>;
  /** The hosts it may reach, e.g. `api.github.com` or `*.example.com`. */
  net: Array<string>;
  /** Files and folders it may read. */
  read: Array<string>;
  /** It may read the files of the user's projects, whichever these are. */
  read_projects?: boolean;
  /** What it may do in floon. */
  rights: Array<Right>;
  /**
   * Its program is held to none of this: it may do all the user may, as
   * it asks to, or as this computer cannot limit it.
   */
  unlimited: boolean;
  /** Files and folders it may read and change. */
  write: Array<string>;
};

/** Something the user can do in a view. */
export type PluginAction = {
  /** The plugin's name for it, which it is told when the user chose it. */
  action: string;
  title: string;
};

/** What was added. */
export type PluginAdded = {
  plugin: PluginId;
};

/** How much something is, at the end of its row. */
export type PluginAmount = {
  /** As it reads, e.g. `$1.80`. */
  text: string;
  /** With the usual ones quiet, those that matter stand out. */
  tone?: PluginTone;
};

/** What the user answered. */
export type PluginAnswered = {
  /** Whether they said yes, and did not cancel. */
  confirmed: boolean;
  /** What they filled in, by field; one left empty is left out. */
  values?: Record<string, PluginValue>;
};

/** A question that waits for the user. */
export type PluginAsks = {
  /** What yes is called, e.g. `Merge`. */
  confirm?: string | null;
  /** What the user fills in; none for a plain yes or no. */
  fields?: Array<PluginField>;
  /** Who asks. */
  plugin: PluginId;
  /** Names it, for `plugin.answer`. */
  question: number;
  /** More about it. */
  text?: string | null;
  /** The question, e.g. `Merge #12?` */
  title: string;
};

/** A part of what a view shows. */
export type PluginBlock = {
  /**
   * What choosing it does, by the plugin's name for it: shows and
   * hides what it names.
   */
  action?: string | null;
  /** More about it, less visible, e.g. how much there is. */
  detail?: string | null;
  /**
   * Whether what it names shows, in a frame while it does; none for
   * one that only names it. Without an action it stays as it is.
   */
  expanded?: boolean | null;
  /**
   * Before the text, for what a view as a whole is about: it then
   * stands out as in floon's own tabs, where they begin with the
   * branch.
   */
  icon?: PluginIcon | null;
  /**
   * How far below others it stands: 1 for one that names a part of
   * what the heading at 0 before it names.
   */
  level?: number;
  /**
   * How what it names stands, as a dot after its text: for what is
   * under way or needs the user while that does not show.
   */
  status?: PluginTone | null;
  text: string;
  type: "heading";
} | {
  text: string;
  tone?: PluginTone;
  type: "text";
} | {
  /** Said in place of rows where there are none. */
  empty?: string | null;
  /**
   * Its newest row is the last, as in a chat: the view begins at its
   * end and stays there while rows come, until the user scrolls away.
   * Names what the rows are of, such as a session: with another name,
   * the view begins at its end again. Counts for the last list.
   */
  follow?: string | null;
  rows: Array<PluginRow>;
  type: "list";
} | {
  columns: Array<PluginColumn>;
  rows: Array<PluginCells>;
  type: "table";
} | {
  choices?: Array<PluginChoice>;
  search?: PluginSearch | null;
  type: "filters";
} | {
  figures: Array<PluginFigure>;
  type: "figures";
} | {
  /**
   * The points follow each other, such as days: columns side by
   * side, those of the last where not all have room. Else each is
   * a bar in a line of its own.
   */
  over_time?: boolean;
  points: Array<PluginPoint>;
  /**
   * What its amounts are of, e.g. `Agents` and `You`: a color each,
   * and named below it where there are several.
   */
  series: Array<string>;
  type: "chart";
} | {
  /** From 0 to 1; without it, no one knows. */
  done?: number | null;
  title?: string | null;
  type: "progress";
} | {
  buttons: Array<PluginAction>;
  type: "buttons";
} | {
  type: "editor";
} & PluginEditor | {
  keys: Array<PluginKey>;
  type: "keys";
};

/** What a plugin is for, to find it by. */
export type PluginCategory = "agents" | "appearance" | "databases" | "files" | "games" | "git" | "notifications" | "productivity" | "services" | "testing" | "other";

/** A row of a table. */
export type PluginCells = {
  /** What choosing the row does, by the plugin's name for it. */
  action?: string | null;
  /** What else can be done with it: its menu. */
  actions?: Array<PluginAction>;
  /** One for each column. */
  cells: Array<string>;
};

/** Several things of which one is chosen. */
export type PluginChoice = {
  /** The place of the one that is chosen. */
  chosen?: number | null;
  options: Array<PluginAction>;
  /** What is chosen, e.g. `Project`. */
  title: string;
};

/** A column of a table. */
export type PluginColumn = {
  /** Whether its cells are numbers, which line up at their end. */
  number?: boolean;
  title: string;
};

/** Something the user may have a plugin do. */
export type PluginCommand = {
  /**
   * Whether the user's coding agents are told of it. Not of what only
   * the user has use for, such as a game.
   */
  agents?: boolean;
  /** Names it within the plugin, e.g. `run-tests`. */
  id: string;
  /** The menus it is in, beside the list of all commands. */
  menus?: Array<PluginMenu>;
  /**
   * The texts it takes, in this order: for scripts and coding agents, on
   * the command line. An interface does not list it if it needs one.
   */
  takes?: Array<PluginText>;
  /** As the user reads it, e.g. `Run the tests`. */
  title: string;
};

/** What a view shows. */
export type PluginContent = {
  blocks: Array<PluginBlock>;
} | {
  failed: string;
};

/**
 * A text of any number of lines the user writes. What they type shows at
 * once; the plugin is told right after, one change at a time.
 */
export type PluginEditor = {
  /**
   * The plugin's name for a change of the text, which it is told with the
   * new text and with the one `before`.
   */
  action: string;
  /** What it is for, while empty, e.g. `Write something`. */
  hint?: string | null;
  /**
   * Names the text, such as a note: with another one, the cursor and what
   * can be undone start anew.
   */
  id: string;
  /**
   * What leaving the text does, by the plugin's name for it, such as going
   * back to a list: on Esc.
   */
  leave?: string | null;
  /**
   * It is Markdown: titles, links and tasks are shown as such, and a task
   * is ticked off with a click.
   */
  markdown?: boolean;
  /** The lines the user has not seen yet, from 0: they stand out. */
  new?: Array<number>;
  /**
   * What it says. Changed by the plugin while the user types, both changes
   * stay.
   */
  text: string;
};

/** Something the user fills in. */
export type PluginField = {
  /** Names it in the answer. */
  id: string;
  kind?: PluginSettingKind;
  /** What there is to choose from, for a choice. */
  options?: Array<string>;
  title: string;
  /** What it says before the user changed it. */
  value?: PluginValue | null;
};

/** A number that stands out. */
export type PluginFigure = {
  /** More about it, less visible. */
  detail?: string | null;
  /** What it is, in a word or two. */
  title: string;
  /** As it reads, e.g. `6 h 40`. */
  value: string;
};

/** A plugin a search found. */
export type PluginFound = {
  about: PluginAbout;
  /** What it asks for on this computer. */
  access: PluginAccess;
  /** As in `Plugin.full_access`. */
  full_access: boolean;
  id: PluginId;
  /** The address of the git repository its code is in. */
  repository: string;
};

/** An icon of an interface's own, drawn as it draws it elsewhere. */
export type PluginIcon = "branch";

/** Names a plugin, as its manifest does, e.g. `ci-status`. */
export type PluginId = string;

/** Something the user can do with a key of its own. */
export type PluginKey = {
  /** What it does, by the plugin's name for it. */
  action?: string | null;
  /** What there is to choose from first, in place of an action. */
  choices?: Array<PluginKeyChoice>;
  /** With Ctrl or Alt, e.g. `alt+enter`. Those of the interface come first. */
  key: string;
  /**
   * `{lines}` in it stands for the lines of the view's text that are
   * chosen, e.g. `Send {lines} to an agent`: an interface says which
   * those are, and the plugin is told their text.
   */
  title: string;
};

/** One of the things a key lets the user choose from. */
export type PluginKeyChoice = {
  /** The plugin's name for it. */
  action: string;
  /** More about it, less visible. */
  detail?: string | null;
  /** Whether a line sets it and those after it apart from those before. */
  divided?: boolean;
  title: string;
};

/** The end of a plugin's log. */
export type PluginLog = {
  /** Its last lines, the newest last; without control characters. */
  text: string;
};

/**
 * Something said about a project, tab, terminal or commit wherever it is
 * listed.
 */
export type PluginMark = {
  /** What it is about; without it, about all, and shown apart. */
  at?: PluginMarkAt | null;
  /**
   * The plugin's panel that says more, by its id: a click on the mark
   * opens it.
   */
  panel?: string | null;
  /**
   * Shows only the sign of its tone, and `text` when pointed at: it
   * leaves the name of what it is about more room.
   */
  sign?: boolean;
  /**
   * A word or two, e.g. `CI failed`. On a commit there may be room for
   * the sign of its tone only.
   */
  text: string;
  tone?: PluginTone;
};

/** What a mark is about. */
export type PluginMarkAt = {
  project: ProjectId;
} | {
  tab: TabId;
} | {
  pane: PaneId;
} | {
  commit: string;
} | {
  panel: {
    project: ProjectId;
    view: string;
  };
};

/** A menu a plugin's command may be in. */
export type PluginMenu = "project" | "terminal" | "file";

/**
 * A plugin's page, shown in a tab in place of terminals. Only clients that
 * may show plugins are sent such tabs.
 */
export type PluginPage = {
  plugin: PluginId;
  /**
   * What the page is called, to name its tab also while the plugin does
   * not run.
   */
  title: string;
  /** Its id within the plugin. */
  view: string;
};

/** Where a view shows. */
export type PluginPlace = "panel" | "tab";

/** A column or a bar of a chart. */
export type PluginPoint = {
  /**
   * What choosing it does, by the plugin's name for it. Only with a
   * pointer: there has to be another way to the same.
   */
  action?: string | null;
  /** How much, as it reads, e.g. `2 h 50`. */
  detail?: string | null;
  /** More about it, told where the user points at it. */
  hint?: string | null;
  /** What it is, e.g. `Mon`: short in a chart over time. */
  title: string;
  /** How much, for each of the chart's series; they add up. */
  values: Array<number>;
};

/** What a plugin asks the user. */
export type PluginQuestion = {
  /** What yes is called, e.g. `Merge`. */
  confirm?: string | null;
  /** What the user fills in; none for a plain yes or no. */
  fields?: Array<PluginField>;
  /** More about it. */
  text?: string | null;
  /** The question, e.g. `Merge #12?` */
  title: string;
};

/** What came of a command, or of something chosen in a view. */
export type PluginRan = {
  /**
   * Text for the user to paste elsewhere: the interface puts it on
   * their clipboard.
   */
  copy?: string | null;
  /** Said to the user, in one line; nothing where that shows by itself. */
  message?: string | null;
  /**
   * An address on the web the user goes on to: the interface opens it
   * in their browser.
   */
  open?: string | null;
  /**
   * Where the user goes on, such as a tab made for them: the interface
   * they chose it in shows that.
   */
  show?: Target | null;
  /**
   * Nothing was done, as the text that was changed says something else by
   * now: what the view shows next is that, for the interface to bring both
   * together and to tell it again.
   */
  stale?: boolean;
};

/** Where a plugin's code is for others. */
export type PluginRepository = {
  /** Its address as git takes it, over https or ssh. */
  address: string;
  /**
   * The tag, branch or commit to use, instead of the newest of its main
   * branch.
   */
  version?: string | null;
};

/**
 * What the user does about their plugins. What comes of it shows in
 * `Plugins`.
 */
export type PluginRequest = {
  method: "plugin.search";
  params: {
    text: string;
  };
} | {
  method: "plugin.add";
  params: {
    /**
     * What the user was shown that it asks for, and agreed to: it is
     * allowed right away, unless it asks for more.
     */
    allow?: PluginAccess | null;
    source: PluginSource;
  };
} | {
  method: "plugin.allow";
  params: {
    access: PluginAccess;
    plugin: PluginId;
  };
} | {
  method: "plugin.enable";
  params: {
    enabled: boolean;
    plugin: PluginId;
  };
} | {
  method: "plugin.restart";
  params: {
    plugin: PluginId;
  };
} | {
  method: "plugin.update";
  params: {
    plugin: PluginId;
  };
} | {
  method: "plugin.look_for_updates";
} | {
  method: "plugin.remove";
  params: {
    plugin: PluginId;
  };
} | {
  method: "plugin.run";
  /** What a command was chosen for, as far as it was for something. */
  params: {
    /** Its id. */
    command: string;
    /** The file or folder. */
    file?: string | null;
    /** The terminal. */
    pane?: PaneId | null;
    plugin: PluginId;
    /** The project it was chosen in. */
    project?: ProjectId | null;
    /** The texts it takes, in the order of its `takes`. */
    texts?: Array<string>;
  };
} | {
  method: "plugin.set";
  params: {
    plugin: PluginId;
    /** Its id. */
    setting: string;
    value?: PluginValue | null;
  };
} | {
  method: "plugin.read_log";
  params: {
    plugin: PluginId;
  };
} | {
  method: "plugin.act";
  /** Something a plugin shows, for a project. */
  params: {
    /** As the plugin named it. */
    action: string;
    /**
     * Names one of the client's own, beside the one that all others show:
     * what is chosen in it changes nothing there. For a look from a script,
     * say.
     */
    apart?: string | null;
    /**
     * For a change of an `editor`'s text, the one that was changed. The
     * plugin does nothing if it has another by now, and says so with
     * `stale`.
     */
    before?: string | null;
    plugin: PluginId;
    project: ProjectId;
    /**
     * What the user typed, for a field; the lines that are chosen, for
     * a key that is about them.
     */
    text?: string | null;
    /** Its id within the plugin. */
    view: string;
  };
} | {
  method: "plugin.answer";
  params: {
    question: number;
    /** What they filled in, by field. */
    values?: Record<string, PluginValue> | null;
  };
} | {
  method: "plugin.tell_agents";
  params: {
    tell: boolean;
  };
};

/** A row of a list. */
export type PluginRow = {
  /** What choosing the row does, by the plugin's name for it. */
  action?: string | null;
  /** What else can be done with it: its menu. */
  actions?: Array<PluginAction>;
  /** How much it is, to compare with the other rows. */
  amount?: PluginAmount | null;
  /**
   * Opens as a card: while it is `expanded`, it stands on a ground of its
   * own with the rows that belong to it. Rows with a `status` and those
   * without stand apart in it, and its detail and amount are at the end.
   * Choosing it again closes it, by its `fold`, and so does going on to
   * another row with the keys.
   */
  card?: boolean;
  /** More about it, less visible. */
  detail?: string | null;
  /**
   * How the detail is meant, where it says how the row stands: `busy`
   * for one that is under way, `new` for one with something the user has
   * not seen, a dot before it. Less loud than a `status`.
   */
  detail_tone?: PluginTone;
  /**
   * Whether the rows that belong to it are there; none for one that has
   * none. Choosing it is to show or hide them.
   */
  expanded?: boolean | null;
  /**
   * What showing and hiding them does, by the plugin's name for it, for
   * a row that does something else when chosen.
   */
  fold?: string | null;
  /**
   * How far below others it stands, for rows that make a tree: 1 for one
   * that belongs to the row at 0 before it.
   */
  level?: number;
  /**
   * What stands below it as it was printed, such as an error. Its first
   * line stands out.
   */
  output?: string | null;
  /**
   * How it stands, shown as a sign before its title; none for one
   * without a state.
   */
  status?: PluginTone | null;
  /**
   * All of what its title is short for, such as a message: a card shows
   * it in place of the title, the beginning of a long one at first.
   */
  text?: string | null;
  title: string;
  /**
   * How the title is meant: with those that matter less quiet, the others
   * are found at a glance.
   */
  tone?: PluginTone;
};

/** A field the user types into, to find something. */
export type PluginSearch = {
  /**
   * The plugin's name for what typing does, which it is told with the
   * text. Asked for again only once it is done: then with what the field
   * says by then.
   */
  action: string;
  /**
   * How much was found, e.g. `12 of 75`, or how much there is while
   * nothing is looked for.
   */
  found?: string | null;
  /** What it is for, while empty, e.g. `Search tasks`. */
  hint?: string | null;
  /**
   * What is looked for now. An interface shows what the user types at
   * once, and this where they are not typing.
   */
  text?: string;
};

/** Something about a plugin the user may set. */
export type PluginSetting = {
  /** More about it, in a sentence. */
  description?: string | null;
  /** Names it within the plugin, e.g. `token`. */
  id: string;
  /** Whether the user set it. */
  is_set: boolean;
  kind: PluginSettingKind;
  /** What there is to choose from, for a choice. */
  options?: Array<string>;
  title: string;
  /**
   * What counts now: what the user set, or its default. Never told of a
   * secret.
   */
  value?: PluginValue | null;
};

export type PluginSettingKind = "text" | "secret" | "number" | "switch" | "choice";

/** Where a plugin comes from. */
export type PluginSource = {
  folder: string;
} | {
  repository: PluginRepository;
} | {
  listed: PluginId;
};

/** How a plugin is. */
export type PluginState = {
  is: "off";
} | {
  is: "asks";
} | {
  is: "waiting";
} | {
  is: "preparing";
} | {
  is: "starting";
} | {
  is: "running";
} | {
  is: "ended";
} | {
  is: "failed";
  message: string;
};

/** A text a command takes. */
export type PluginText = {
  /** What it is, in a word or two, e.g. `note`. */
  name: string;
  /** It may be left out, also where others follow. */
  optional?: boolean;
};

/** How something is meant; each interface has its look for it. */
export type PluginTone = "plain" | "quiet" | "good" | "warning" | "bad" | "busy" | "new";

/** Something of a plugin the user opened or ran. */
export type PluginUse = {
  view: PluginView;
} | {
  command: {
    /** Its id within the plugin. */
    command: string;
    plugin: PluginId;
  };
};

/** What a setting is set to. */
export type PluginValue = boolean | number | string;

/** Names something a plugin shows: a panel or a page. */
export type PluginView = {
  plugin: PluginId;
  /** Its id within the plugin. */
  view: string;
};

/** Something a plugin shows, for a project. */
export type PluginViewIn = {
  /**
   * Names one of the client's own, beside the one that all others show:
   * what is chosen in it changes nothing there. For a look from a script,
   * say.
   */
  apart?: string | null;
  plugin: PluginId;
  project: ProjectId;
  /** Its id within the plugin. */
  view: string;
};

/** Something a plugin can show. */
export type PluginViewInfo = {
  /** Names it within the plugin, e.g. `pulls`. */
  id: string;
  place: PluginPlace;
  /** As the user reads it, e.g. `Pull requests`. */
  title: string;
};

/** The user's plugins, and how they are. */
export type Plugins = {
  /**
   * Whether the user's coding agents are told how to use the plugins:
   * they are, unless the user turned it off.
   */
  agents?: boolean;
  /** Why this computer cannot limit what a plugin's program does. */
  cannot_limit?: string | null;
  /**
   * Names the state of the public list that floon knows, once it does:
   * where it is another one, a search may find something else.
   */
  list?: string | null;
  /** By name. */
  plugins: Array<Plugin>;
  /** What plugins ask the user, the oldest first. */
  questions?: Array<PluginAsks>;
  /**
   * Whether this floon runs plugins: of several windows on a computer,
   * only the first does. Without, the rest is empty.
   */
  served: boolean;
};

/** What a search of the public list found. */
export type PluginsFound = {
  /** The best first; at most a hundred. */
  plugins: Array<PluginFound>;
  /** How many there are in all. */
  total: number;
};

/** Who is connected, of the people sessions are shared with. */
export type Presence = {
  online: Array<PersonId>;
};

/** The web app of a project, for devices to open. */
export type Preview = {
  /**
   * Where the browser opens it, e.g. `http://shop.localhost` or
   * `http://localhost:3000/admin`.
   */
  address: string;
  /**
   * Further servers its pages load from, e.g. `http://localhost:5173`
   * for Vite, `http://localhost:8080` for a WebSocket server.
   */
  also?: Array<string>;
  /** Whether devices may open it; turned off, the addresses are kept. */
  enabled: boolean;
};

/** A program, and its version. */
export type Program = {
  /** E.g. `floon-mobile`. */
  name: string;
  version: string;
};

/** A project: a named directory with its tabs. */
export type Project = {
  color: ProjectColor;
  /**
   * Whether the one shortcut that hides projects hides this one; see
   * `View.hides`.
   */
  hideable?: boolean;
  id: ProjectId;
  name: string;
  /** Its web app, for devices to open. */
  preview?: Preview | null;
  root: string;
  /** How its agent sessions sync, unless one is set on its own. */
  sync?: SyncMode;
  tabs: Array<Tab>;
};

/** Accent colors for projects, in order around the color wheel. */
export type ProjectColor = "red" | "orange" | "amber" | "yellow" | "lime" | "green" | "emerald" | "teal" | "cyan" | "sky" | "blue" | "indigo" | "violet" | "purple" | "fuchsia" | "pink";

/** Identifies a project. */
export type ProjectId = string;

/**
 * A file that came with a prompt from a device, kept by floon for a while:
 * `agent.read_attachment` reads it while it is.
 */
export type PromptFile = {
  /** Which kept file it is, for reading it. */
  id: string;
  /** Its name, as it came. */
  name: string;
};

/** The rows a prompt takes on the screen, as far as they show. */
export type PromptRows = {
  /** It begins above the screen: only the rest of it shows. */
  cut?: boolean;
  /** Its first one. */
  row: number;
  /** How many there are. */
  rows: number;
};

/** One of the user's prompts in the terminal of an agent. */
export type PromptSought = "previous" | "next" | {
  said: {
    /** A heading in the answer to it, to go on to that. */
    heading?: string | null;
    /**
     * How many later prompts say the same: the last one is meant when
     * it is 0.
     */
    later?: number;
    text: string;
  };
};

/** Where a device's push service reaches it. */
export type PushAddress = {
  service: PushService;
  /** The device's token at that service. */
  token: string;
};

/** What pushing sends. */
export type PushCheck = {
  /** To carry out with `git.push`. */
  plan: PushPlan;
};

/** What pushing would send, as checked. */
export type PushPlan = {
  branch: string;
  /** The commits sent, newest first; at most a few hundred. */
  commits: Array<CommitInfo>;
  /** Where the branch was when checked. */
  head: string;
  /** The remote has no such branch yet: it is created and tracked. */
  new_branch: boolean;
  remote: string;
  /** The branch pushed to on the remote. */
  remote_branch: string;
  repository: string;
};

/** A push service. */
export type PushService = "fcm";

/**
 * What an agent asks the user, with the answers to choose from: what an
 * app shows as a card with a button for each.
 */
export type Question = {
  /**
   * What each answer means, where the agent says it: one for each of
   * `options`, empty where it says nothing of one; none at all where it
   * says nothing of any.
   */
  descriptions?: Array<string>;
  /**
   * What it is about, as the agent shows it above the question: a
   * command, a file, an explanation.
   */
  detail?: string | null;
  /**
   * What it is about in a word or two, e.g. `Color`, where the agent
   * says.
   */
  header?: string | null;
  /**
   * Names the question while it is asked. An answer names it, so that
   * it never lands on a question asked since.
   */
  id: string;
  /** The answers, in the agent's order. */
  options: Array<string>;
  /**
   * The user may write an answer of their own, given with
   * `agent.answer`'s `own_answer`.
   */
  own_answer?: boolean;
  /**
   * Where the agent asks several questions together: which this is, and
   * how many. They are asked one after the other, each once the one
   * before is answered.
   */
  part?: QuestionPart | null;
  /**
   * Several answers may be chosen together, given with `agent.answer`'s
   * `chosen`.
   */
  several?: boolean;
  /** The question, e.g. `Do you want to proceed?`. */
  text: string;
};

/** Where a question is among several asked together. */
export type QuestionPart = {
  /** How many are asked together. */
  count: number;
  /** Which it is, from 1. */
  number: number;
};

/**
 * Why floon does not carry out an operation. Each is one a full git tool
 * deals with better, or that needs something done first.
 */
export type Refusal = {
  refusal: "detached";
} | {
  operation: Operation;
  refusal: "in_progress";
} | {
  branch: string;
  refusal: "no_upstream";
} | {
  refusal: "upstream_gone";
  upstream: string;
} | {
  refusal: "no_remote";
} | {
  branch: string;
  refusal: "push_elsewhere";
  upstream: string;
} | {
  refusal: "staged_before_merge";
} | {
  files: Array<string>;
  refusal: "would_overwrite";
} | {
  files: Array<string>;
  refusal: "would_conflict";
} | {
  files: Array<string>;
  refusal: "unmerged";
} | {
  refusal: "nothing_to_commit";
} | {
  refusal: "empty_message";
} | {
  refusal: "nothing_to_push";
} | {
  commits: number;
  refusal: "behind";
  upstream: string;
} | {
  refusal: "changed";
} | {
  branch: string;
  refusal: "already_on";
} | {
  branch: string;
  refusal: "branch_exists";
} | {
  refusal: "detached_commits";
} | {
  branch: string;
  refusal: "name_taken";
} | {
  branch: string;
  refusal: "current_branch";
} | {
  branch: string;
  refusal: "checked_out_elsewhere";
  worktree: string;
} | {
  branch: string;
  commits: number;
  refusal: "unique_commits";
} | {
  refusal: "old_git";
};

/** The connection to the relay. */
export type RelayState = "connecting" | "connected" | "off";

/** Another copy of a repository, such as the one on GitHub. */
export type Remote = {
  /** Where it is, as git has it but for a password in it. */
  address: string;
  /** E.g. `origin`. */
  name: string;
};

/** Something a client may do, or be told of. */
export type Right = "workspace" | "terminals" | "agents" | "files" | "disk" | "git" | "screenshots" | "sharing" | "databases" | "sync" | "devices" | "visits" | "host" | "relay" | "plugins" | "ui" | "workspace.read" | "terminals.read" | "agents.read" | "files.read" | "git.read" | "databases.read";

/** A change to a table's rows. */
export type RowChange = {
  key: Array<[string, string]>;
  set: Array<ColumnChange>;
  type: "update";
} | {
  type: "insert";
  values: Array<[string, Value]>;
} | {
  key: Array<[string, string]>;
  type: "delete";
  was?: Array<[string, Value]>;
};

/** A change to those held. */
export type RowEdit = {
  set: {
    column: string;
    row: RowId;
    value: Value;
    was?: Value | null;
  };
} | "add" | {
  toggle_delete: {
    row: RowId;
    was: Array<[string, Value]>;
  };
} | "undo" | "clear";

/** A row changes are held for: one read, by its key, or one added. */
export type RowId = {
  stored: Array<[string, string]>;
} | {
  new: number;
};

/** Which rows of a table to read. */
export type RowsQuery = {
  /**
   * A condition the rows meet, in the database's own SQL, as after
   * `WHERE`; all rows when empty.
   */
  filter?: string;
  /** Rows to read at most. */
  limit: number;
  /** Rows to skip. */
  offset?: number;
  /**
   * Sorted by these columns, the first first; as the database keeps
   * them when empty.
   */
  order?: Array<Order>;
};

/**
 * Neighbouring cells of one style. `text` takes `width` columns, from
 * column `x`; a wide character takes two of them.
 */
export type Run = {
  attrs?: Attrs;
  bg?: Color;
  fg?: Color;
  text: string;
  width: number;
  x: number;
};

/** State of the running program that matters to the user interface. */
export type ScreenInfo = {
  /** The program uses the alternate screen (full-screen applications). */
  alternate_screen: boolean;
  /** The program wants mouse events. */
  mouse_tracking: boolean;
  /**
   * Where the user's prompts show, from the top, while a coding agent
   * runs in the terminal.
   */
  prompts?: Array<PromptRows>;
  /** Where the viewport is in the scrollback. */
  scroll: ScrollPosition;
  /**
   * The way to a prompt takes long: until it is there, the screen stays as
   * it was, and `agent.stop_seeking` ends it.
   */
  seeking?: boolean;
  /**
   * The prompt, or the heading in an answer, that the user was taken to
   * last, until they do something else there.
   */
  taken_to?: PromptRows | null;
  /** Window title set by the program (OSC 0/2); empty if none. */
  title: string;
};

/** What changed on a screen, or all of it. */
export type ScreenUpdate = {
  cols: number;
  cursor?: Cursor | null;
  /**
   * Whether `lines` holds every row, as for the first screen of a pane
   * or a new size; else only the rows that changed, the others staying
   * as they were.
   */
  full: boolean;
  info: ScreenInfo;
  lines: Array<Line>;
  rows: number;
};

/** A screenshot: an image file that appeared in a screenshot folder. */
export type Screenshot = {
  path: string;
  /** When the file was last written. */
  taken: SystemTime;
};

/** Viewport scrolling. */
export type Scroll = {
  lines: number;
} | {
  to: number;
} | "bottom";

/** Position of the viewport within the scrollback, in rows. */
export type ScrollPosition = {
  /** First visible row. */
  offset: number;
  /** Rows of history plus the screen. */
  total: number;
  /** Visible rows. */
  visible: number;
};

/** An agent's session, by its id. */
export type SessionRef = {
  agent: AgentKind;
  id: string;
};

/** A session this computer syncs, or synced. */
export type SessionSync = {
  agent: AgentKind;
  /**
   * Its code was not on the remote at its last sync: other computers
   * don't have it.
   */
  code_not_pushed?: boolean;
  /** The agent's id of the session. */
  id: string;
  /** How it syncs after each turn. */
  mode: SyncMode;
  /** Another computer synced it since this one last had it. */
  newer?: Newer | null;
  /** Why its last sync failed, until one works. */
  problem?: string | null;
  progress: SyncProgress;
};

/** The work in a session, from its first prompt on. */
export type SessionWork = {
  /**
   * The prompt sent last, while nothing came of it yet: the agent thinks
   * about it, or it is a command of the agent's own program, such as
   * `/model`.
   */
  begun?: WorkBegun | null;
  /**
   * The user's commits in the session's repository from its start until
   * a day after its end, and those its agent made in others; in order.
   * Only for clients with the right `git.read`.
   */
  commits: Array<WorkCommit>;
  /**
   * Prompts sent before this time, in milliseconds since 1970, are no
   * longer in the terminal of the agent that works on the session: it was
   * started after the conversation was summarized, and shows only what
   * came since. None where all of them may be there, or no agent runs.
   */
  shown_since?: number | null;
  /**
   * When the agent worked, in order. Between two of them it waited: for
   * a prompt, or for an answer. One ends with each commit, and the next
   * goes on from there.
   */
  stretches: Array<WorkStretch>;
};

/** A value set, and the value it replaces as it was read, if known whole. */
export type Set = {
  column: string;
  value: Value;
  was?: Value | null;
};

/** The people in a pane besides its owner. */
export type Share = {
  /** In the order they joined. */
  guests: Array<PersonId>;
  /**
   * Whether the guests may open the project's web app, through the
   * owner's floon.
   */
  web_app?: boolean;
  /** The guest who may write, if one. */
  writer?: PersonId | null;
};

/** A guest, as the other guests see them. */
export type SharedGuest = {
  name: string;
  online: boolean;
  person: PersonId;
  writes: boolean;
  /** The receiver. */
  you: boolean;
};

/** A session shared with the receiver, a guest. */
export type SharedSession = {
  /** Whether the receiver asked to write and waits. */
  asked: boolean;
  color: ProjectColor;
  /** Everyone in it besides the owner, the receiver among them. */
  guests: Array<SharedGuest>;
  /** What it is called, as the owner sees it. */
  label: string;
  pane: PaneId;
  /** The project it belongs to. */
  project: string;
  status: Status;
  /**
   * No agent runs in it now, e.g. while the owner's floon starts and
   * resumes it: nothing of it reaches the receiver, neither its screen
   * nor its conversation, and nothing they send reaches it, until one
   * runs again.
   */
  waiting_for_agent?: boolean;
  /** The project's web app, while the owner shares it and it is on. */
  web_app?: SharedWebApp | null;
  /** Whether the receiver may write. */
  writes: boolean;
};

/**
 * A project's web app, shared with the guests of one of its sessions:
 * they open it through the owner's floon, as the owner's devices do.
 */
export type SharedWebApp = {
  /** Where it opens, e.g. `http://shop.localhost/admin`. */
  address: string;
  /**
   * The further servers its pages load from, e.g.
   * `http://localhost:5173`.
   */
  also?: Array<string>;
  /** The project, which a stream of the tunnel names. */
  project: ProjectId;
};

/**
 * A database's table, or its console, shown in a tab in place of
 * terminals. Databases are reached on this computer only: such tabs are
 * never sent to devices or guests.
 */
export type Sheet = {
  /** The database, by the id floon lists it with. */
  connection: string;
  /**
   * The database's name when the tab opened, to name a console's tab
   * until the databases are listed.
   */
  database: string;
  /** The table shown; none for the database's console. */
  table?: string | null;
};

/** One of a plugin's views that shows now. */
export type ShownView = {
  /**
   * Names one that somebody looks at on their own: what they choose in it
   * is for it alone. Only told to plugins that import `floon`; for others
   * all look at the same.
   */
  apart?: string | null;
  project: ProjectId;
  /** Its id. */
  view: string;
};

/** The areas of one sidebar, from top to bottom. */
export type Sidebar = {
  areas?: Array<Area>;
  /** Whether it shows, rather than being folded to the window's edge. */
  open?: boolean;
};

/** The side of the window a sidebar is on. */
export type SidebarSide = "left" | "right";

/**
 * The sidebars of a window.
 *
 * Every project has an arrangement of its own. How wide the sidebars are,
 * and whether they show beside a program that wants all the room, is the
 * same for all.
 */
export type Sidebars = {
  /**
   * The sidebars opened beside a tab that wants all the room, see
   * `Pane.wide`: the others are folded there.
   */
  beside_wide?: Array<SidebarSide>;
  /** The arrangement of each project the user was in. */
  by_project?: Record<string, Arrangement>;
  /**
   * The one that showed last: a project the user was not in before starts
   * with it.
   */
  last?: Arrangement;
  /** The columns of the left one. */
  left_width?: number;
  /** The columns of the right one. */
  right_width?: number;
};

/** Two layouts sharing an area. */
export type Split = {
  axis: Axis;
  first: Layout;
  /** Share of the first child, between `Split.MIN_RATIO` and `Split.MAX_RATIO`. */
  ratio: number;
  second: Layout;
};

/** How to sign in to an SSH server. */
export type SshAuth = "password" | "key";

/** An SSH server a database is reached through. */
export type SshSettings = {
  auth?: SshAuth;
  /** Its name or address, or a `Host` of `~/.ssh/config`. */
  host: string;
  /**
   * The private key, for `SshAuth.Key`: `~` is the home folder.
   * When empty, those `~/.ssh/config` names for the host, then
   * `~/.ssh/id_ed25519`, `id_ecdsa` and `id_rsa`, as `ssh` tries them.
   */
  key_file?: string;
  /** 22, or as `~/.ssh/config` says, when none. */
  port?: number | null;
  /**
   * The password, or the key's passphrase. Kept as it was when not
   * given again.
   */
  secret?: string | null;
  /** The user here, or as `~/.ssh/config` says, when empty. */
  user?: string;
};

/** A statement the user wrote, to run as written. */
export type Statement = {
  access?: Access;
  /** The user agreed to what `needs_confirmation` asked of it. */
  confirmed?: boolean;
  /** One statement: more are refused. */
  sql: string;
  /**
   * Runs in this transaction, begun with `database.begin`: its changes
   * wait there for a commit.
   */
  transaction?: number | null;
};

/** What running a statement gave. */
export type StatementResult = {
  cut?: boolean;
  page: Page;
  type: "rows";
} | {
  changed: number;
  type: "done";
};

/**
 * What a pane (or the most urgent pane of a tab) is doing, from the least
 * to the most urgent.
 */
export type Status = "idle" | "ready" | "running" | "working" | "needs_input";

/** One change made, to undo it. */
export type Step = {
  set: {
    before?: Set | null;
    column: string;
    row: RowId;
  };
} | {
  added: number;
} | {
  removed: [number, [number, Array<Set>]];
} | {
  deleted: [Array<[string, string]>, Array<[string, Value]>];
};

/** What a client is told from now on. */
export type Subscribed = {
  /** Of the events asked for, those the client has the right to. */
  events: Array<Topic>;
};

/** What a pane or tab shows of itself: how it is doing, and its name. */
export type Summary = {
  /** What it is called: the name the user gave, else what runs in it. */
  label: string;
  status: Status;
};

/** What switching to a branch does. */
export type SwitchCheck = {
  /** To carry out with `git.switch`. */
  plan: SwitchPlan;
};

/**
 * What switching to a branch does, as checked: safe to carry out as long
 * as the repository is still as it was.
 */
export type SwitchPlan = {
  /** The local branch switched to. */
  branch: string;
  /**
   * Files with uncommitted changes, by absolute path: they come along,
   * unchanged.
   */
  carried: Array<string>;
  /**
   * The remote's branch it is made from, and then tracks, when there is
   * no local branch yet, e.g. `origin/main`.
   */
  create_from?: string | null;
  /** The branch checked out when checked; `None` on a detached commit. */
  from?: string | null;
  /** The commit checked out when checked. */
  head: string;
  repository: string;
  /** The commit switched to. */
  target: string;
};

/**
 * Whether a session syncs, and to whom: off, or to the person's own
 * computers. Team sync adds a mode of its own.
 */
export type SyncMode = "off" | "private";

/** Where a session's sync is. */
export type SyncProgress = "synced" | "waiting" | "syncing";

/**
 * What syncs: sent to floon's own interface first and after every change,
 * in `sync.changed`.
 */
export type SyncState = {
  /** Whether this floon syncs sessions at all. */
  available: boolean;
  /**
   * Whether this computer has a sync key: made by its first sync, or
   * given when it was paired with another computer.
   */
  has_key: boolean;
  /** Each project's versions not open here, the latest first. */
  projects: Record<string, Array<SyncedVersion>>;
  /** The sessions this computer syncs, or synced. */
  sessions: Array<SessionSync>;
};

/** A version on the project's remote, to continue here. */
export type SyncedVersion = {
  agent: AgentKind;
  /** When, in seconds since the Unix epoch. */
  at: number;
  /**
   * The code it was on: the branch and its commit, and whether the
   * commit was on the remote.
   */
  branch?: string | null;
  commit?: string | null;
  /** The computer that synced it last. */
  computer: string;
  /** Synced from another computer since this one last had it. */
  newer: boolean;
  pushed: boolean;
  /** The agent's id of the session. */
  session: string;
  title?: string | null;
  /** Its syncs so far. */
  turns: number;
  /** The version's id, for `sync.continue`. */
  version: string;
};

export type SystemTime = {
  nanos_since_epoch: number;
  secs_since_epoch: number;
};

/** A group of panes arranged in a layout, or what else a tab shows. */
export type Tab = {
  id: TabId;
  name?: string | null;
} & ({
  layout: Layout;
  panes: Array<Pane>;
} | {
  sheet: Sheet;
} | {
  page: PluginPage;
});

/** Identifies a tab. */
export type TabId = string;

/**
 * What a database knows of a table without reading its rows; what it
 * does not say is left out.
 */
export type TableDetails = {
  /** When its rows last changed, in seconds since 1970. */
  changed?: number | null;
  /** When it was made, or last rebuilt: in seconds since 1970. */
  created?: number | null;
  /** Bytes its rows take. */
  data?: number | null;
  /** What stores it, where a database has several, e.g. `InnoDB`. */
  engine?: string | null;
  /** Bytes its indexes take, besides the one its rows are in. */
  indexes?: number | null;
  /** About how many rows it has, as the database estimates. */
  rows?: number | null;
};

/** A table of a database. */
export type TableInfo = {
  kind: TableKind;
  name: string;
  /**
   * About how many rows it has, as the database estimates without
   * counting; none where it does not say.
   */
  rows?: number | null;
};

/** Whether a table is a table or a view of others. */
export type TableKind = "table" | "view";

/** Something that can be renamed. */
export type Target = {
  project: ProjectId;
} | {
  tab: TabId;
} | {
  pane: PaneId;
};

/** What tokens cost: what `agent.price_tokens` answers. */
export type TokenCosts = {
  /**
   * Those of the tokens asked about, in their order, as each `cost` of
   * `WorkTokens`: none where floon knows no price for the model.
   */
  costs: Array<number | null>;
};

/** How a tool call went. */
export type ToolState = "done" | "failed" | "running" | "denied";

/** An event a client subscribes to, by its method's name. */
export type Topic = "workspace.changed" | "workspace.activity" | "workspace.overview" | "workspace.focus" | "agent.attention" | "agent.sessions" | "git.busy" | "sharing.changed" | "sharing.joined" | "sharing.shared" | "sharing.unshared" | "sync.changed" | "device.changed" | "visit.changed" | "update.changed" | "plugin.changed" | "plugin.notice" | "database.edits" | "screenshot.changed" | "floon.failed" | "floon.problem";

/** What a plugin asks floon to show. Of plugins only. */
export type UiRequest = {
  method: "ui.show";
  params: {
    /** As `ui.shown` told it. */
    apart?: string | null;
    content: PluginContent;
    project: ProjectId;
    /** Its id. */
    view: string;
  };
} | {
  method: "ui.set_marks";
  params: {
    marks: Array<PluginMark>;
  };
} | {
  method: "ui.notify";
  params: {
    message: string;
    tone?: PluginTone;
  };
} | {
  method: "ui.ask";
  params: PluginQuestion;
};

/** More of `ErrorCode.UnknownHost`. */
export type UnknownHostData = {
  /** Its type and fingerprint, to show the user. */
  fingerprint: string;
  host: string;
  /** The key, as `known_hosts` has keys: for `database.trust_host`. */
  key: string;
  port: number;
};

/**
 * A branch that tracks none yet: the commits a push would publish, as a
 * new branch on `remote`.
 */
export type Unpublished = {
  /** Commits here that the remote has on no branch. */
  commits: number;
  /** Where it would be pushed, e.g. `origin`. */
  remote: string;
};

/** Why a guest is no longer in a session. */
export type Unshare = "removed" | "ended" | "left";

/** More of `ErrorCode.UnsupportedProtocol`. */
export type UnsupportedProtocolData = {
  /**
   * The version floon speaks: if it is lower than the client's, floon
   * needs an update, else the client.
   */
  protocol: number;
};

/** What bringing in the commits that came in does. */
export type UpdateCheck = {
  /** To carry out with `git.update`; none when the branch is up to date. */
  plan?: UpdatePlan | null;
};

/**
 * How to bring in incoming commits, as checked: safe to carry out as long
 * as the branch and its upstream are still where they were.
 */
export type UpdatePlan = {
  /** Local commits not pushed yet: with some, updating merges. */
  ahead: number;
  /** How many commits come in. */
  behind: number;
  branch: string;
  /** Where the branch was when checked. */
  head: string;
  /** The commits coming in, newest first; at most a few dozen. */
  incoming: Array<CommitInfo>;
  repository: string;
  /** Where the upstream was when checked: what is brought in. */
  target: string;
  /** The branch tracked, e.g. `origin/main`. */
  upstream: string;
};

/** How far a check for a new version got. */
export type UpdateProgress = {
  state: "checking";
} | {
  state: "up_to_date";
} | {
  state: "available";
  version: string;
  why?: Managed | null;
} | {
  percent?: number | null;
  state: "downloading";
  version: string;
} | {
  state: "installing";
  version: string;
} | {
  from: string;
  state: "installed";
  to: string;
} | {
  error: string;
  installing: boolean;
  state: "failed";
};

/**
 * What the user asks about new versions. What came of it shows in
 * `Updates`.
 */
export type UpdateRequest = {
  method: "update.check";
};

/** What floon knows of new versions of itself. */
export type Updates = {
  /**
   * How the last check went, or how far the one under way is; none
   * before the first.
   */
  progress?: UpdateProgress | null;
};

/**
 * How the checked-out branch stands against the branch it tracks, as of
 * the last fetch.
 */
export type Upstream = {
  /** Commits here that it lacks: to push. */
  ahead: number;
  /** Commits there that are not here: to update with. */
  behind: number;
  /** Tracked, but gone from the remote. */
  gone?: boolean;
  /** The branch tracked, e.g. `origin/main`. */
  name: string;
};

/** A value to write. */
export type Value = {
  type: "null";
} | {
  type: "text";
  value: string;
};

/** Which value to read whole. */
export type ValueOf = {
  column: string;
  key: Array<[string, string]>;
  table: string;
  type: "row";
} | {
  column: number;
  cursor?: number | null;
  row: number;
  statement: Statement;
  type: "result";
};

/**
 * One user interface's view of a `Workspace`.
 *
 * It refers to the workspace by id only, so it never contradicts it:
 * whatever it names that no longer exists is ignored, and a tab without a
 * chosen pane focuses its first one.
 *
 * It is read and written through `Deserialize` and `Serialize` below:
 * what is read is put right first.
 */
export type View = {
  active_project?: ProjectId | null;
  /** The tab shown of each project. */
  active_tabs?: Record<string, TabId>;
  /** Whether the git panel lists changed files in their folders. */
  changes_by_folder?: boolean;
  /** Projects whose tabs are folded in the list of projects. */
  collapsed?: Array<ProjectId>;
  /** The pane with the focus in each tab. */
  focused?: Record<string, PaneId>;
  /**
   * Folders of the file browser unfolded or folded by the user; others
   * are as by default.
   */
  folders?: Record<string, boolean>;
  /** Whether the projects marked `Project.hideable` are hidden. */
  hiding?: boolean;
  /** What the user used of plugins, the latest first. */
  plugin_uses?: Array<PluginUse>;
  /**
   * The panes of each tab in the order they last had the focus, the
   * latest last: closing the focused pane gives it back to the one
   * before.
   */
  recent_panes?: Record<string, Array<PaneId>>;
  /**
   * The tabs of each project in the order they were last shown, the
   * latest last: closing the shown tab goes back to the one before,
   * like in editors.
   */
  recent_tabs?: Record<string, Array<TabId>>;
  sidebars?: Sidebars;
};

/**
 * A change of the sender's `View`: what it shows, not
 * what the workspace contains.
 */
export type ViewCommand = {
  method: "view.select_project";
  params: {
    project: ProjectId;
  };
} | {
  method: "view.select_tab";
  params: {
    tab: TabId;
  };
} | {
  method: "view.preview_tab";
  params: {
    tab: TabId;
  };
} | {
  method: "view.focus_pane";
  params: {
    pane: PaneId;
  };
} | {
  method: "view.reveal_pane";
  params: {
    pane: PaneId;
  };
} | {
  method: "view.set_project_expanded";
  params: {
    expanded: boolean;
    project: ProjectId;
  };
} | {
  method: "view.set_all_expanded";
  params: {
    expanded: boolean;
  };
} | {
  method: "view.open_panel";
  params: {
    panel: Panel;
    place?: PanelPlace | null;
  };
} | {
  method: "view.close_panel";
  params: {
    panel: Panel;
  };
} | {
  method: "view.resize_panels";
  params: {
    areas: Array<AreaHeight>;
  };
} | {
  method: "view.use_panels_everywhere";
} | {
  method: "view.bring_back_panels";
} | {
  method: "view.set_sidebar";
  params: {
    open?: boolean | null;
    side: SidebarSide;
    width?: number | null;
  };
} | {
  method: "view.use_plugin";
  params: {
    used: PluginUse;
  };
} | {
  method: "view.set_folder_expanded";
  params: {
    expanded: boolean;
    folder: string;
  };
} | {
  method: "view.reset_folders";
} | {
  method: "view.set_hiding";
  params: {
    hiding: boolean;
  };
} | {
  method: "view.group_changes_by_folder";
  params: {
    by_folder: boolean;
  };
};

/**
 * What the user does in others' floons. What came of it shows in
 * `Visits`.
 */
export type VisitRequest = {
  method: "visit.join";
  params: {
    link: string;
    name: string;
  };
} | {
  method: "visit.cancel_join";
} | {
  method: "visit.pair";
  params: {
    link: string;
  };
} | {
  method: "visit.close_pairing";
} | {
  method: "visit.send";
  params: {
    command: Command;
    floon: FloonId;
  };
} | {
  method: "visit.watch_screens";
  params: {
    floon: FloonId;
    panes: Array<PaneId>;
  };
};

/** An owner's floon the user joined. */
export type VisitedFloon = {
  id: FloonId;
  /** Its computer's name. */
  name: string;
  online: boolean;
  /** The sessions it shares with the user. */
  sessions: Array<SharedSession>;
  /** Its web apps shared with the user, on this computer. */
  web_apps: Array<WebAppHere>;
};

/** The floons the user is a guest of, and joining or pairing with one. */
export type Visits = {
  /** The floons joined, in the order joined. */
  floons: Array<VisitedFloon>;
  /** A join under way. */
  joining?: Joining | null;
  /** The name the user last went by. */
  me?: string | null;
  /** What happened that the user should hear of, latest last. */
  notices: Array<Notice>;
  /** This computer pairing with another floon, or how that ended. */
  pairing?: Pairing | null;
  /**
   * Whether this floon joins others: of several windows on a computer,
   * only the first does. Without, the rest is empty.
   */
  served: boolean;
};

/** A web app shared with the user, served on this computer. */
export type WebAppHere = {
  /** Where a browser here opens it, e.g. `http://127.0.0.1:41234/admin`. */
  address: string;
  project: ProjectId;
};

/**
 * How the user is at an interface's window. While they use one that has
 * the focus, they see there what agents ask, and no phone is told.
 */
export type WindowUse = "used" | "focused" | "left";

/** A prompt that nothing came of yet. */
export type WorkBegun = {
  /** When it was sent, in milliseconds since 1970. */
  at: number;
  prompt: string;
};

/** A commit made while a session went on. */
export type WorkCommit = {
  /**
   * When it was made, in milliseconds since 1970: a stretch that led to
   * it has ended by then.
   */
  at: number;
  /**
   * Whether the session's agent made it, and not the user by hand or
   * another session.
   */
  by_agent: boolean;
  /** Its full hash. */
  id: string;
  /** Lines added and removed. */
  lines: number;
  /** The whole message, unless it is very long. */
  message: string;
};

/** A time an agent worked without a pause. */
export type WorkStretch = {
  /** In milliseconds since 1970. */
  began: number;
  /** The git branch, where the agent records it. */
  branch?: string | null;
  /** In milliseconds since 1970. */
  ended: number;
  /**
   * The files the agent and its helpers changed with their tools, each
   * once, in the order they first did. What a command changed is not
   * among them: agents do not record it.
   */
  files?: Array<string>;
  /**
   * The headings of what the agent answered, in order and without their
   * markup: `agent.show_prompt` goes to them.
   */
  headings?: Array<string>;
  /**
   * The start of the prompt it began with; none where the agent went on
   * after an answer or a commit, or by itself.
   */
  prompt?: string | null;
  /** What the models read and wrote, helpers (subagents) included. */
  tokens: Array<WorkTokens>;
};

/** The tokens of requests to one model that sent about as much each. */
export type WorkTokens = {
  /** Sent, from a cache. */
  cache_read: number;
  /** Sent and kept in a cache. */
  cache_write: number;
  /** Those of `cache_write` kept for an hour, which costs more. */
  cache_write_hour: number;
  /**
   * What they cost at the model's list price, as its provider's API
   * charges, in millionths of a dollar; none where floon knows no price
   * for the model. A subscription costs its fixed price instead.
   */
  cost?: number | null;
  /** Sent, and not from a cache. */
  input: number;
  /** As the agent names it, e.g. `claude-opus-5-5`. */
  model: string;
  /** Written, its thinking included. */
  output: number;
  /** Whose it is, where the agent says: `OpenCode` has many. */
  provider?: string | null;
  requests: number;
};

/**
 * The projects with their tabs and panes: the document the user arranged,
 * persisted between runs and the same for every user interface. How each
 * interface looks at it (focus, active tabs, panels) is its `View`.
 *
 * `View`: crate::View
 */
export type Workspace = {
  /** The people sessions were shared with. */
  people?: Array<Person>;
  projects: Array<Project>;
};
