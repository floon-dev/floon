//! The application: the event loop and the interface's state. Input
//! handling, actions and drawing live in the submodules.

mod connect;
mod database;
mod disk;
mod draw;
#[cfg(test)]
mod folders_tests;
mod git;
mod guest;
mod keyboard;
mod mouse;
mod panels;
#[cfg(test)]
mod panels_tests;
mod perform;
mod plugin_ui;
mod plugins;
mod plugins_dialog;
mod prompts;
mod requests;
mod share;
mod sync;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod theme_tests;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use client::{Client, Connection, Interface, ScreenSource};
use config::Config;
use crossterm::event::{Event as InputEvent, EventStream, MouseEvent, MouseEventKind};
use futures::StreamExt;
use model::{PaneId, Panel, PersonId, ProjectId, SidebarSide, TabId, View, Workspace};
use protocol::{
    Activity, AgentSessions, Answer, Command, DatabaseReply, ErrorCode, Event, Failure, PaneInput,
    RequestId, SyncState, UpdateProgress, UpdateRequest, Updates, ViewCommand, WindowUse,
};
use ratatui::layout::{Position, Rect};
use screen::{CursorShape, GridSize, MouseButton};
use tokio::sync::mpsc::{self, UnboundedReceiver};

use crate::{
    Result,
    animation::{self, Animations},
    clipboard::Clipboard,
    geometry::{Divider, ScreenLayout},
    hit::{CommitsList, DiffPane, Hit, HitMap, Movable, PluginSpot},
    keys::KeyBinding,
    outer_colors::{Due, OuterColors},
    panels::{AreaId, Tool, place::PlacedSidebar},
    plugin_keys::PluginKeys,
    pointer::Pointer,
    screen_guard::ScreenGuard,
    selection::Selection,
    theme::{self, Icons, Palette, Scheme, Theme},
    views::{
        changes::Part,
        commits_dialog::CommitsDialog,
        connect::ConnectDialog,
        connection_dialog::ConnectionDialog,
        dialog::Dialog,
        diff_view::DiffViewer,
        menu::Menu,
        picker::Picker,
        placement::Offset,
        plugins_dialog::PluginsDialog,
        question_dialog::QuestionDialog,
        screenshots::Shelf,
        share::ShareDialog,
        tab_switcher::TabSwitcher,
        toast::{Toast, ToastKind},
        tools::ToolViews,
        top_bar::TabStrip,
    },
};

/// How long to wait for the engine to save and stop on quit.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

/// How long Enter waits after a dialog popped up on its own.
const POP_UP_GRACE: Duration = Duration::from_millis(500);

/// How long the status bar says that no update is available, after the
/// user asked.
const UPDATE_ANSWER: Duration = Duration::from_secs(3);

/// How long problems found while starting stay on screen.
const STARTUP_PROBLEM: Duration = Duration::from_secs(10);

/// Most input events applied before the next frame.
const MAX_INPUT_BATCH: usize = 64;

/// Most engine events applied before the next frame or input.
const MAX_EVENT_BATCH: usize = 256;

/// Time between two frames of the spinner of working agents.
const SPINNER_FRAME: Duration = Duration::from_millis(90);

/// Settings of the user interface.
#[derive(Debug)]
pub struct Options {
    pub config: Config,
    /// Watched for changes; edits apply without restart.
    pub config_path: PathBuf,
    /// Said as it opens, e.g. that the service is of another version.
    pub notices: Vec<String>,
}

/// What quitting does to floon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OnQuit {
    /// It runs in this process, and ends.
    EndFloon,
    /// It runs as a service, and goes on.
    LeaveFloon,
}

/// What came of input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Handled {
    /// Nothing changed on screen.
    Nothing,
    Redraw,
    /// The user asked to quit.
    Quit,
}

/// How the user interface ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The user quit it.
    Quit,
    /// floon stopped.
    Stopped,
}

/// Runs the user interface until the user quits.
pub async fn run(floon: Interface, mut options: Options) -> Result<Ended> {
    let Interface { client: Client { connection, events }, screens, visited, floon_stays } = floon;
    let (config_tx, config_changes) = mpsc::unbounded_channel();
    let _watcher = config::watch_file(&options.config_path, move || {
        let _ = config_tx.send(());
    })
    .inspect_err(|err| tracing::warn!(%err, "configuration hot reload unavailable"))
    .ok();

    // Asked before the UI takes over the terminal's input.
    let palette = Palette::query();
    let picker = crate::thumbnails::query_picker();
    let mut guard = ScreenGuard::enter()?;
    let notices = std::mem::take(&mut options.notices);
    let mut app = App::new(connection, (screens, visited), options, (palette, picker));
    app.choose_theme();
    // Whoever starts it looks at it: terminals tell only of changes.
    app.engine.tell(Command::WindowUse { change: WindowUse::Focused });
    if floon_stays {
        app.on_quit = OnQuit::LeaveFloon;
    }
    for notice in notices {
        app.toasts.push(Toast::new(notice, ToastKind::Info).lasting(STARTUP_PROBLEM));
    }
    app.run(&mut guard, events, config_changes).await
}

/// An ongoing mouse drag.
#[derive(Debug, Clone)]
enum Drag {
    /// Moving the line between panes; `panes` are the tab's panes when the
    /// drag began, as the line is only found again in the same layout.
    Divider {
        divider: Divider,
        panes: Vec<PaneId>,
    },
    /// Moving the edge of a sidebar, as wide as it was when grabbed.
    SidebarEdge(PlacedSidebar),
    /// Moving the line below an area, held `below` rows under it; the
    /// sidebar as it was when grabbed.
    AreaEdge {
        sidebar: PlacedSidebar,
        area: AreaId,
        below: u16,
    },
    Select,
    /// Moving the thumb of the Plugins dialog's scrollbar, held so far below
    /// its top.
    PluginsScrollbar {
        grab: u16,
    },
    /// Moving the scrollbar thumb of a tool's list, held `grab` rows below
    /// its top.
    ToolScrollbar {
        tool: Tool,
        grab: u16,
    },
    /// Moving that of the agents waiting for the user.
    InboxScrollbar {
        grab: u16,
    },
    /// Moving a dialog by its title, from where it was when grabbed at
    /// `from`.
    Move {
        which: Movable,
        from: Position,
        start: Offset,
    },
    /// Moving the picker's scrollbar thumb, held `grab` rows below its top.
    PickerScrollbar {
        grab: u16,
    },
    /// Moving a scrollbar thumb of the push dialog.
    CommitsScrollbar {
        list: CommitsList,
        grab: u16,
    },
    /// Moving the line between the diff viewer's files and diff.
    DiffSplit,
    /// Held on the table or console shown.
    Sheet(crate::sheets::SheetDrag),
    /// Moving a scrollbar thumb of the diff viewer.
    DiffScrollbar {
        pane: DiffPane,
        grab: u16,
    },
    /// Selecting in the text of a plugin's view.
    PluginText(PluginSpot),
    /// Moving the scrollbar thumb of a plugin's view.
    PluginScrollbar {
        spot: PluginSpot,
        grab: u16,
    },
    /// Moving a pane's scrollbar thumb, held `grab` rows below its top.
    Scrollbar {
        pane: PaneId,
        grab: u16,
    },
    /// Forwarded to the program in the pane.
    Forward(PaneId, MouseButton),
    /// Moving a tab along the title bar, grabbed at column `from`; it moves
    /// once the pointer went a few columns, so a click stays a click.
    Tab {
        tab: TabId,
        from: u16,
        moved: bool,
    },
    /// Holding the panel of an area by its name, from `from`; it goes where
    /// it is let go, and Esc leaves it where it was.
    Panel {
        panel: Panel,
        area: AreaId,
        from: Position,
        moved: bool,
    },
    /// Moving a tab up or down the projects panel, grabbed at row `from`.
    SidebarTab {
        tab: TabId,
        from: u16,
        moved: bool,
    },
    /// Moving a project up or down the projects panel, grabbed at row
    /// `from`, with its tabs; let go where it was, it folds or unfolds.
    Project {
        project: ProjectId,
        from: u16,
        moved: bool,
    },
}

/// Where overlays were drawn in the last frame.
#[derive(Debug, Default)]
struct Shown {
    /// Whether a frame was drawn; the first one does not animate.
    drawn: bool,
    panels: Vec<Panel>,
    menu: Option<Rect>,
    dialog: Option<Rect>,
    picker: Option<Rect>,
    commits: Option<Rect>,
    diff: Option<Rect>,
    connection: Option<Rect>,
    question: Option<Rect>,
    connect: Option<Rect>,
    plugins: Option<Rect>,
    share: Option<Rect>,
    join: Option<Rect>,
    /// Highest toast id drawn so far.
    toast: Option<u64>,
}

impl Shown {
    /// A frame was drawn with the panels of `layout`, those of tabs that do
    /// not show too.
    fn see_panels(&mut self, layout: &ScreenLayout) {
        self.drawn = true;
        self.panels = layout.areas().flat_map(|area| area.tabs.iter().cloned()).collect();
    }
}

/// When the hovered element shows its hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hint {
    /// Not after a click, until the pointer is on something else.
    None,
    /// The element came under the resting pointer: once that moves.
    AfterMove,
    /// The pointer is on it since then.
    Since(Instant),
}

struct App {
    engine: requests::Requests,
    screens: Arc<dyn ScreenSource>,
    /// Those of others' sessions the user joined.
    visited_screens: Arc<dyn ScreenSource>,
    workspace: Arc<Workspace>,
    /// How this interface shows the workspace.
    view: Arc<View>,
    activity: Arc<Activity>,
    /// Saved agent sessions, which can be continued.
    agent_sessions: Arc<AgentSessions>,
    /// What syncs, and the versions synced elsewhere to continue here.
    sync: Arc<SyncState>,
    options: Options,
    quit_key: Option<KeyBinding>,
    /// Goes back to the tab shown before; opens the tab switcher.
    switch_key: Option<KeyBinding>,
    /// Open tabs, split and close terminals.
    tab_keys: TabKeys,
    /// Move between split terminals.
    focus_keys: FocusKeys,
    prompt_keys: prompts::PromptKeys,
    /// The request for a prompt made last.
    prompt_asked: Option<RequestId>,
    /// Show or hide the left sidebar, the right one, both.
    panel_keys: PanelKeys,
    /// Shows or hides the screenshots.
    screenshots_key: Option<KeyBinding>,
    /// Opens the Connect dialog.
    phone_key: Option<KeyBinding>,
    /// Opens the list of plugins' commands.
    commands_key: Option<KeyBinding>,
    /// The keys the user gave to plugins' commands.
    plugin_keys: PluginKeys,
    /// The user's plugins, as floon last told.
    plugins: Arc<protocol::Plugins>,
    /// What plugins were asked to do and have not done yet.
    plugin_runs: HashMap<RequestId, plugin_ui::PluginRun>,
    /// The question of a plugin's that shows.
    question: Option<QuestionDialog>,
    /// The questions answered here that floon still lists.
    answered: HashSet<u64>,
    hide_key: Option<KeyBinding>,
    /// The screenshots to paste with a click.
    shelf: Shelf,
    theme: Theme,
    /// The theme the user chose; none for the terminal's colors.
    scheme: Option<Scheme>,
    outer_colors: OuterColors,
    clipboard: Clipboard,
    animations: Animations,
    /// Overlays drawn in the last frame, to animate only newly opened ones.
    shown: Shown,

    // State of the last frame, used to resolve mouse events.
    layout: ScreenLayout,
    hits: HitMap,

    hover: Option<Hit>,
    /// Whether the keyboard moved the highlight of a list since the pointer
    /// last moved: the row under the pointer is not lit meanwhile.
    keys_lead: bool,
    /// Last mouse position.
    pointer_at: Position,
    /// When the hint of the hovered element is due.
    hint: Hint,
    /// The request that brings what was given the keys on the screen, until
    /// it is answered.
    showing: Option<RequestId>,
    /// Pointer shape last sent to the outer terminal.
    pointer: Pointer,
    /// Start of the application; the spinner's frame derives from it.
    started: Instant,
    drag: Option<Drag>,
    last_click: Option<(Hit, Instant)>,
    menu: Option<Menu>,
    tab_strip: TabStrip,
    /// Whether the terminal window is in front; terminals report changes.
    window_focused: bool,
    /// The window title last set.
    title: String,
    dialog: Option<Dialog>,
    /// The session picker, when open.
    picker: Option<Picker>,
    /// The tab switcher, while the user goes through the tabs.
    switcher: Option<TabSwitcher>,
    /// How looking for a new version goes, for the status bar.
    updates: Arc<Updates>,
    /// Whether the check that runs was asked for by the user, who then
    /// gets an answer even when there is nothing new.
    update_asked: bool,
    /// Until when the status bar says that no update is available, after
    /// the user asked.
    update_answered: Option<Instant>,
    /// The commits dialog, when open: a push's, or a history.
    commits: Option<CommitsDialog>,
    /// Push plans of other repositories, shown once the open one closes.
    waiting_pushes: std::collections::VecDeque<protocol::PushPlan>,
    /// When a dialog last opened by itself, on a reply from git: an Enter
    /// typed for the terminal just then must not confirm it.
    popped_up: Option<Instant>,
    /// The diff viewer, when open; over the push dialog.
    diff: Option<DiffViewer>,
    /// The width of the diff viewer's files the user chose, for the
    /// next one opened.
    diff_files_width: Option<u16>,
    /// What the tabs of tables and consoles show.
    sheets: crate::sheets::Sheets,
    /// The dialog that adds or changes a database, when open.
    connection_dialog: Option<ConnectionDialog>,
    on_quit: OnQuit,
    /// The git operations asked for and not answered yet.
    git_asks: HashMap<protocol::RequestId, git::GitAsk>,
    /// Requests about databases not answered yet, and what each was for.
    database_asks: HashMap<protocol::RequestId, database::DatabaseAsk>,
    /// What waits for an answer about the disk.
    disk_asks: HashMap<protocol::RequestId, disk::DiskAsk>,
    /// The whole screen as last drawn.
    screen: Rect,
    selection: Option<Selection>,
    /// The tools' views: files, git.
    tools: ToolViews,
    toasts: Vec<Toast>,
    /// The user's devices: pairing, the phones paired.
    devices: Arc<protocol::Devices>,
    /// When the engine was last told that the user uses the window.
    said_used: Option<Instant>,
    /// The Connect dialog, when open.
    connect: Option<ConnectDialog>,
    /// The Plugins dialog, when open, and what it waits for.
    plugins_dialog: Option<PluginsDialog>,
    plugins_asks: HashMap<RequestId, plugins_dialog::DialogAsk>,
    /// What the engine says of sharing: links open, who asks, who is online.
    sharing: crate::sharing::Sharing,
    /// The Share dialog of a session, when open.
    share: Option<ShareDialog>,
    /// The guests told, before they first could write, that writing runs
    /// commands on this computer as the user.
    told_of_writing: HashSet<PersonId>,
    /// The user as a guest of others' sessions.
    guest: guest::Guesting,

    /// Grid size last reported per pane, to resize terminals only on change.
    pane_sizes: HashMap<PaneId, GridSize>,
    /// Cursor shape last sent to the outer terminal.
    cursor_shape: Option<CursorShape>,
}

impl App {
    fn new(
        engine: Connection,
        (screens, visited_screens): (Arc<dyn ScreenSource>, Arc<dyn ScreenSource>),
        options: Options,
        (palette, picker): (Option<Palette>, ratatui_image::picker::Picker),
    ) -> Self {
        let quit_key = parse_binding(&options.config.keys.quit);
        let switch_key = parse_binding(&options.config.keys.switch_tab);
        let panel_keys = PanelKeys::of(&options.config.keys);
        let tab_keys = TabKeys::of(&options.config.keys);
        let focus_keys = FocusKeys::of(&options.config.keys);
        let prompt_keys = prompts::PromptKeys::of(&options.config.keys);
        let screenshots_key = parse_binding(&options.config.keys.screenshots);
        let phone_key = parse_binding(&options.config.keys.phone);
        let commands_key = parse_binding(&options.config.keys.plugin_commands);
        let plugin_keys = {
            let keys = &options.config.keys;
            PluginKeys::of(&keys.plugins, &keys.plugin_commands)
        };
        let hide_key = parse_binding(&options.config.keys.hide_projects);
        let animations = Animations::new(options.config.ui.animations);
        let icons = Icons::of(options.config.ui.icons);
        Self {
            engine: requests::Requests::new(engine),
            screens,
            visited_screens,
            // Until the engine's first event, its model.
            workspace: Arc::default(),
            view: Arc::default(),
            activity: Arc::default(),
            agent_sessions: Arc::default(),
            sync: Arc::default(),
            options,
            quit_key,
            switch_key,
            tab_keys,
            focus_keys,
            prompt_keys,
            prompt_asked: None,
            panel_keys,
            screenshots_key,
            phone_key,
            commands_key,
            plugin_keys,
            plugins: Arc::default(),
            plugin_runs: HashMap::new(),
            question: None,
            answered: HashSet::new(),
            hide_key,
            shelf: Shelf::new(picker),
            theme: Theme::new(palette).with_icons(icons),
            scheme: None,
            outer_colors: OuterColors::new(palette),
            clipboard: Clipboard::new(),
            animations,
            shown: Shown::default(),
            layout: ScreenLayout::default(),
            hits: HitMap::default(),
            hover: None,
            keys_lead: false,
            pointer_at: Position::ORIGIN,
            hint: Hint::None,
            showing: None,
            pointer: Pointer::Default,
            started: Instant::now(),
            drag: None,
            last_click: None,
            menu: None,
            tab_strip: TabStrip::default(),
            window_focused: true,
            title: String::new(),
            dialog: None,
            picker: None,
            switcher: None,
            updates: Arc::default(),
            update_asked: false,
            update_answered: None,
            commits: None,
            waiting_pushes: std::collections::VecDeque::new(),
            popped_up: None,
            diff: None,
            diff_files_width: None,
            sheets: crate::sheets::Sheets::default(),
            connection_dialog: None,
            on_quit: OnQuit::EndFloon,
            git_asks: HashMap::new(),
            database_asks: HashMap::new(),
            disk_asks: HashMap::new(),
            screen: Rect::default(),
            selection: None,
            tools: ToolViews::default(),
            toasts: Vec::new(),
            devices: Arc::default(),
            said_used: None,
            connect: None,
            plugins_dialog: None,
            plugins_asks: HashMap::new(),
            sharing: crate::sharing::Sharing::default(),
            share: None,
            told_of_writing: HashSet::new(),
            guest: guest::Guesting::default(),
            pane_sizes: HashMap::new(),
            cursor_shape: None,
        }
    }

    async fn run(
        &mut self,
        guard: &mut ScreenGuard,
        mut events: UnboundedReceiver<Event>,
        mut config_changes: UnboundedReceiver<()>,
    ) -> Result<Ended> {
        let mut input = EventStream::new();
        let mut needs_draw = true;
        // When the last frame was drawn: animations and spinners draw the
        // next one a fixed time after it. A deadline, not a sleep started
        // anew on each pass, which events arriving often would postpone
        // for good.
        let mut drawn_at = Instant::now();
        self.take_first_events(&mut events);
        // Input handled since the last frame without drawing it.
        let mut deferred = 0;
        let quit = loop {
            if needs_draw {
                // Input already waiting, e.g. the rest of a burst of wheel
                // steps, is applied before the frame: a frame per event
                // would fall behind a fast wheel.
                if deferred < MAX_INPUT_BATCH
                    && self.engine.settled()
                    && let Some(event) = waiting_input(&mut input).await?
                {
                    // What follows a click refers to what it changed
                    // on screen; it is drawn first.
                    deferred = if is_click(&event) { MAX_INPUT_BATCH } else { deferred + 1 };
                    if self.on_input(event) == Handled::Quit {
                        break true;
                    }
                    continue;
                }
                self.follow_questions();
                self.draw(guard)?;
                drawn_at = Instant::now();
                needs_draw = false;
                deferred = 0;
            }
            let next_toast_expiry = self.toasts.iter().map(|t| t.until).min();
            let tooltip_due = self.tooltip_due().filter(|due| *due > Instant::now());
            let switch_due = self.switcher.as_ref().and_then(|switcher| switcher.until);
            tokio::select! {
                Some(event) = input.next(), if self.engine.settled() => {
                    let event = event?;
                    deferred = if is_click(&event) { MAX_INPUT_BATCH } else { 0 };
                    match self.on_input(event) {
                        Handled::Quit => break true,
                        handled => needs_draw |= handled == Handled::Redraw,
                    }
                }
                event = events.recv() => {
                    let Some(event) = event else { break false };
                    match self.on_engine_events(event, &mut events) {
                        Some(redraw) => {
                            needs_draw |= redraw;
                            // Lists may have changed under the pointer:
                            // input waits for the frame showing them, so
                            // that a click hits what is on screen.
                            if redraw {
                                deferred = MAX_INPUT_BATCH;
                            }
                        }
                        None => break false,
                    }
                }
                Some(made) = self.shelf.thumbnails.next() => {
                    needs_draw |= self.shelf.thumbnails.finished(made) && self.shelf.shown();
                }
                Some(()) = config_changes.recv() => {
                    self.reload_config();
                    needs_draw = true;
                }
                () = tokio::time::sleep(Duration::from_secs(1)), if self.invite_counting_down() || self.share_counting_down() => {
                    needs_draw = true;
                }
                () = tokio::time::sleep(Duration::from_secs(1)), if self.follows_plugin_log() => {
                    self.read_plugin_log();
                }
                () = tokio::time::sleep_until((drawn_at + animation::FRAME).into()),
                    if self.animations.is_running() => {
                    needs_draw = true;
                }
                () = tokio::time::sleep_until((drawn_at + SPINNER_FRAME).into()), if self.spins() => {
                    needs_draw = true;
                }
                due = self.outer_colors.due() => match self.on_outer_colors(due) {
                    Handled::Quit => break true,
                    handled => needs_draw |= handled == Handled::Redraw,
                },
                () = sleep_until(tooltip_due), if tooltip_due.is_some() => {
                    needs_draw = true;
                }
                () = sleep_until(self.update_answered), if self.update_answered.is_some() => {
                    self.update_answered = None;
                    needs_draw = true;
                }
                () = sleep_until(switch_due), if switch_due.is_some() => {
                    self.choose_switched_tab();
                    needs_draw = true;
                }
                () = sleep_until(next_toast_expiry), if next_toast_expiry.is_some() => {
                    self.drop_old_toasts();
                    needs_draw = true;
                }
            }
        };
        if quit {
            self.end(&mut events).await;
            return Ok(Ended::Quit);
        }
        Ok(Ended::Stopped)
    }

    /// What the engine sent on connecting, the model first, shows in the
    /// first frame.
    fn take_first_events(&mut self, events: &mut UnboundedReceiver<Event>) {
        while let Ok(event) = events.try_recv() {
            self.on_engine_event(event);
        }
        self.update_title();
        self.refresh_tools();
    }

    fn drop_old_toasts(&mut self) {
        let now = Instant::now();
        self.toasts.retain(|toast| toast.until > now);
    }

    /// Whether something on screen needs frames for its spinner.
    fn spins(&self) -> bool {
        self.agent_working()
            || self.tools.changes.is_busy()
            || self.tools.plugins.is_busy()
            || self.connection_dialog.as_ref().is_some_and(ConnectionDialog::is_busy)
            || self.plugins_dialog.as_ref().is_some_and(PluginsDialog::is_busy)
            || self.updates.busy()
            || self.seeking_pane().is_some()
            || self.mark_spins()
    }

    /// Closes the window: floon ends with it, or goes on.
    async fn end(&mut self, events: &mut UnboundedReceiver<Event>) {
        self.keep_console_text(true);
        match self.on_quit {
            OnQuit::EndFloon => self.shut_down(events).await,
            OnQuit::LeaveFloon => self.leave(events).await,
        }
    }

    /// Waits a while until floon took all that was asked of it: it goes on
    /// without this window.
    async fn leave(&mut self, events: &mut UnboundedReceiver<Event>) {
        let last = self.engine.send(Command::Subscribe { events: Vec::new() });
        let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, async {
            while let Some(event) = events.recv().await {
                if matches!(event, Event::Answer { request, .. } if request == last) {
                    break;
                }
            }
        })
        .await;
    }

    /// Tells the engine to stop, and waits a while until it saved.
    async fn shut_down(&mut self, events: &mut UnboundedReceiver<Event>) {
        self.engine.send(Command::Shutdown);
        let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, async {
            while !matches!(events.recv().await, Some(Event::ShutdownComplete) | None) {}
        })
        .await;
    }

    /// Applies `first` and the events that arrived with it, so that a frame
    /// shows them all at once. Returns whether the UI has to be redrawn; `None` once the engine
    /// stopped.
    fn on_engine_events(
        &mut self,
        first: Event,
        events: &mut UnboundedReceiver<Event>,
    ) -> Option<bool> {
        let mut redraw = false;
        let mut first = Some(first);
        // Bounded, so that a terminal printing fast cannot hold up input;
        // the rest is applied next time.
        for _ in 0..MAX_EVENT_BATCH {
            let Some(event) = first.take().or_else(|| events.try_recv().ok()) else { break };
            if matches!(event, Event::ShutdownComplete) {
                return None;
            }
            redraw |= self.on_engine_event(event);
        }
        Some(redraw)
    }

    /// Returns whether the UI has to be redrawn.
    fn on_engine_event(&mut self, event: Event) -> bool {
        match event {
            Event::Model { workspace, view } => {
                // Another tab shown: the consoles' texts are kept.
                let before = self.view.active_tab(&self.workspace).map(|tab| tab.id);
                self.workspace = workspace;
                self.view = view;
                let shown = self.view.active_tab(&self.workspace).map(|tab| tab.id);
                if shown != before {
                    self.keep_console_text(true);
                    // A table, a console or a plugin's tab shown takes the
                    // keys.
                    if self.shown_sheet_tab().or(self.shown_page_tab()).is_some() {
                        self.tools.focus(None);
                    }
                }
                self.forget_what_is_gone();
                self.follow_sheets();
                self.update_title();
                self.refresh_tools();
                self.clamp_picker();
            }
            Event::Answer { request, answer } => return self.on_answer(request, answer),
            Event::Problem { message } => {
                let toast = Toast::new(message, ToastKind::Error).lasting(STARTUP_PROBLEM);
                self.toasts.push(toast);
            }
            Event::FilesFound { roots, query, found, .. } => {
                return self.tools.files.search.answer(&roots, &query, found);
            }
            Event::GitStatus { path, status } => {
                // Files on disk changed: the diffs shown of them too.
                if let Some(viewer) = &mut self.diff {
                    viewer.invalidate(&path);
                }
                self.tools.files.changes.insert(path, status);
                self.refresh_tools();
                self.request_diff();
            }
            Event::TableEdits { tab, edits } => self.sheets.held(tab, edits),
            Event::GitBusy { busy } => self.tools.changes.running = busy,
            Event::Folder { path, folder } => {
                // Only listings of folders still shown are kept.
                if !self.tools.files.tree.folders.contains(&path) {
                    return false;
                }
                self.tools.files.listings.insert(path, folder);
                // Files changed: what matches may have too.
                self.tools.files.search.resend();
                self.refresh_tools();
            }
            Event::Activity { activity } => {
                self.activity = activity;
                self.refresh_running();
                self.update_title();
            }
            Event::Sessions { sessions } => {
                self.agent_sessions = sessions;
                // The picker's list may have shrunk.
                let (total, rows) = self.picker_size();
                if let Some(picker) = &mut self.picker {
                    picker.clamp(total, rows);
                }
            }
            Event::Screenshots { screenshots } => {
                let new = self.shelf.update(screenshots);
                self.ask_pictures(new);
            }
            Event::Updates { updates } => self.on_updates(updates),
            Event::Screen { pane } => {
                let visited = self.guest.visiting.as_ref().is_some_and(|visit| visit.pane == pane);
                return visited || self.layout.pane(pane).is_some();
            }
            Event::Attention { pane, attention } => {
                self.notify(pane, attention);
                return false;
            }
            Event::Failed { message, .. } => self.toast(message, ToastKind::Error),
            Event::Sharing { invites, asks, presence } => self.on_sharing(invites, asks, presence),
            Event::Sync { sync } => self.on_sync(sync),
            Event::Devices { devices } => self.on_devices(devices),
            Event::Plugins { plugins } => self.on_plugins(plugins),
            Event::PluginView { at, content } => return self.on_plugin_view(&at, content),
            Event::PluginNotice { plugin, message, tone } => {
                self.on_plugin_notice(&plugin, &message, tone);
            }
            Event::Visits { visits } => self.on_visits(visits),
            Event::Joined { ask, person } => {
                self.on_joined(ask, person);
                return true;
            }
            // The overview is drawn from the workspace, view and activity
            // this interface has already; conversations are for apps that
            // show agents as a chat.
            Event::Overview { .. }
            | Event::Focus { .. }
            | Event::Conversation { .. }
            // For guests' clients only.
            | Event::Shared { .. }
            | Event::Unshared { .. }
            | Event::ShutdownComplete => {
                return false;
            }
        }
        true
    }

    /// Goes on with what waited for the answer to `request`; returns
    /// whether the UI has to be redrawn.
    fn on_answer(&mut self, request: RequestId, answer: Answer) -> bool {
        self.engine.answered(request);
        self.showing.take_if(|showing| *showing == request);
        match answer {
            Answer::Git(reply) => self.on_git_reply(request, reply),
            Answer::Database(reply) => return self.on_database_reply(request, reply),
            Answer::Disk(reply) => return self.on_disk_answer(request, Ok(reply)),
            Answer::Found(found) => return self.tools.files.search.answered_by(request, found),
            Answer::PluginAdded(added) => return self.on_plugin_added(request, &added),
            Answer::PluginsFound(found) => return self.on_plugins_found(request, found),
            Answer::PluginLog(log) => return self.on_plugin_log(request, log),
            Answer::PluginRan(ran) => {
                let known = self.on_plugin_ran(request, Ok(&ran));
                if let Some(target) = ran.show.filter(|_| known) {
                    self.engine.send(ViewCommand::to(target).into());
                }
                if let Some(address) = ran.open.filter(|_| known) {
                    self.open_address(&address);
                }
                if let Some(text) = ran.copy.filter(|_| known) {
                    match self.clipboard.copy(&text) {
                        Ok(()) if ran.message.is_some() => {}
                        Ok(()) => self.toast("Copied", ToastKind::Info),
                        Err(err) => self.toast(format!("Copy failed: {err}"), ToastKind::Error),
                    }
                }
                return known;
            }
            Answer::Failed(failure) => return self.on_failure(request, failure),
            // What they opened or changed is told as an event before; the
            // others are for apps that show agents as a chat, and within
            // floon.
            Answer::Done => {
                self.on_plugins_done(request);
                return false;
            }
            Answer::Opened(_)
            | Answer::Subscribed(_)
            | Answer::Earlier(_)
            | Answer::Image(_)
            | Answer::Work(_)
            | Answer::Costs(_)
            | Answer::Models(_)
            | Answer::File(_)
            | Answer::Invited(_)
            | Answer::PluginAnswered(_)
            | Answer::Fetched(_)
            | Answer::Asked(_) => return false,
        }
        true
    }

    /// `request` was not carried out: said where it was asked for, else in
    /// a toast.
    fn on_failure(&mut self, request: RequestId, failure: Failure) -> bool {
        if self.disk_asks.contains_key(&request) {
            return self.on_disk_answer(request, Err(failure.message));
        }
        if self.database_asks.contains_key(&request) {
            let reply = DatabaseReply::Failed { message: failure.message };
            return self.on_database_reply(request, reply);
        }
        if self.on_plugin_ran(request, Err(&failure.message)) {
            return true;
        }
        if self.on_plugins_failure(request, &failure) {
            return true;
        }
        if self.on_no_prompt(request, &failure) {
            return true;
        }
        self.git_failed(request);
        // One asked after it counts.
        if failure.code == ErrorCode::Cancelled {
            return false;
        }
        self.toast(failure.message, ToastKind::Error);
        true
    }

    /// Drops what refers to projects, tabs or panes that were closed: the
    /// overlays acting on them, a selection, a drag, remembered sizes.
    fn forget_what_is_gone(&mut self) {
        let workspace = Arc::clone(&self.workspace);
        self.forget_closed_share();
        if self.menu.as_ref().is_some_and(|menu| !menu.is_valid(&workspace)) {
            self.menu = None;
        }
        if self.dialog.as_ref().is_some_and(|dialog| !dialog.is_valid(&workspace)) {
            self.dialog = None;
        }
        self.refresh_running();
        if let Some(project) = self.picker.as_ref().and_then(Picker::project)
            && workspace.project(project).is_none()
        {
            self.picker = None;
        }
        if self.switcher.as_mut().is_some_and(|s| !s.retain_existing(&workspace)) {
            self.switcher = None;
        }
        // Sessions opened or closed change the picker's list.
        let (total, rows) = self.picker_size();
        if let Some(picker) = &mut self.picker {
            picker.clamp(total, rows);
        }
        if self.selection.is_some_and(|s| workspace.find_pane(s.pane).is_none()) {
            self.selection = None;
        }
        // A drag ends with the pane it moves, or when the layout whose
        // line it moves was rearranged.
        let drag_valid = match &self.drag {
            Some(Drag::Divider { divider, panes }) => {
                workspace.find_tab(divider.tab).is_some_and(|(_, tab)| {
                    tab.layout().is_some_and(|layout| layout.panes() == *panes)
                })
            }
            Some(Drag::Scrollbar { pane, .. } | Drag::Forward(pane, _)) => {
                workspace.find_pane(*pane).is_some()
            }
            Some(Drag::Tab { tab, .. } | Drag::SidebarTab { tab, .. }) => {
                workspace.find_tab(*tab).is_some()
            }
            Some(Drag::Project { project, .. }) => workspace.project(*project).is_some(),
            Some(Drag::Panel { panel, .. }) => self.has_dragged_panel(panel),
            _ => true,
        };
        if !drag_valid {
            self.drag = None;
        }
        self.pane_sizes.retain(|pane, _| workspace.find_pane(*pane).is_some());
    }

    /// Rebuilds the panels' contents. While Files or Git shows, the folders of
    /// the active tab are watched: Git shows the changes of their
    /// repositories.
    fn refresh_tools(&mut self) {
        let shown = [Panel::Files, Panel::Git].iter().any(|panel| self.panels().shows(panel));
        let roots = if shown { self.snapshot().file_roots() } else { Vec::new() };
        if !shown {
            self.tools.files.search.close();
        }
        let view = Arc::clone(&self.view);
        let watch = self
            .tools
            .files
            .rebuild(&roots, |folder, default| view.is_folder_expanded(folder, default));
        if let Some(folders) = watch {
            self.engine.send(Command::WatchFolders { folders });
        }
        self.tools.changes.set_by_folder(self.view.changes_by_folder());
        self.tools.changes.rebuild(&self.tools.files.changes);
        self.send_file_query();
        self.refresh_database();
        self.follow_plugin_views();
    }

    /// Asks the engine for the matches of the file search, if it has a new
    /// query or other folders.
    pub(super) fn send_file_query(&mut self) {
        let roots = self.tools.files.roots.clone();
        let search = &mut self.tools.files.search;
        if let Some(command) = search.request(&roots) {
            search.asked_as(self.engine.send(command));
        }
    }

    /// Has floon look for a new version and install it; the status bar
    /// shows how far it got.
    pub(super) fn check_for_updates(&mut self) {
        if self.updates.busy() {
            return;
        }
        self.update_asked = true;
        self.update_answered = None;
        self.engine.send(Command::Update(UpdateRequest::Check));
    }

    fn on_updates(&mut self, updates: Arc<Updates>) {
        if !updates.busy() && std::mem::take(&mut self.update_asked) {
            let none = updates.progress == Some(UpdateProgress::UpToDate);
            self.update_answered = none.then(|| Instant::now() + UPDATE_ANSWER);
        }
        self.updates = updates;
    }

    fn reload_config(&mut self) {
        match Config::load(&self.options.config_path) {
            Ok(config) if config != self.options.config => {
                self.quit_key = parse_binding(&config.keys.quit);
                self.switch_key = parse_binding(&config.keys.switch_tab);
                self.panel_keys = PanelKeys::of(&config.keys);
                self.tab_keys = TabKeys::of(&config.keys);
                self.focus_keys = FocusKeys::of(&config.keys);
                self.prompt_keys = prompts::PromptKeys::of(&config.keys);
                self.screenshots_key = parse_binding(&config.keys.screenshots);
                self.phone_key = parse_binding(&config.keys.phone);
                self.commands_key = parse_binding(&config.keys.plugin_commands);
                self.plugin_keys =
                    PluginKeys::of(&config.keys.plugins, &config.keys.plugin_commands);
                self.hide_key = parse_binding(&config.keys.hide_projects);
                self.animations.set_enabled(config.ui.animations);
                self.options.config = config;
                self.toast("Configuration reloaded", ToastKind::Info);
                self.choose_theme();
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(%err, "configuration not reloaded");
                self.toast("Configuration has errors; kept the previous one", ToastKind::Error);
            }
        }
    }

    /// Takes the theme the configuration names.
    fn choose_theme(&mut self) {
        let id = &self.options.config.ui.theme;
        self.scheme = theme::find(id);
        if self.scheme.is_none() && id != config::TERMINAL_THEME {
            let problem = format!("There is no theme “{id}”; floon uses your terminal's colors");
            self.toast(problem, ToastKind::Error);
        }
        self.dress();
    }

    /// Puts on the theme chosen, as it fits the terminal now.
    fn dress(&mut self) {
        let terminal = self.outer_colors.known();
        let theme = match &self.scheme {
            Some(scheme) => Theme::of(scheme, terminal),
            None => Theme::new(terminal),
        };
        self.theme = theme.with_icons(Icons::of(self.options.config.ui.icons));
        crate::desktop::color_cursor(self.theme.cursor());
    }

    /// Says that the user is at this window, or left it: while they are
    /// here, phones are not told what agents ask. That they use it is said
    /// once a second at most.
    fn say_window_use(&mut self, event: &InputEvent) {
        let change = match event {
            InputEvent::FocusGained => WindowUse::Focused,
            InputEvent::FocusLost => WindowUse::Left,
            _ => {
                if self.said_used.is_some_and(|said| said.elapsed() < Duration::from_secs(1)) {
                    return;
                }
                self.said_used = Some(Instant::now());
                WindowUse::Used
            }
        };
        self.engine.tell(Command::WindowUse { change });
    }

    /// Handles what came from the terminal: what the user did, and between
    /// it the terminal's colors.
    fn on_input(&mut self, event: InputEvent) -> Handled {
        let (events, palette) = self.outer_colors.sift(event);
        if palette.is_some() {
            self.dress();
            return Handled::Redraw;
        }
        self.on_user_inputs(events)
    }

    fn on_outer_colors(&mut self, due: Due) -> Handled {
        match due {
            Due::Ask(question) => {
                ask_outer(question);
                Handled::Nothing
            }
            Due::Typed(events) => self.on_user_inputs(events),
        }
    }

    fn on_user_inputs(&mut self, events: Vec<InputEvent>) -> Handled {
        if events.is_empty() {
            Handled::Nothing
        } else if events.into_iter().any(|event| self.on_user_input(event)) {
            Handled::Quit
        } else {
            Handled::Redraw
        }
    }

    /// Handles user input; returns whether the user asked to quit.
    fn on_user_input(&mut self, event: InputEvent) -> bool {
        if let Some(question) = self.outer_colors.question(&event) {
            ask_outer(question);
        }
        self.say_window_use(&event);
        if is_press(&event) {
            self.forget_awaited_menu();
        }
        match event {
            InputEvent::Key(key) => self.on_key(key),
            InputEvent::Mouse(mouse) => self.on_mouse(mouse),
            InputEvent::FocusGained | InputEvent::FocusLost => {
                self.window_focused = matches!(event, InputEvent::FocusGained);
                false
            }
            InputEvent::Paste(text) => {
                self.on_paste(text);
                false
            }
            InputEvent::Resize(..) => false,
        }
    }

    /// Pasted text goes where keys go: to the overlay's field, where it has
    /// one, else nowhere, so that it does not reach the pane below; to the
    /// session of another's that shows, while the user writes there; else
    /// to the pane focused.
    fn on_paste(&mut self, text: String) {
        if let Some(dialog) = &mut self.dialog {
            if let Some(input) = &mut dialog.input {
                input.insert(&text);
            } else if let Some(settings) = &mut dialog.settings {
                settings.paste(&text);
                dialog.error = None;
            }
        } else if let Some(question) = &mut self.question {
            question.paste(&text);
        } else if let Some(dialog) = &mut self.connection_dialog {
            dialog.paste(&text);
        } else if let Some(dialog) = &mut self.plugins_dialog {
            let outcomes = dialog.paste(&text);
            self.do_in_plugins(outcomes);
        } else if self.tools.plugins.focused.is_some()
            && !self.modal()
            && self.paste_into_plugin(&text)
        {
            // The panel has the keys, whatever tab shows beside it.
        } else if let Some(tab) = self.shown_sheet() {
            tab.view.paste(&text);
            self.keep_console_text(false);
        } else if self.connect.is_some() {
            self.paste_into_connect(&text);
        } else if self.share.is_some()
            || self.join_shown()
            || self.pairing_shown()
            || self.diff.is_some()
            || self.commits.is_some()
        {
            // Nothing to paste into.
        } else if let Some(picker) = &mut self.picker {
            picker.query.insert(&text);
            picker.reset();
            self.settle_picker(true);
            self.find_folders();
        } else if self.tools.changes.focused && self.tools.changes.part == Part::Message {
            self.tools.changes.message.insert(&text);
            self.tools.changes.error = None;
        } else if self.tools.files.focused && self.tools.files.search.active {
            self.tools.files.search.paste(&text);
            self.send_file_query();
        } else if self.tools.database.focused && self.tools.database.filtering {
            self.tools.database.paste(&text);
        } else if self.menu.is_some() || self.paste_into_plugin(&text) {
            // Nothing else to paste into.
        } else if self.guest.visiting.is_some() {
            self.send_to_visited(PaneInput::Paste(text));
        } else {
            self.send_to_focused(PaneInput::Paste(text));
        }
    }
}

/// Asks the outer terminal. Best effort: without an answer the colors stay.
fn ask_outer(question: &str) {
    let _ = crate::desktop::write_outer(question);
}

/// Input that is there already. Polled in the task of the event loop, so that
/// the stream wakes it when input comes later.
async fn waiting_input(input: &mut EventStream) -> std::io::Result<Option<InputEvent>> {
    tokio::select! {
        biased;
        Some(event) = input.next() => event.map(Some),
        () = std::future::ready(()) => Ok(None),
    }
}

/// Whether `event` presses or releases a mouse button.
fn is_click(event: &InputEvent) -> bool {
    matches!(
        event,
        InputEvent::Mouse(MouseEvent { kind: MouseEventKind::Down(_) | MouseEventKind::Up(_), .. })
    )
}

/// Whether the user does something with `event`, rather than let go of a
/// button or move the pointer.
fn is_press(event: &InputEvent) -> bool {
    matches!(
        event,
        InputEvent::Key(_)
            | InputEvent::Paste(_)
            | InputEvent::Mouse(MouseEvent { kind: MouseEventKind::Down(_), .. })
    )
}

async fn sleep_until(deadline: Option<Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline.into()).await;
    }
}

fn parse_binding(text: &str) -> Option<KeyBinding> {
    KeyBinding::parse(text)
        .inspect_err(|err| tracing::warn!(%err, "invalid key binding ignored"))
        .ok()
        .flatten()
}

/// What a shortcut does to tabs and terminals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TabKey {
    NewTab,
    CloseTerminal,
    Split(model::Axis),
}

/// The shortcuts that open tabs, split and close terminals.
#[derive(Debug, Clone, Copy, Default)]
struct TabKeys {
    new_tab: Option<KeyBinding>,
    close_terminal: Option<KeyBinding>,
    split_right: Option<KeyBinding>,
    split_down: Option<KeyBinding>,
}

impl TabKeys {
    fn of(keys: &config::KeyConfig) -> Self {
        Self {
            new_tab: parse_binding(&keys.new_tab),
            close_terminal: parse_binding(&keys.close_terminal),
            split_right: parse_binding(&keys.split_right),
            split_down: parse_binding(&keys.split_down),
        }
    }

    fn of_key(self, key: &crossterm::event::KeyEvent) -> Option<TabKey> {
        let matches = |binding: Option<KeyBinding>| binding.is_some_and(|b| b.matches(key));
        if matches(self.new_tab) {
            Some(TabKey::NewTab)
        } else if matches(self.close_terminal) {
            Some(TabKey::CloseTerminal)
        } else if matches(self.split_right) {
            Some(TabKey::Split(model::Axis::Horizontal))
        } else if matches(self.split_down) {
            Some(TabKey::Split(model::Axis::Vertical))
        } else {
            None
        }
    }
}

/// The shortcuts that move between split terminals.
#[derive(Debug, Clone, Copy)]
struct FocusKeys([(Option<KeyBinding>, model::Side); 4]);

impl FocusKeys {
    fn of(keys: &config::KeyConfig) -> Self {
        Self([
            (parse_binding(&keys.focus_left), model::Side::Left),
            (parse_binding(&keys.focus_right), model::Side::Right),
            (parse_binding(&keys.focus_up), model::Side::Top),
            (parse_binding(&keys.focus_down), model::Side::Bottom),
        ])
    }

    /// The direction `key` moves in.
    fn side(self, key: &crossterm::event::KeyEvent) -> Option<model::Side> {
        self.0
            .into_iter()
            .find(|(binding, _)| binding.is_some_and(|b| b.matches(key)))
            .map(|(_, side)| side)
    }
}

/// The shortcuts that show or hide the sidebars.
#[derive(Debug, Clone, Copy, Default)]
struct PanelKeys {
    left: Option<KeyBinding>,
    right: Option<KeyBinding>,
    both: Option<KeyBinding>,
}

impl PanelKeys {
    fn of(keys: &config::KeyConfig) -> Self {
        Self {
            left: parse_binding(&keys.toggle_left),
            right: parse_binding(&keys.toggle_right),
            both: parse_binding(&keys.toggle_sides),
        }
    }

    /// The sidebars `key` shows or hides.
    fn sides(self, key: &crossterm::event::KeyEvent) -> Option<&'static [SidebarSide]> {
        let matches = |binding: Option<KeyBinding>| binding.is_some_and(|b| b.matches(key));
        if matches(self.left) {
            Some(&[SidebarSide::Left])
        } else if matches(self.right) {
            Some(&[SidebarSide::Right])
        } else if matches(self.both) {
            Some(&SidebarSide::ALL)
        } else {
            None
        }
    }
}
