//! An app without a terminal and a floon of its own: a test presses its keys
//! and buttons, and what it asks for the sidebars is done as the service
//! does it.

use std::sync::{Arc, Mutex};

use client::{Connection, ScreenSource, Transport};
use config::Config;
use crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind as Mouse,
};
use model::{PaneId, PanelKind, PanelTab, PluginView, View, Workspace};
use protocol::{
    Answer, Command, DiskRequest, Event, Plugin, PluginAbout, PluginAccess, PluginId, PluginPlace,
    PluginSource, PluginState, PluginViewInfo, Plugins, RequestId, ViewCommand,
};
use ratatui::{buffer::Buffer, layout::Rect};

use super::{App, Drag, Options};
use crate::{
    geometry::ScreenLayout,
    hit::{Hit, HitMap},
    theme::Theme,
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
    /// With a panel of each of `plugins`, which have no tab.
    pub fn new((width, height): (u16, u16), plugins: &[&str]) -> Self {
        let asked = Asked::default();
        let screens: Arc<dyn ScreenSource> = Arc::new(NoScreens);
        let options =
            Options { config: Config::default(), config_path: "/none".into(), notice: None };
        let images = ratatui_image::picker::Picker::halfblocks();
        let app = App::new(
            Connection::new(asked.clone()),
            (Arc::clone(&screens), screens),
            options,
            (&Theme::default(), images),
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
        self.done.push(command.clone());
        match command {
            ViewCommand::UsePlugin { used } => view.use_plugin(used),
            ViewCommand::SelectProject { project } => {
                view.select_project(&self.app.workspace, project).unwrap();
            }
            ViewCommand::RevealPane { pane } => {
                view.reveal_pane(&self.app.workspace, pane).unwrap();
            }
            command => view.change_sidebars(&self.app.workspace, |view| match command {
                ViewCommand::ShowPanelTab { tab } => view.show_tab(tab),
                ViewCommand::HidePanelTab { tab } => view.hide_tab(&tab),
                ViewCommand::MovePanelTab { tab, panel, before } => {
                    view.move_tab(&tab, panel, before.as_ref());
                }
                ViewCommand::UpdatePanel { kind, visible, size } => {
                    view.update_panel(kind, visible, size);
                }
                other => panic!("{other:?} is not of the sidebars"),
            }),
        }
        if view != *self.app.view {
            let workspace = Arc::clone(&self.app.workspace);
            self.app.on_engine_event(Event::Model { workspace, view: Arc::new(view) });
        }
    }

    /// Draws the sidebars, a list over them and a tab that is dragged.
    fn draw(&mut self) {
        let app = &mut self.app;
        let layout = ScreenLayout::compute(self.screen, &app.workspace, &app.view);
        app.free_unseen_keys(&layout);
        let (mut buf, mut hits) = (Buffer::empty(self.screen), HitMap::default());
        let (mut tools, mut projects) = (std::mem::take(&mut app.tools), app.project_list);
        let ctx = app.view_context();
        views::panels::render(&layout, &mut projects, &mut tools, &mut buf, &ctx, &mut hits);
        if let Some(Drag::PanelTab { tab, moved: true, .. }) = &app.drag {
            views::tab_drag::render(tab, app.pointer_at, &layout, &mut buf, &ctx, &hits);
        }
        if let Some(picker) = &app.picker {
            views::picker::render(picker, self.screen, &mut buf, &ctx, &mut hits);
        }
        if let Some(dialog) = &app.dialog {
            views::dialog::render(dialog, self.screen, &mut buf, &ctx, &mut hits);
        }
        if let Some(dialog) = &app.connect {
            views::connect::render(dialog, &app.devices, self.screen, &mut buf, &ctx, &mut hits);
        }
        (app.tools, app.project_list) = (tools, projects);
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

    /// Holds the tab `hit` over a place.
    pub fn drag(&mut self, hit: Hit, (column, row): (u16, u16)) {
        let at = self.place_of(hit);
        self.mouse(Mouse::Down(MouseButton::Left), at.x + 1, at.y);
        self.mouse(Mouse::Drag(MouseButton::Left), column, row);
    }

    pub fn tabs(&self, panel: PanelKind) -> Vec<PanelTab> {
        self.app.view.sidebars().tabs_in(panel).to_vec()
    }

    pub fn shown(&self, panel: PanelKind) -> Option<PanelTab> {
        self.app.view.sidebars().shown_in(panel).cloned()
    }

    /// The tab whose row is lit in the list of tabs.
    pub fn lit(&self) -> Option<PanelTab> {
        let picker = self.app.picker.as_ref().expect("no list is open");
        picker.panel_at(picker.lit(self.app.pointer_hover()), &self.app.view_context())
    }

    /// Goes down in that list to `tab`.
    pub fn light(&mut self, tab: &PanelTab) {
        for _ in 0..20 {
            if self.lit().as_ref() == Some(tab) {
                return;
            }
            self.key(KeyCode::Down);
        }
        panic!("{tab:?} is not in the list");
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

/// The tab of its panel.
pub(super) fn tab_of(id: &str) -> PanelTab {
    PanelTab::Plugin(PluginView { plugin: PluginId(id.into()), view: "panel".into() })
}
