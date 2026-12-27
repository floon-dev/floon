//! What plugins show in this window: their panel and their tabs, and the
//! questions they ask.

use std::{sync::Arc, time::Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use model::{PanelKind, PluginView, ProjectId, TabId, Tool, ToolTab};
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
        picker::Picker,
        plugin_view::{PluginOutcome, PluginViewer},
        question_dialog::{QuestionDialog, QuestionOutcome},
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

impl App {
    /// The tab shown, if it is a plugin's.
    pub(super) fn shown_page_tab(&self) -> Option<TabId> {
        self.snapshot().active_tab().filter(|tab| tab.page().is_some()).map(|tab| tab.id)
    }

    /// The tool the panel shows: a plugin's only while there is one.
    pub(super) fn shown_tool(&self) -> Tool {
        crate::views::tools::shown_tool(&self.view, &self.plugins)
    }

    /// Has floon tell what the plugins' views that show now say.
    pub(super) fn follow_plugin_views(&mut self) {
        let project = self.snapshot().active_project().map(|project| project.id);
        let of = |view: PluginView| Some(PluginViewIn { view, project: project?, apart: None });
        let panel = self.view.panel(PanelKind::Tools).is_some_and(|panel| panel.visible)
            && self.shown_tool() == Tool::Plugin;
        let panel = self.view.plugin_panel().filter(|_| panel).cloned().and_then(of);
        let page = self.snapshot().active_tab().and_then(|tab| Some(tab.page()?.view.clone()));
        if panel.is_none() {
            self.tools.plugins.focused = false;
        }
        if let Some(views) = self.tools.plugins.follow(panel, page.and_then(of)) {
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
                let shown = self.view.panel(PanelKind::Tools).is_some_and(|panel| panel.visible);
                if !shown {
                    let kind = PanelKind::Tools;
                    let show = ViewCommand::UpdatePanel { kind, visible: Some(true), size: None };
                    self.engine.send(show.into());
                }
                self.engine.send(ViewCommand::SelectPluginPanel { panel: view }.into());
                self.tools.focus(Some(Tool::Plugin));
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
        let shows = |kind| self.view.panel(kind).is_some_and(|panel| panel.visible);
        self.plugins.every_mark().filter(|(_, mark)| mark.tone == PluginTone::Busy).any(
            |(_, mark)| match &mark.at {
                Some(PluginMarkAt::Commit(_)) => {
                    let git = self.shown_tool() == Tool::Git && shows(PanelKind::Tools);
                    git || self.commits.is_some()
                }
                Some(_) => mark.sign && shows(PanelKind::Projects),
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

    /// A click on the tab at `index` of the tools panel.
    pub(super) fn press_tool_tab(&mut self, index: usize) {
        let mut tabs = tools::tabs(&self.view, &self.plugins).into_iter();
        match tabs.nth(index) {
            Some(ToolTab::Plugin(view)) => self.open_plugin_view(view, None),
            Some(own) => {
                let tool = own.tool();
                self.tools.focus(Some(tool));
                self.engine.send(ViewCommand::SelectTool { tool }.into());
            }
            None => {}
        }
    }

    /// The menu of the tab at `index`: whether it stays.
    pub(super) fn tool_tab_menu(&self, index: usize) -> Vec<MenuEntry> {
        let kept = self.view.tool_tabs();
        let Some(tab) = tools::tabs(&self.view, &self.plugins).into_iter().nth(index) else {
            return Vec::new();
        };
        let is_kept = kept.contains(&tab);
        // The last one stays, and what has a tab as it shows is just left.
        let removes = if is_kept { kept.len() > 1 } else { matches!(tab, ToolTab::Plugin(_)) };
        let entry = |label, kept| {
            let command = ViewCommand::KeepToolTab { tab: tab.clone(), kept };
            MenuEntry::new(label, Action::Command(command.into()))
        };
        let keep = (!is_kept).then(|| entry("Keep this tab", true));
        let remove = removes.then(|| entry("Remove this tab", false));
        let choose = MenuEntry::new("Choose your tabs…", Action::ListPanels);
        keep.into_iter().chain(remove).chain([choose]).collect()
    }

    /// Lists what the tools panel can show, below its tabs.
    pub(super) fn list_panels(&mut self) {
        // As far left as it takes to end with the panel.
        let below = self.below(Hit::Panels, 0);
        self.picker = Some(Picker::panels(below, &self.view_context()));
    }

    /// Gives the panel at `index` of that list a tab, or takes it.
    pub(super) fn toggle_panel(&mut self, index: usize) {
        let Some(picker) = &self.picker else { return };
        let Some(tab) = picker.panel_at(index, &self.view_context()) else { return };
        let kept = !self.view.tool_tabs().contains(&tab);
        self.engine.send(ViewCommand::KeepToolTab { tab, kept }.into());
    }

    /// Keys for the plugin's panel while it has them; Esc gives them back,
    /// as do those it has no use for.
    pub(super) fn on_plugin_panel_key(&mut self, key: KeyEvent) -> bool {
        if self.on_plugin_view_key(PluginSpot::Panel, key) {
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

    /// A press in a plugin's view.
    pub(super) fn on_plugin_view_press(&mut self, spot: PluginSpot, hit: PluginHit, at: Position) {
        if spot == PluginSpot::Panel {
            self.tools.focus(Some(Tool::Plugin));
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
                    self.drag = Some(Drag::PageScrollbar { grab });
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
            true => PluginSpot::Panel,
            false if page => PluginSpot::Page,
            false => return false,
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
