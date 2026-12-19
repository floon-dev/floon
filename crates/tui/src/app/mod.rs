//! The application: the event loop and the interface's state. Input
//! handling, actions and drawing live in the submodules.

mod database;
mod draw;
mod git;
mod guest;
mod keyboard;
mod mouse;
mod perform;
mod phone;
mod share;
mod sync;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use crossterm::event::{Event as InputEvent, EventStream, MouseEvent, MouseEventKind};
use engine::ScreenSource;
use engine::{Connection, Started};
use futures::StreamExt;
use model::{PaneId, PanelKind, PersonId, ProjectId, TabId, View, Workspace};
use protocol::{Activity, AgentSessions, Command, Event, PaneInput, SyncState};
use ratatui::layout::{Position, Rect};
use screen::{CursorShape, GridSize, MouseButton};
use store::Config;
use tokio::sync::mpsc::{self, UnboundedReceiver};

use crate::{
    Result,
    animation::{self, Animations},
    clipboard::Clipboard,
    geometry::{Divider, PanelArea, ScreenLayout},
    hit::{CommitsList, DiffPane, Hit, HitMap, Movable},
    keys::KeyBinding,
    pointer::Pointer,
    screen_guard::ScreenGuard,
    selection::Selection,
    theme::{Icons, Palette, Theme},
    views::{
        changes::Part,
        commits_dialog::CommitsDialog,
        dialog::Dialog,
        diff_view::DiffViewer,
        menu::Menu,
        phone::PhoneDialog,
        picker::{Choice, Picker},
        placement::Offset,
        screenshots::Shelf,
        share::ShareDialog,
        sidebar::ProjectList,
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
    /// Looks for new versions and installs them: on start where the
    /// configuration says so, and when the user asks.
    pub update_checker: update::Checker,
    /// Problems found while starting, shown as errors.
    pub problems: Vec<String>,
    /// Pairs phones and serves them; `None` where this window does not.
    pub remote: Option<remote::RemoteHandle>,
    /// Joins others' sessions; `None` where this window does not.
    pub guest: Option<::guest::GuestHandle>,
}

/// Runs the user interface until the user quits.
pub async fn run(started: Started, mut options: Options) -> Result<()> {
    let Started { client, screens, .. } = started;
    let engine::Client { connection, events } = client;
    let (config_tx, config_changes) = mpsc::unbounded_channel();
    let _watcher = store::watch_file(&options.config_path, move || {
        let _ = config_tx.send(());
    })
    .inspect_err(|err| tracing::warn!(%err, "configuration hot reload unavailable"))
    .ok();

    // Asked before the UI takes over the terminal's input.
    let theme = Theme::new(Palette::query()).with_icons(Icons::of(options.config.ui.icons));
    let picker = crate::thumbnails::query_picker();
    let mut guard = ScreenGuard::enter()?;
    let problems = std::mem::take(&mut options.problems);
    let mut app = App::new(connection, screens, options, (&theme, picker));
    for problem in problems {
        app.toasts.push(Toast::new(problem, ToastKind::Error).lasting(STARTUP_PROBLEM));
    }
    if app.options.config.updates.check {
        app.check_for_updates(app.options.config.updates.auto_install, false);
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
    Panel(PanelArea),
    Select,
    /// Moving the file browser's scrollbar thumb, held `grab` rows below
    /// its top.
    ToolScrollbar {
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
    /// Moving the scrollbar thumb of the table shown.
    TableScrollbar {
        grab: u16,
    },
    /// Moving the sideways scrollbar thumb of the table shown.
    TableSideways {
        grab: u16,
    },
    /// Selecting text of the console shown.
    ConsoleText,
    /// Moving the line between the console's text and its results.
    ConsoleSplit,
    /// Moving a scrollbar thumb of the diff viewer.
    DiffScrollbar {
        pane: DiffPane,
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
    panels: Vec<PanelKind>,
    menu: Option<Rect>,
    dialog: Option<Rect>,
    picker: Option<Rect>,
    commits: Option<Rect>,
    diff: Option<Rect>,
    connection: Option<Rect>,
    phone: Option<Rect>,
    share: Option<Rect>,
    join: Option<Rect>,
    /// Highest toast id drawn so far.
    toast: Option<u64>,
}

struct App {
    engine: Connection,
    screens: Arc<dyn ScreenSource>,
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
    /// Show or hide the left panel, the right one, both.
    panel_keys: PanelKeys,
    /// Shows or hides the screenshots.
    screenshots_key: Option<KeyBinding>,
    /// Opens the phone dialog.
    phone_key: Option<KeyBinding>,
    hide_key: Option<KeyBinding>,
    /// The screenshots to paste with a click.
    shelf: Shelf,
    theme: Theme,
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
    /// Since when the pointer rests on the hovered element; `None` after a
    /// click, which hides the tooltip until the pointer moves on.
    hover_since: Option<Instant>,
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
    /// How the check for a new version went last, for the status bar.
    update: Option<update::Progress>,
    /// What the check that runs tells, until it ends.
    updates: Option<UnboundedReceiver<update::Progress>>,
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
    connection: Option<crate::views::connection_dialog::ConnectionDialog>,
    /// Requests about databases not answered yet, and what each was for.
    database_asks: HashMap<protocol::RequestId, database::DatabaseAsk>,
    /// The whole screen as last drawn.
    screen: Rect,
    selection: Option<Selection>,
    project_list: ProjectList,
    /// The tools panel's views: files, git.
    tools: ToolViews,
    toasts: Vec<Toast>,
    /// What the remote service shows: pairing, the phones paired.
    remote: Arc<remote::RemoteState>,
    /// The phone dialog, when open.
    phone: Option<PhoneDialog>,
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
        screens: Arc<dyn ScreenSource>,
        options: Options,
        (theme, picker): (&Theme, ratatui_image::picker::Picker),
    ) -> Self {
        let quit_key = parse_binding(&options.config.keys.quit);
        let switch_key = parse_binding(&options.config.keys.switch_tab);
        let panel_keys = PanelKeys::of(&options.config.keys);
        let tab_keys = TabKeys::of(&options.config.keys);
        let focus_keys = FocusKeys::of(&options.config.keys);
        let screenshots_key = parse_binding(&options.config.keys.screenshots);
        let phone_key = parse_binding(&options.config.keys.phone);
        let hide_key = parse_binding(&options.config.keys.hide_projects);
        let animations = Animations::new(options.config.ui.animations);
        Self {
            engine,
            screens,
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
            panel_keys,
            screenshots_key,
            phone_key,
            hide_key,
            shelf: Shelf::new(picker),
            theme: *theme,
            clipboard: Clipboard::new(),
            animations,
            shown: Shown::default(),
            layout: ScreenLayout::default(),
            hits: HitMap::default(),
            hover: None,
            keys_lead: false,
            pointer_at: Position::ORIGIN,
            hover_since: None,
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
            update: None,
            updates: None,
            update_asked: false,
            update_answered: None,
            commits: None,
            waiting_pushes: std::collections::VecDeque::new(),
            popped_up: None,
            diff: None,
            diff_files_width: None,
            sheets: crate::sheets::Sheets::default(),
            connection: None,
            database_asks: HashMap::new(),
            screen: Rect::default(),
            selection: None,
            project_list: ProjectList::default(),
            tools: ToolViews::default(),
            toasts: Vec::new(),
            remote: Arc::default(),
            phone: None,
            sharing: crate::sharing::Sharing::default(),
            share: None,
            told_of_writing: HashSet::new(),
            guest: guest::Guesting::default(),
            pane_sizes: HashMap::new(),
            cursor_shape: None,
        }
    }

    #[expect(clippy::too_many_lines, reason = "one loop over every source of changes")]
    async fn run(
        &mut self,
        guard: &mut ScreenGuard,
        mut events: UnboundedReceiver<Event>,
        mut config_changes: UnboundedReceiver<()>,
    ) -> Result<()> {
        let mut input = EventStream::new();
        let mut needs_draw = true;
        let mut remote_changes = self.options.remote.as_ref().map(remote::RemoteHandle::state);
        if let Some(changes) = &mut remote_changes {
            self.remote = changes.borrow_and_update().clone();
        }
        let mut guest_changes = self.options.guest.as_ref().map(::guest::GuestHandle::state);
        if let Some(changes) = &mut guest_changes {
            self.guest.state = changes.borrow_and_update().clone();
        }
        let mut guest_screens = self.options.guest.as_ref().map(|guest| guest.screens().changes());
        // When the last frame was drawn: animations and spinners draw the
        // next one a fixed time after it. A deadline, not a sleep started
        // anew on each pass, which events arriving often would postpone
        // for good.
        let mut drawn_at = Instant::now();
        // What the engine sent on connecting, the model first, shows in
        // the first frame.
        while let Ok(event) = events.try_recv() {
            self.on_engine_event(event);
        }
        self.update_title();
        self.refresh_tools();
        self.watch_screenshots();
        // Input handled since the last frame without drawing it.
        let mut deferred = 0;
        let quit = loop {
            if needs_draw {
                // Input already waiting, e.g. the rest of a burst of wheel
                // steps, is applied before the frame: a frame per event
                // would fall behind a fast wheel. Polled in this task, so
                // that the stream wakes it when input comes later.
                if deferred < MAX_INPUT_BATCH {
                    let waiting = tokio::select! {
                        biased;
                        Some(event) = input.next() => Some(event?),
                        () = std::future::ready(()) => None,
                    };
                    if let Some(event) = waiting {
                        // What follows a click refers to what it changed
                        // on screen; it is drawn first.
                        deferred = if is_click(&event) { MAX_INPUT_BATCH } else { deferred + 1 };
                        if self.on_input(event) {
                            break true;
                        }
                        continue;
                    }
                }
                self.draw(guard)?;
                drawn_at = Instant::now();
                needs_draw = false;
                deferred = 0;
            }
            let next_toast_expiry = self.toasts.iter().map(|t| t.until).min();
            let tooltip_due = self.tooltip_due().filter(|due| *due > Instant::now());
            let switch_due = self.switcher.as_ref().and_then(|switcher| switcher.until);
            tokio::select! {
                Some(event) = input.next() => {
                    let event = event?;
                    deferred = if is_click(&event) { MAX_INPUT_BATCH } else { 0 };
                    if self.on_input(event) {
                        break true;
                    }
                    needs_draw = true;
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
                Some(state) = next_change(&mut remote_changes), if remote_changes.is_some() => {
                    self.on_remote_state(state);
                    needs_draw = true;
                }
                Some(state) = next_change(&mut guest_changes), if guest_changes.is_some() => {
                    self.on_guest_state(state);
                    needs_draw = true;
                }
                Some(_) = next_change(&mut guest_screens), if guest_screens.is_some() => {
                    needs_draw |= self.guest.visiting.is_some();
                }
                () = tokio::time::sleep(Duration::from_secs(1)), if self.phone_counting_down() || self.share_counting_down() => {
                    needs_draw = true;
                }
                progress = next_update(&mut self.updates), if self.updates.is_some() => {
                    self.on_update_progress(progress);
                    needs_draw = true;
                }
                () = tokio::time::sleep_until((drawn_at + animation::FRAME).into()),
                    if self.animations.is_running() => {
                    needs_draw = true;
                }
                () = tokio::time::sleep_until((drawn_at + SPINNER_FRAME).into()), if self.agent_working()
                || self.tools.changes.is_busy()
                || self.connection.as_ref().is_some_and(crate::views::connection_dialog::ConnectionDialog::is_busy)
                || crate::views::status_bar::busy(self.update.as_ref()) => {
                    needs_draw = true;
                }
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
                    let now = Instant::now();
                    self.toasts.retain(|toast| toast.until > now);
                    needs_draw = true;
                }
            }
        };
        if quit {
            self.keep_console_text(true);
            self.shut_down(&mut events).await;
        }
        Ok(())
    }

    /// Tells the engine to stop, and waits a while until it saved.
    async fn shut_down(&self, events: &mut UnboundedReceiver<Event>) {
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
                    // A table or console shown takes the keys.
                    if self.shown_sheet_tab().is_some() {
                        self.tools.focus(None);
                    }
                }
                self.forget_what_is_gone();
                self.follow_sheets();
                self.update_title();
                self.refresh_tools();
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
            Event::Git { reply, .. } => self.on_git_reply(reply),
            Event::Database { request, reply } => return self.on_database_reply(request, reply),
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
            Event::Screenshots { screenshots } => self.shelf.update(screenshots),
            Event::Screen { pane } => return self.layout.pane(pane).is_some(),
            Event::Attention { pane, attention } => {
                self.notify(pane, attention);
                return false;
            }
            Event::Error { message, .. } => self.toast(message, ToastKind::Error),
            Event::Sharing { invites, asks, presence } => self.on_sharing(invites, asks, presence),
            Event::Sync { sync } => self.on_sync(sync),
            Event::Joined { ask, person } => {
                self.on_joined(ask, person);
                return true;
            }
            // The overview is drawn from the workspace, view and activity
            // this interface has already; conversations are for apps that
            // show agents as a chat.
            Event::Overview { .. }
            | Event::Conversation { .. }
            | Event::Earlier { .. }
            | Event::Image { .. }
            | Event::Attachment { .. }
            | Event::Taken { .. }
            // For a client that asks to join, and guests' clients only.
            | Event::Asked { .. }
            | Event::Shared { .. }
            | Event::Unshared { .. }
            | Event::ShutdownComplete => {
                return false;
            }
        }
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
        if let Some(Choice::NewTab(project)) = self.picker.as_ref().map(|p| &p.of)
            && workspace.project(*project).is_none()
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
            _ => true,
        };
        if !drag_valid {
            self.drag = None;
        }
        self.pane_sizes.retain(|pane, _| workspace.find_pane(*pane).is_some());
    }

    /// Rebuilds the tools' views. While the panel shows, the folders of the
    /// active tab are watched, whichever tool is chosen: the git panel
    /// shows the changes of their repositories, and switching tools is
    /// instant.
    fn refresh_tools(&mut self) {
        let shown = self.view.panel(PanelKind::Tools).is_some_and(|panel| panel.visible);
        let roots = if shown { self.snapshot().file_roots() } else { Vec::new() };
        if !shown {
            self.tools.focus(None);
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
    }

    /// Asks the engine for the matches of the file search, if it has a new
    /// query or other folders.
    pub(super) fn send_file_query(&mut self) {
        let roots = self.tools.files.roots.clone();
        if let Some(command) = self.tools.files.search.request(&roots) {
            self.engine.send(command);
        }
    }

    /// Looks for a new version on a thread of its own, and with `install`
    /// installs it; the status bar shows how far it got. While a check
    /// runs, another is not started.
    pub(super) fn check_for_updates(&mut self, install: bool, asked: bool) {
        if self.updates.is_some() {
            return;
        }
        self.update_asked = asked;
        self.update_answered = None;
        let (sender, receiver) = mpsc::unbounded_channel();
        let checker = self.options.update_checker.clone();
        // Detached: an unfinished check is simply repeated on the next start.
        let thread = std::thread::Builder::new().name("update-check".into()).spawn(move || {
            checker.run(install, asked, &mut |progress| drop(sender.send(progress)));
        });
        match thread {
            Ok(_) => self.updates = Some(receiver),
            Err(err) => tracing::warn!(%err, "update check not started"),
        }
    }

    /// Shows how the update check goes; `None` once it ended.
    fn on_update_progress(&mut self, progress: Option<update::Progress>) {
        let Some(progress) = progress else {
            self.updates = None;
            return;
        };
        if progress == update::Progress::UpToDate && self.update_asked {
            self.update_answered = Some(Instant::now() + UPDATE_ANSWER);
        }
        self.update = Some(progress);
    }

    /// Asks the engine for the screenshots in the folder configured, else
    /// where the system saves them.
    fn watch_screenshots(&self) {
        let folder = self.options.config.screenshots.folder.trim();
        let folder =
            (!folder.is_empty()).then(|| engine::expand_home(std::path::Path::new(folder)));
        self.engine.send(Command::WatchScreenshots { folder });
    }

    fn reload_config(&mut self) {
        match Config::load(&self.options.config_path) {
            Ok(config) if config != self.options.config => {
                self.quit_key = parse_binding(&config.keys.quit);
                self.switch_key = parse_binding(&config.keys.switch_tab);
                self.panel_keys = PanelKeys::of(&config.keys);
                self.tab_keys = TabKeys::of(&config.keys);
                self.focus_keys = FocusKeys::of(&config.keys);
                self.screenshots_key = parse_binding(&config.keys.screenshots);
                self.phone_key = parse_binding(&config.keys.phone);
                self.hide_key = parse_binding(&config.keys.hide_projects);
                let folder_changed = config.screenshots != self.options.config.screenshots;
                self.animations.set_enabled(config.ui.animations);
                self.theme = self.theme.with_icons(Icons::of(config.ui.icons));
                self.options.config = config;
                if folder_changed {
                    self.watch_screenshots();
                }
                self.toast("Configuration reloaded", ToastKind::Info);
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(%err, "configuration not reloaded");
                self.toast("Configuration has errors; kept the previous one", ToastKind::Error);
            }
        }
    }

    /// Handles user input; returns whether the user asked to quit.
    fn on_input(&mut self, event: InputEvent) -> bool {
        // While the user is here, phones are not told what agents ask.
        if let Some(remote) = &self.options.remote {
            match event {
                InputEvent::FocusGained => remote.window_focused(true),
                InputEvent::FocusLost => remote.window_focused(false),
                _ => remote.window_used(),
            }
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
        } else if let Some(dialog) = &mut self.connection {
            dialog.paste(&text);
        } else if let Some(tab) = self.shown_table() {
            tab.view.paste(&text);
            self.keep_console_text(false);
        } else if self.phone.is_some() {
            self.paste_into_phone(&text);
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
        } else if self.tools.changes.focused && self.tools.changes.part == Part::Message {
            self.tools.changes.message.insert(&text);
            self.tools.changes.error = None;
        } else if self.tools.files.focused && self.tools.files.search.active {
            self.tools.files.search.paste(&text);
            self.send_file_query();
        } else if self.menu.is_some() {
            // Nothing to paste into.
        } else if self.guest.visiting.is_some() {
            self.send_to_visited(PaneInput::Paste(text));
        } else {
            self.send_to_focused(PaneInput::Paste(text));
        }
    }
}

/// Whether `event` presses or releases a mouse button.
fn is_click(event: &InputEvent) -> bool {
    matches!(
        event,
        InputEvent::Mouse(MouseEvent { kind: MouseEventKind::Down(_) | MouseEventKind::Up(_), .. })
    )
}

async fn next_update(
    updates: &mut Option<UnboundedReceiver<update::Progress>>,
) -> Option<update::Progress> {
    match updates {
        Some(updates) => updates.recv().await,
        None => std::future::pending().await,
    }
}

/// A watched value once it changes; never once its sender is gone.
async fn next_change<T: Clone>(changes: &mut Option<tokio::sync::watch::Receiver<T>>) -> Option<T> {
    let Some(receiver) = changes else { return std::future::pending().await };
    if receiver.changed().await.is_err() {
        *changes = None;
        return None;
    }
    Some(receiver.borrow_and_update().clone())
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
    fn of(keys: &store::KeyConfig) -> Self {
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
    fn of(keys: &store::KeyConfig) -> Self {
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

/// The shortcuts that show or hide the side panels.
#[derive(Debug, Clone, Copy, Default)]
struct PanelKeys {
    left: Option<KeyBinding>,
    right: Option<KeyBinding>,
    both: Option<KeyBinding>,
}

impl PanelKeys {
    fn of(keys: &store::KeyConfig) -> Self {
        Self {
            left: parse_binding(&keys.toggle_left),
            right: parse_binding(&keys.toggle_right),
            both: parse_binding(&keys.toggle_sides),
        }
    }

    /// The sides whose panels `key` shows or hides.
    fn sides(self, key: &crossterm::event::KeyEvent) -> Option<&'static [model::Side]> {
        let matches = |binding: Option<KeyBinding>| binding.is_some_and(|b| b.matches(key));
        if matches(self.left) {
            Some(&[model::Side::Left])
        } else if matches(self.right) {
            Some(&[model::Side::Right])
        } else if matches(self.both) {
            Some(&[model::Side::Left, model::Side::Right])
        } else {
            None
        }
    }
}
