//! What plugins show in this window: their panel and their tabs, and the
//! questions they ask.

use std::{collections::BTreeMap, sync::Arc, time::Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use model::{PanelKind, PanelTab, PluginView, ProjectId, TabId};
use protocol::{
    Command, PluginContent, PluginId, PluginMarkAt, PluginPlace, PluginRequest, PluginTone,
    PluginViewIn, ViewCommand,
};
use ratatui::layout::Position;

use super::{App, Drag};
use crate::{
    actions::{Action, MenuEntry},
    desktop,
    hit::{Hit, PluginHit, PluginSpot, QuestionHit},
    views::{
        menu::Menu,
        panel_list,
        picker::{Choice, Picker},
        plugin_view::{PluginOutcome, PluginViewer},
        question_dialog::{QuestionDialog, QuestionOutcome},
        tab_drag::{self, Landing},
        toast::{Toast, ToastKind},
        tools,
    },
};

/// Something a plugin was asked to do that is not done yet.
#[derive(Debug)]
pub(super) struct PluginRun {
    /// The plugin's name.
    pub name: String,
    pub from: RunFrom,
}

/// Where that was chosen.
#[derive(Debug)]
pub(super) enum RunFrom {
    /// It is a command.
    Command,
    /// Something in this view.
    Choice(PluginViewIn),
    /// The user typed into the field of this view.
    Field(PluginViewIn),
}

/// What the user does with a row of the list of panels.
#[derive(Debug, Clone, Copy)]
pub(super) enum PanelChange {
    /// Shows or hides its tab.
    Keep,
    Side(PanelKind),
    /// To the other sidebar.
    Other,
    /// Up or down in its sidebar.
    Order(isize),
}

impl App {
    /// The tab shown, if it is a plugin's.
    pub(super) fn shown_page_tab(&self) -> Option<TabId> {
        self.snapshot().active_tab().filter(|tab| tab.page().is_some()).map(|tab| tab.id)
    }

    /// Whether a sidebar shows something: it has tabs and is not hidden.
    pub(super) fn shows_panel(&self, panel: PanelKind) -> bool {
        self.view.panel(panel).is_some_and(|panel| panel.visible)
            && self.view.shown_in(panel).is_some()
    }

    /// The tab that shows in a sidebar, unless that is hidden.
    pub(super) fn visible_tab(&self, panel: PanelKind) -> Option<PanelTab> {
        tools::shown_tab(&self.view, &self.plugins, panel).filter(|_| self.shows_panel(panel))
    }

    /// Whether a sidebar shows `tab`.
    pub(super) fn shows_tab(&self, tab: &PanelTab) -> bool {
        PanelKind::ALL.into_iter().any(|panel| self.visible_tab(panel).as_ref() == Some(tab))
    }

    /// Has floon tell what the plugins' views that show now say.
    pub(super) fn follow_plugin_views(&mut self) {
        let project = self.snapshot().active_project().map(|project| project.id);
        let of = |view: PluginView| Some(PluginViewIn { view, project: project?, apart: None });
        let panels =
            PanelKind::ALL.into_iter().filter_map(|panel| match self.visible_tab(panel)? {
                PanelTab::Plugin(view) => Some((PluginSpot::Panel(panel), view)),
                _ => None,
            });
        let page = self.snapshot().active_tab().and_then(|tab| Some(tab.page()?.view.clone()));
        let shown = panels.chain(page.map(|view| (PluginSpot::Page, view)));
        let shown: BTreeMap<_, _> =
            shown.filter_map(|(spot, view)| Some((spot, of(view)?))).collect();
        self.tools.plugins.focused.take_if(|panel| !shown.contains_key(&PluginSpot::Panel(*panel)));
        if let Some(views) = self.tools.plugins.follow(shown) {
            self.engine.tell(Command::WatchPlugins { views });
        }
    }

    /// `view` shows `content` now; whether to draw.
    pub(super) fn on_plugin_view(
        &mut self,
        view: &PluginViewIn,
        content: Arc<PluginContent>,
    ) -> bool {
        self.tools.plugins.show(view, content)
    }

    pub(super) fn on_plugin_notice(&mut self, plugin: &PluginId, message: &str, tone: PluginTone) {
        let name = self.plugin_name(plugin);
        let kind = if tone == PluginTone::Bad { ToastKind::Error } else { ToastKind::Info };
        self.toasts
            .push(Toast::new(format!("{name}: {message}"), kind).lasting(super::plugins::SAID_FOR));
    }

    /// Shows a plugin's view: its panel, or its tab in `project`.
    pub(super) fn open_plugin_view(&mut self, view: PluginView, project: Option<ProjectId>) {
        let place = self.plugins.view(&view).map(|(_, info)| info.place);
        match (place, project) {
            (Some(PluginPlace::Panel), _) => {
                let tab = PanelTab::Plugin(view);
                self.tools.focus_plugin(self.view.opens_in(&tab));
                self.engine.send(ViewCommand::ShowPanelTab { tab }.into());
            }
            (Some(PluginPlace::Tab), Some(project)) => {
                self.engine.send(Command::OpenPage { project, view });
            }
            (Some(PluginPlace::Tab), None) => {
                self.toast("Open a project first".to_owned(), ToastKind::Info);
            }
            (None, _) => {}
        }
    }

    /// Goes to what a mark is about and shows the panel that says more;
    /// whether it has one.
    pub(super) fn open_mark(&mut self, mark: usize) -> bool {
        let Some((plugin, mark)) = self.plugins.every_mark().nth(mark) else { return false };
        let view = mark
            .panel
            .clone()
            .map(|view| PluginView { plugin: plugin.id.clone(), view })
            .filter(|view| self.plugins.view(view).is_some());
        // The panel shows the project the user is in.
        let go = match mark.at {
            Some(PluginMarkAt::Project(project))
                if !self.view.is_active_project(&self.workspace, project) =>
            {
                Some(ViewCommand::SelectProject { project })
            }
            Some(PluginMarkAt::Tab(tab)) => Some(ViewCommand::SelectTab { tab }),
            Some(PluginMarkAt::Pane(pane)) => Some(ViewCommand::FocusPane { pane }),
            Some(PluginMarkAt::Project(_) | PluginMarkAt::Commit(_)) | None => None,
        };
        if let Some(go) = go {
            self.engine.send(go.into());
        }
        let Some(view) = view else { return false };
        self.open_plugin_view(view, None);
        true
    }

    /// What a mark says, for the pointer on it.
    pub(super) fn mark_hint(&self, mark: usize) -> Option<String> {
        let (plugin, mark) = self.plugins.every_mark().nth(mark)?;
        Some(format!("{} · {}", mark.text, plugin.about.name))
    }

    /// Whether a sign in view may be of something under way.
    pub(super) fn mark_spins(&self) -> bool {
        self.plugins.every_mark().filter(|(_, mark)| mark.tone == PluginTone::Busy).any(
            |(_, mark)| match &mark.at {
                Some(PluginMarkAt::Commit(_)) => {
                    self.shows_tab(&PanelTab::Git) || self.commits.is_some()
                }
                Some(_) => mark.sign && self.shows_tab(&PanelTab::Projects),
                None => mark.sign,
            },
        )
    }

    /// Opens an address a plugin takes the user to in their browser.
    pub(super) fn open_address(&mut self, address: &str) {
        if desktop::open_with_system(address).is_err() {
            self.toast(format!("Open {address} in your browser"), ToastKind::Info);
        }
    }

    /// A press on the tab at `index` of a sidebar: shows it, and holds it to
    /// be dragged elsewhere.
    pub(super) fn press_tool_tab(&mut self, panel: PanelKind, index: usize) {
        let tab = tools::tabs(&self.view, &self.plugins, panel).into_iter().nth(index);
        let Some(tab) = tab else { return };
        self.drag = Some(Drag::PanelTab { tab: tab.clone(), from: self.pointer_at, moved: false });
        match tab {
            PanelTab::Plugin(view) => self.open_plugin_view(view, None),
            own => {
                self.tools.focus(own.tool());
                self.engine.send(ViewCommand::ShowPanelTab { tab: own }.into());
            }
        }
    }

    /// Lets go of a tab dragged to where the pointer is.
    pub(super) fn drop_tool_tab(&mut self, tab: PanelTab) {
        let shown = (&*self.view, &*self.plugins);
        let drop = tab_drag::drop_at(self.pointer_at, &tab, &self.layout, &self.hits, shown);
        if let Some(Landing { panel, index, .. }) = drop {
            self.arrange_tab(ViewCommand::MovePanelTab { tab, panel, index });
        }
    }

    /// Moves a tab, or gives it one or takes it.
    pub(super) fn arrange_tab(&mut self, command: ViewCommand) {
        match &command {
            ViewCommand::MovePanelTab { tab, panel, .. } => {
                self.move_focus(tab, *panel);
                self.make_room(tab, *panel);
            }
            ViewCommand::KeepPanelTab { tab, kept: true } => {
                self.make_room(tab, self.view.opens_in(tab));
            }
            _ => {}
        }
        self.engine.send(command.into());
    }

    /// Widens a sidebar a little where `tab` has no room beside the others.
    fn make_room(&mut self, tab: &PanelTab, panel: PanelKind) {
        let needed = tools::width_with(&self.view, &self.plugins, panel, tab);
        let size = needed.min(self.screen.width / 3);
        if self.view.panel(panel).is_some_and(|panel| panel.size < size) {
            let widen = ViewCommand::UpdatePanel { kind: panel, visible: None, size: Some(size) };
            self.engine.send(widen.into());
        }
    }

    /// The keys of a plugin's panel go with it to another sidebar.
    fn move_focus(&mut self, tab: &PanelTab, to: PanelKind) {
        let from = self.view.sidebar_of(tab);
        if from.is_some() && self.tools.plugins.focused == from {
            self.tools.focus_plugin(to);
        }
    }

    /// The menu of the tab at `index` of a sidebar: where it goes, and
    /// whether it stays.
    pub(super) fn tool_tab_menu(&self, panel: PanelKind, index: usize) -> Vec<MenuEntry> {
        let ctx = self.view_context();
        let Some(tab) = tools::tabs(&self.view, &self.plugins, panel).into_iter().nth(index) else {
            return Vec::new();
        };
        let entry =
            |label, command: ViewCommand| MenuEntry::new(label, Action::ArrangeTab(command));
        let other = match panel {
            PanelKind::Left => "Move to the right sidebar",
            PanelKind::Right => "Move to the left sidebar",
        };
        let moves = [
            ("Move left", panel_list::reorder(&tab, -1, &ctx)),
            ("Move right", panel_list::reorder(&tab, 1, &ctx)),
            (other, panel_list::to_side(&tab, panel.other(), &ctx)),
        ];
        let moves = moves.into_iter().filter_map(|(label, command)| Some(entry(label, command?)));
        let kept = self.view.keeps(&tab);
        let keep = |kept| ViewCommand::KeepPanelTab { tab: tab.clone(), kept };
        let keeps = (!kept).then(|| entry("Keep this tab", keep(true)));
        // The projects stay.
        let hides = (tab != PanelTab::Projects).then(|| entry("Hide this tab", keep(false)));
        let arrange = MenuEntry::new("Arrange your tabs…", Action::ListPanels(panel));
        moves.chain(keeps).chain(hides).chain([arrange]).collect()
    }

    /// Lists what the sidebars can show, below the tabs of `panel`.
    pub(super) fn list_panels(&mut self, panel: PanelKind) {
        // As far left as it takes to end with the panel.
        let below = self.below(Hit::Panels(panel), 0);
        let mut picker = Picker::panels(below, &self.view_context());
        // The one the user sees is the first to be changed.
        if let Choice::Panels(choice) = &mut picker.of {
            choice.moved = self.visible_tab(panel);
        }
        self.picker = Some(picker);
        self.follow_moved_panel();
    }

    /// Changes the tab of the row at `index` of that list.
    pub(super) fn change_panel(&mut self, index: usize, change: PanelChange) {
        let ctx = self.view_context();
        let Some(tab) = self.picker.as_ref().and_then(|picker| picker.panel_at(index, &ctx)) else {
            return;
        };
        let command = match change {
            PanelChange::Keep if tab == PanelTab::Projects => None,
            PanelChange::Keep => {
                let kept = !self.view.keeps(&tab);
                Some(ViewCommand::KeepPanelTab { tab: tab.clone(), kept })
            }
            PanelChange::Side(panel) => panel_list::to_side(&tab, panel, &ctx),
            PanelChange::Other => {
                let panel = self.view.opens_in(&tab).other();
                panel_list::to_side(&tab, panel, &ctx)
            }
            PanelChange::Order(delta) => panel_list::reorder(&tab, delta, &ctx),
        };
        let Some(command) = command else { return };
        if let Some(Picker { of: Choice::Panels(choice), .. }) = &mut self.picker {
            choice.moved = Some(tab);
        }
        self.arrange_tab(command);
    }

    /// Lights what was changed in the list of panels where it is now.
    pub(super) fn follow_moved_panel(&mut self) {
        let Some(picker) = &self.picker else { return };
        if !matches!(picker.of, Choice::Panels(_)) {
            return;
        }
        let ctx = self.view_context();
        let count = picker.entries(&ctx).len();
        let tabs: Vec<_> = (0..count).map(|index| picker.panel_at(index, &ctx)).collect();
        let screen = self.screen;
        if let Some(picker) = &mut self.picker {
            picker.grow(count);
            let rows = picker.rows(screen);
            if picker.follow_moved(&tabs, rows) {
                self.keys_lead = true;
            }
        }
    }

    /// Keys for the plugin's panel while it has them; Esc gives them back,
    /// as do those it has no use for.
    pub(super) fn on_plugin_panel_key(&mut self, panel: PanelKind, key: KeyEvent) -> bool {
        if self.on_plugin_view_key(PluginSpot::Panel(panel), key) {
            return true;
        }
        self.tools.focus(None);
        key.code == KeyCode::Esc
    }

    /// Keys for the plugin's view that has them; whether it took the key.
    pub(super) fn on_plugin_view_key(&mut self, spot: PluginSpot, key: KeyEvent) -> bool {
        let plain = key.modifiers.difference(KeyModifiers::SHIFT).is_empty();
        let Some(viewer) = self.tools.plugins.viewer(spot).filter(|_| plain) else {
            return false;
        };
        let outcome = viewer.key(key);
        if outcome == PluginOutcome::Leave {
            return false;
        }
        self.on_plugin_outcome(spot, outcome, None);
        true
    }

    /// Gives the keys to the plugin's view at `spot`.
    pub(super) fn focus_plugin_at(&mut self, spot: PluginSpot) {
        match spot {
            PluginSpot::Panel(panel) => self.tools.focus_plugin(panel),
            PluginSpot::Page => self.tools.focus(None),
        }
    }

    /// A press in a plugin's view.
    pub(super) fn on_plugin_view_press(&mut self, spot: PluginSpot, hit: PluginHit, at: Position) {
        if let PluginSpot::Panel(panel) = spot {
            self.tools.focus_plugin(panel);
        }
        let Some(viewer) = self.tools.plugins.viewer(spot) else { return };
        match hit {
            PluginHit::Area => {}
            PluginHit::Point(block, point) => {
                if let Some(action) = viewer.point_action(block, point).map(ToOwned::to_owned) {
                    self.on_plugin_outcome(spot, PluginOutcome::Act(action), Some(at));
                }
            }
            PluginHit::Scrollbar => {
                let (list, total) = viewer.list();
                if let Some(grab) = list.grab(at.y, total) {
                    self.drag = Some(Drag::PluginScrollbar { spot, grab });
                }
            }
            PluginHit::Stop(stop) => {
                let outcome = viewer.choose(stop);
                self.on_plugin_outcome(spot, outcome, Some(at));
            }
            PluginHit::More(stop) => {
                self.on_plugin_outcome(spot, PluginOutcome::Menu(stop), Some(at));
            }
        }
    }

    fn on_plugin_outcome(
        &mut self,
        spot: PluginSpot,
        outcome: PluginOutcome,
        at: Option<Position>,
    ) {
        let Some(view) = self.tools.plugins.at(spot).cloned() else { return };
        match outcome {
            PluginOutcome::None | PluginOutcome::Leave => {}
            PluginOutcome::Act(action) => self.act_in_plugin(view, action),
            PluginOutcome::Search => self.search_in_plugin(view),
            PluginOutcome::Menu(stop) => {
                let entries = self.plugin_row_menu(spot, stop);
                let chosen = self.tools.plugins.shown(spot).and_then(|viewer| viewer.chosen(stop));
                // By the row where there is no pointer to open it at.
                // One just come to is not drawn yet.
                let area = |hit| self.hits.area_of(Hit::Plugin(spot, hit));
                let row = area(PluginHit::Stop(stop)).or_else(|| area(PluginHit::Area));
                let row = row.map(|row| Position::new(row.x + row.width / 2, row.y + 1));
                // That of a choice hangs below it, wherever it was clicked.
                let below = chosen.and_then(|_| area(PluginHit::Stop(stop)));
                let at = below.map(|area| Position::new(area.x, area.y + 1)).or(at).or(row);
                if let Some(at) = at.filter(|_| !entries.is_empty()) {
                    let mut menu = Menu::new(at, entries);
                    menu.selected = Some(chosen.unwrap_or(0));
                    self.menu = Some(menu);
                }
            }
        }
    }

    /// What a row can do besides being chosen.
    pub(super) fn plugin_row_menu(&mut self, spot: PluginSpot, stop: usize) -> Vec<MenuEntry> {
        let Some(at) = self.tools.plugins.at(spot).cloned() else { return Vec::new() };
        let Some(viewer) = self.tools.plugins.viewer(spot) else { return Vec::new() };
        let chosen = viewer.chosen(stop);
        let entry = |(index, more): (usize, &protocol::PluginAction)| {
            let act = Action::ActInPlugin { at: at.clone(), action: more.action.clone() };
            let entry = MenuEntry::new(&more.title, act);
            if chosen == Some(index) { entry.shortcut("✓") } else { entry }
        };
        viewer.menu(stop).iter().enumerate().map(entry).collect()
    }

    /// Asks a plugin for what the field in its view says, unless it is still
    /// at what it was asked for before: then once it is done.
    pub(super) fn search_in_plugin(&mut self, at: PluginViewIn) {
        let Some((action, text)) = self.tools.plugins.of(&at).and_then(PluginViewer::ask) else {
            return;
        };
        let name = self.plugin_name(&at.view.plugin);
        let act = PluginRequest::Act { at: at.clone(), action, text: Some(text) };
        let request = self.engine.send(Command::Plugin(act));
        self.plugin_runs.insert(request, PluginRun { name, from: RunFrom::Field(at) });
    }

    /// Pastes into the field of the plugin's view that has the keys; whether
    /// one has them.
    pub(super) fn paste_into_plugin(&mut self, text: &str) -> bool {
        let page = self.shown_page_tab().is_some() && self.guest.visiting.is_none();
        let spot = match self.tools.plugins.focused {
            Some(panel) => PluginSpot::Panel(panel),
            None if page => PluginSpot::Page,
            None => return false,
        };
        if self.tools.plugins.viewer(spot).is_some_and(|viewer| viewer.paste(text)) {
            self.on_plugin_outcome(spot, PluginOutcome::Search, None);
        }
        true
    }

    /// Has the plugin do what the user chose in one of its views.
    pub(super) fn act_in_plugin(&mut self, at: PluginViewIn, action: String) {
        self.tools.plugins.acts(&at);
        let name = self.plugin_name(&at.view.plugin);
        let act = PluginRequest::Act { at: at.clone(), action, text: None };
        let request = self.engine.send(Command::Plugin(act));
        self.plugin_runs.insert(request, PluginRun { name, from: RunFrom::Choice(at) });
    }

    /// Opens the oldest question that waits, once nothing else has the
    /// keys, and closes one that was answered elsewhere.
    pub(super) fn follow_questions(&mut self) {
        let questions = &self.plugins.questions;
        self.answered.retain(|answered| questions.iter().any(|asks| asks.question == *answered));
        let open = self.question.as_ref().map(QuestionDialog::question);
        if open.is_some_and(|open| questions.iter().all(|asks| asks.question != open)) {
            self.question = None;
        }
        if self.modal() {
            return;
        }
        let next = questions.iter().find(|asks| !self.answered.contains(&asks.question));
        if let Some(asks) = next {
            self.question = Some(QuestionDialog::new(asks.clone()));
            self.popped_up = Some(Instant::now());
        }
    }

    pub(super) fn on_question_key(&mut self, key: KeyEvent) {
        if let Some(question) = &mut self.question {
            let outcome = question.key(key);
            self.on_question_outcome(outcome);
        }
    }

    pub(super) fn on_question_press(&mut self, hit: Option<Hit>) {
        if let Some(question) = &mut self.question
            && let Some(Hit::Question(hit)) = hit
        {
            // As Enter, a click meant for what it popped up over must not
            // answer it.
            let early = self.popped_up.is_some_and(|at| at.elapsed() < super::POP_UP_GRACE);
            if early && matches!(hit, QuestionHit::Confirm | QuestionHit::Cancel) {
                return;
            }
            let outcome = question.click(hit);
            self.on_question_outcome(outcome);
        }
    }

    fn on_question_outcome(&mut self, outcome: QuestionOutcome) {
        let QuestionOutcome::Answer(values) = outcome else { return };
        if let Some(question) = self.question.take().map(|dialog| dialog.question()) {
            self.answered.insert(question);
            self.engine.send(Command::Plugin(PluginRequest::Answer { question, values }));
        }
    }
}
