//! The state of the panels in this interface, whether they show or not, and
//! which of them has the keys.

use model::{Panel, PluginView, ProjectId};
use protocol::{Plugin, PluginState};
use ratatui::layout::Position;

use super::{changes, database, files, inbox, sidebar};
use crate::{panels::Tool, plugin_views::PluginViews, widgets::ListScroll};

/// The state of each tool in this interface.
#[derive(Debug, Default)]
pub struct ToolViews {
    pub projects: sidebar::ProjectList,
    pub files: files::FileBrowser,
    pub changes: changes::ChangesView,
    pub database: database::DatabaseView,
    /// Those of plugins, also the one shown in a tab.
    pub plugins: PluginViews,
    /// Below the panels, the agents waiting for the user.
    pub inbox: inbox::Inbox,
}

impl ToolViews {
    /// Whether a tool has the keys instead of the terminal.
    #[must_use]
    pub fn focused(&self) -> bool {
        self.projects.focused
            || self.files.focused
            || self.changes.focused
            || self.database.focused
            || self.plugins.focused.is_some()
    }

    /// Gives the keys to `tool`, one of floon's own, or back to the terminal.
    pub fn focus(&mut self, tool: Option<Tool>) {
        self.projects.leave();
        self.files.focused = tool == Some(Tool::Files);
        self.changes.focused = tool == Some(Tool::Git);
        self.database.focused = tool == Some(Tool::Database);
        self.plugins.focused = None;
        if !self.changes.focused {
            self.changes.part = changes::Part::List;
        }
        if !self.files.focused {
            self.files.search.active = false;
        }
        if !self.database.focused {
            self.database.filtering = false;
        }
    }

    /// Gives the keys to a plugin's panel.
    pub fn focus_plugin(&mut self, view: PluginView) {
        self.focus(None);
        self.plugins.focused = Some(view);
    }

    /// Gives the keys to the projects, on the row of `project` or else the
    /// active one.
    pub fn focus_projects(&mut self, project: Option<ProjectId>) {
        self.focus(None);
        self.projects.focus(project);
    }

    /// Gives the keys to `panel`.
    pub fn focus_panel(&mut self, panel: &Panel) {
        match panel {
            Panel::Plugin(view) => self.focus_plugin(view.clone()),
            Panel::Projects => self.focus_projects(None),
            own => self.focus(Tool::of(own)),
        }
    }

    /// The panel that has the keys instead of the terminal.
    #[must_use]
    pub fn focused_panel(&self) -> Option<Panel> {
        if self.projects.focused {
            return Some(Panel::Projects);
        }
        let own = [
            (self.files.focused, Tool::Files),
            (self.changes.focused, Tool::Git),
            (self.database.focused, Tool::Database),
        ];
        let own = own.into_iter().find(|(focused, _)| *focused).map(|(_, tool)| tool.panel());
        own.or_else(|| self.plugins.focused.clone().map(Panel::Plugin))
    }

    /// The list `tool` shows, one of floon's own: how it is scrolled, and how
    /// many rows it has.
    pub fn list(&mut self, tool: Tool) -> (&mut ListScroll, usize) {
        match tool {
            Tool::Files => self.files.list(),
            Tool::Git => (&mut self.changes.scroll, self.changes.list.rows.len()),
            Tool::Database => {
                let rows = self.database.len();
                (&mut self.database.scroll, rows)
            }
        }
    }

    /// Where a text cursor shows, while a tool's field has the keys.
    #[must_use]
    pub fn cursor(&self) -> Option<Position> {
        let plugin = self.plugins.focused_spot();
        let database = self.database.cursor.filter(|_| self.database.focused);
        self.files
            .search
            .cursor
            .filter(|_| self.files.focused)
            .or(database)
            .or(plugin.and_then(|spot| self.plugins.cursor(spot)))
            .or(self.changes.text_cursor())
    }
}

/// Why a view of `plugin` has nothing to show, where that is up to how the
/// plugin is.
#[must_use]
pub fn waits(plugin: Option<&Plugin>) -> Option<String> {
    let Some(plugin) = plugin else { return Some("The plugin is not there any more.".into()) };
    let (name, app) = (&plugin.about.name, meta::APP_NAME);
    match &plugin.state {
        PluginState::Off => Some(format!("{name} is turned off.")),
        PluginState::Asks => Some(format!(
            "{name} asks for your permission: run `{app} plugin allow {}`.",
            plugin.id
        )),
        PluginState::Preparing => Some(format!("Getting what {name} needs to run…")),
        PluginState::Ended => Some(format!("{name} ended.")),
        PluginState::Failed { message } => Some(format!("{name} does not run: {message}")),
        PluginState::Waiting | PluginState::Starting | PluginState::Running => None,
    }
}
