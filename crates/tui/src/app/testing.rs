//! An app without a terminal and a floon of its own: a test presses its keys
//! and buttons, and what it asks for the sidebars is done as the service
//! does it.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

use client::{Connection, ScreenSource, Transport};
use config::Config;
use crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind as Mouse,
};
use model::{PaneId, Panel, PluginView, SidebarSide, View, Workspace};
use protocol::{
    Activity, AgentActivity, AgentKind, AgentState, Answer, Command, DiskRequest, Event,
    PaneActivity, Plugin, PluginAbout, PluginAccess, PluginId, PluginPlace, PluginSource,
    PluginState, PluginViewInfo, Plugins, RequestId, ViewCommand,
};
use ratatui::{buffer::Buffer, layout::Rect, style::Color};

use super::{App, Drag, Options};
use crate::{
    geometry::ScreenLayout,
    hit::{Hit, HitMap},
    panels::AreaId,
    views,
};

type Request = (Option<RequestId>, Command);

/// What the app asked for, until it is done.
#[derive(Debug, Clone, Default)]
struct Asked(Arc<Mutex<Vec<Request>>>);

impl Transport for Asked {
    fn send(&self, request: Option<RequestId>, command: Command) {
        self.0.lock().unwrap().push((request, command));
    }
}

struct NoScreens;

impl ScreenSource for NoScreens {
    fn screen(&self, _: PaneId) -> Option<Arc<screen::Screen>> {
        None
    }
}

/// An app on a screen, with two projects.
pub(super) struct TestApp {
    pub app: App,
    /// What was done to the view, in order.
    pub done: Vec<ViewCommand>,
    /// What was asked about the disk, for the test to answer.
    pub disk: Vec<(RequestId, DiskRequest)>,
    /// The projects made and moved, in order.
    pub sent: Vec<Command>,
    asked: Asked,
    screen: Rect,
    /// The last frame.
    drawn: Buffer,
}

impl TestApp {
    /// With a panel of each of `plugins`, none of them open.
    pub fn new((width, height): (u16, u16), plugins: &[&str]) -> Self {
        let asked = Asked::default();
        let screens: Arc<dyn ScreenSource> = Arc::new(NoScreens);
        let mut config = Config::default();
        // Whatever fonts the computer has.
        config.ui.icons = config::IconSet::Unicode;
        let options = Options { config, config_path: "/none".into(), notices: Vec::new() };
        let images = ratatui_image::picker::Picker::halfblocks();
        let app = App::new(
            Connection::new(asked.clone()),
            (Arc::clone(&screens), screens),
            options,
            (None, images),
        );
        let screen = Rect::new(0, 0, width, height);
        let (done, disk, sent) = (Vec::new(), Vec::new(), Vec::new());
        let mut test = Self { app, done, disk, sent, asked, screen, drawn: Buffer::empty(screen) };
        let mut workspace = Workspace::default();
        workspace.add_project(None, "/one".into());
        workspace.add_project(None, "/two".into());
        let mut view = View::default();
        view.select_project(&workspace, workspace.projects[0].id).unwrap();
        test.app
            .on_engine_event(Event::Model { workspace: Arc::new(workspace), view: Arc::new(view) });
        test.has_plugins(plugins.iter().map(|id| plugin(id)).collect());
        test
    }

    pub fn has_plugins(&mut self, plugins: Vec<Plugin>) {
        let plugins = Arc::new(Plugins { served: true, plugins, ..Plugins::default() });
        self.app.on_engine_event(Event::Plugins { plugins });
        self.settle();
    }

    /// What runs, by terminal: an agent's state, or else a program.
    pub fn runs(&mut self, programs: &[(PaneId, Option<AgentState>)]) {
        let panes = programs.iter().map(|&(pane, state)| {
            let agent = state.map(|state| AgentActivity {
                kind: AgentKind::ClaudeCode,
                state,
                session: None,
                question: None,
            });
            let program = "sleep".to_owned();
            (pane, PaneActivity { program, busy: true, agent, branch: None })
        });
        let activity = Arc::new(Activity { panes: panes.collect(), ..Activity::default() });
        self.app.on_engine_event(Event::Activity { activity });
        self.settle();
    }

    /// Has the service change the view.
    pub fn view(&mut self, command: ViewCommand) {
        self.app.engine.send(command.into());
        self.settle();
    }

    /// Does what the app asked for, a request at a time, and draws.
    pub fn settle(&mut self) {
        loop {
            let asked = std::mem::take(&mut *self.asked.0.lock().unwrap());
            if asked.is_empty() {
                break;
            }
            for (request, command) in asked {
                match (command, request) {
                    (Command::Disk(asked), Some(request)) => {
                        self.disk.push((request, asked));
                        continue;
                    }
                    (Command::View(command), _) => {
                        self.change_view(command);
                        self.draw();
                    }
                    (
                        command @ (Command::CreateProject { .. } | Command::SetProjectRoot { .. }),
                        _,
                    ) => self.sent.push(command),
                    _ => {}
                }
                if let Some(request) = request {
                    self.app.on_engine_event(Event::Answer { request, answer: Answer::Done });
                }
            }
        }
        self.draw();
    }

    fn change_view(&mut self, command: ViewCommand) {
        let mut view = (*self.app.view).clone();
        let workspace = &self.app.workspace;
        self.done.push(command.clone());
        match command {
            ViewCommand::UsePlugin { used } => view.use_plugin(used),
            ViewCommand::SelectProject { project } => {
                view.select_project(workspace, project).unwrap();
            }
            ViewCommand::RevealPane { pane } => {
                view.reveal_pane(workspace, pane).unwrap();
            }
            ViewCommand::SelectTab { tab } => view.select_tab(workspace, tab).unwrap(),
            ViewCommand::SetProjectExpanded { project, expanded } => {
                view.set_expanded(workspace, project, expanded).unwrap();
            }
            ViewCommand::OpenPanel { panel, place } => view.open_panel(workspace, panel, place),
            ViewCommand::ClosePanel { panel } => view.close_panel(workspace, &panel),
            ViewCommand::ResizePanels { areas } => view.resize_panels(workspace, &areas),
            ViewCommand::UsePanelsEverywhere => view.use_panels_everywhere(workspace),
            ViewCommand::BringBackPanels => view.bring_back_panels(workspace),
            ViewCommand::SetSidebar { side, open, width } => {
                if let Some(width) = width {
                    view.set_sidebar_width(side, width);
                }
                if let Some(open) = open {
                    view.set_sidebar_open(workspace, side, open);
                }
            }
            other => panic!("{other:?} is not of the sidebars"),
        }
        if view != *self.app.view {
            let workspace = Arc::clone(&self.app.workspace);
            self.app.on_engine_event(Event::Model { workspace, view: Arc::new(view) });
        }
    }

    /// Draws the sidebars, a list over them and a panel that is dragged.
    fn draw(&mut self) {
        let app = &mut self.app;
        let layout = ScreenLayout::compute(self.screen, app.panels(), app.waiting());
        app.free_unseen_keys(&layout);
        let (mut buf, mut hits) = (Buffer::empty(self.screen), HitMap::default());
        let mut tools = std::mem::take(&mut app.tools);
        let ctx = app.view_context();
        views::panels::render(&layout, &mut tools, &mut buf, &ctx, &mut hits);
        if let Some(Drag::Panel { panel, moved: true, .. }) = &app.drag {
            views::panels::drag::render(panel, app.pointer_at, &layout, &mut buf, &ctx, &hits);
        }
        views::toast::render(&app.toasts, self.screen, &mut buf, &ctx, &mut hits);
        if let Some(picker) = &app.picker {
            views::picker::render(picker, self.screen, &mut buf, &ctx, &mut hits);
        }
        if let Some(dialog) = &app.dialog {
            views::dialog::render(dialog, self.screen, &mut buf, &ctx, &mut hits);
        }
        if let Some(dialog) = &app.connect {
            views::connect::render(dialog, &app.devices, self.screen, &mut buf, &ctx, &mut hits);
        }
        app.tools = tools;
        (app.layout, app.hits, app.screen) = (layout, hits, self.screen);
        app.refresh_hover();
        self.drawn = buf;
    }

    pub fn press(&mut self, key: KeyCode, modifiers: KeyModifiers) {
        self.app.on_key(KeyEvent::new(key, modifiers));
        self.settle();
    }

    pub fn key(&mut self, key: KeyCode) {
        self.press(key, KeyModifiers::NONE);
    }

    pub fn mouse(&mut self, kind: Mouse, column: u16, row: u16) {
        let modifiers = KeyModifiers::NONE;
        self.app.on_mouse(MouseEvent { kind, column, row, modifiers });
        self.settle();
    }

    pub fn place_of(&self, hit: Hit) -> Rect {
        self.app.hits.area_of(hit).unwrap_or_else(|| panic!("{hit:?} does not show"))
    }

    /// What is drawn where `hit` is.
    pub fn text_of(&self, hit: Hit) -> String {
        self.place_of(hit).positions().map(|at| self.drawn[at].symbol()).collect()
    }

    pub fn click(&mut self, hit: Hit) {
        let at = self.place_of(hit);
        self.mouse(Mouse::Down(MouseButton::Left), at.x + 1, at.y);
        self.mouse(Mouse::Up(MouseButton::Left), at.x + 1, at.y);
    }

    /// Holds `hit` over a place.
    pub fn drag(&mut self, hit: Hit, (column, row): (u16, u16)) {
        let at = self.place_of(hit);
        self.mouse(Mouse::Down(MouseButton::Left), at.x + 1, at.y);
        self.mouse(Mouse::Drag(MouseButton::Left), column, row);
    }

    /// The tabs of each area of a sidebar, from top to bottom.
    pub fn tabs(&self, side: SidebarSide) -> Vec<Vec<Panel>> {
        let seen = self.app.panels();
        seen.areas(side).map(|area| area.tabs.into_iter().cloned().collect()).collect()
    }

    /// The panels that show in a sidebar, from top to bottom.
    pub fn panels(&self, side: SidebarSide) -> Vec<Panel> {
        let seen = self.app.panels();
        seen.areas(side).map(|area| area.shown.clone()).collect()
    }

    pub fn is_open(&self, side: SidebarSide) -> bool {
        self.app.panels().is_open(side)
    }

    /// The area `panel` was last drawn in.
    pub fn area_of(&self, panel: &Panel) -> AreaId {
        let area = self.app.layout.areas().find(|area| area.panel == *panel);
        area.unwrap_or_else(|| panic!("{panel:?} does not show")).id
    }

    /// The right line of a frame, without its corners: its symbols, and its
    /// colours, each once.
    pub fn right_line(&self, frame: Rect) -> (String, HashSet<Color>) {
        let cells = (frame.y + 1..frame.bottom() - 1).map(|y| &self.drawn[(frame.right() - 1, y)]);
        (
            cells.clone().map(ratatui::buffer::Cell::symbol).collect(),
            cells.map(|cell| cell.fg).collect(),
        )
    }

    /// Whether the frame of `panel` is lit whole.
    pub fn is_lit(&self, panel: &Panel) -> bool {
        let area = self.app.layout.areas().find(|area| area.panel == *panel).unwrap();
        let lit = self.app.view_context().theme.border_active.fg;
        self.right_line(area.card).1 == lit.into_iter().collect()
    }

    pub fn name_of(&self, panel: &Panel) -> Hit {
        self.app.tab_of(panel).unwrap_or_else(|| panic!("{panel:?} is not there"))
    }

    /// Lets go of what is dragged.
    pub fn drop_at(&mut self, (column, row): (u16, u16)) {
        self.mouse(Mouse::Up(MouseButton::Left), column, row);
    }

    /// The panel whose row is lit in the list of them.
    pub fn lit(&self) -> Option<Panel> {
        let picker = self.app.picker.as_ref().expect("no list is open");
        picker.panel_at(picker.lit(self.app.pointer_hover()), &self.app.view_context())
    }

    /// Goes to `panel` in that list.
    pub fn light(&mut self, panel: &Panel) {
        for step in [KeyCode::Down, KeyCode::Up] {
            for _ in 0..20 {
                if self.lit().as_ref() == Some(panel) {
                    return;
                }
                self.key(step);
            }
        }
        panic!("{panel:?} is not in the list");
    }
}

/// A plugin that runs and has a panel.
pub(super) fn plugin(id: &str) -> Plugin {
    let panel = PluginViewInfo { id: "panel".into(), title: id.into(), place: PluginPlace::Panel };
    Plugin {
        id: PluginId(id.into()),
        about: PluginAbout { name: id.into(), ..PluginAbout::default() },
        source: PluginSource::Folder("/plugin".into()),
        update: None,
        access: PluginAccess::default(),
        full_access: false,
        enabled: true,
        state: PluginState::Running,
        commands: Vec::new(),
        settings: Vec::new(),
        views: vec![panel],
        marks: Vec::new(),
    }
}

/// Its panel.
pub(super) fn panel_of(id: &str) -> Panel {
    Panel::Plugin(PluginView { plugin: PluginId(id.into()), view: "panel".into() })
}
