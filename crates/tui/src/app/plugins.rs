//! What plugins add to the interface: their commands, in menus, in a list
//! and on the keys the user gave them. floon runs them; nothing here waits
//! for a plugin.

use std::{path::Path, sync::Arc, time::Duration};

use crossterm::event::KeyEvent;
use model::PaneId;
use protocol::{Command, PluginId, PluginMenu, PluginRequest, PluginTarget, Plugins, RequestId};

use super::{
    App,
    plugin_ui::{PluginRun, RunFrom},
};
use crate::{
    actions::{Action, MenuEntry},
    views::{
        picker::Picker,
        toast::{Toast, ToastKind},
    },
};

/// How long what a plugin says shows: it may come as a surprise.
pub(super) const SAID_FOR: Duration = Duration::from_secs(6);

/// The plugins' commands a menu has room for; the list has all.
pub(super) const IN_MENU: usize = 6;

impl App {
    pub(super) fn on_plugins(&mut self, plugins: Arc<Plugins>) {
        let before = std::mem::replace(&mut self.plugins, plugins);
        if let Some(dialog) = &mut self.plugins_dialog
            && let Some(request) = dialog.follow(&self.plugins, &before)
        {
            self.ask_plugins(request);
        }
        // The list of commands may have shrunk.
        let (total, rows) = self.picker_size();
        if let Some(picker) = &mut self.picker {
            picker.clamp(total, rows);
        }
        self.follow_plugin_views();
    }

    pub(super) fn plugin_name(&self, plugin: &PluginId) -> String {
        let known = self.plugins.plugins.iter().find(|known| known.id == *plugin);
        known.map_or_else(|| plugin.to_string(), |known| known.about.name.clone())
    }

    /// The plugins' entries of a menu, to put below floon's own.
    pub(super) fn plugin_entries(&self, menu: PluginMenu, at: &PluginTarget) -> Vec<MenuEntry> {
        let commands = self.plugins.commands();
        let of_menu = commands.filter(|(_, command)| command.menus.contains(&menu));
        let mut entries = Vec::new();
        for (index, (plugin, command)) in of_menu.enumerate() {
            if index == IN_MENU {
                let list = Action::ListPluginCommands(at.clone());
                entries.push(MenuEntry::new("More commands…", list));
                break;
            }
            let run = Action::RunPlugin {
                plugin: plugin.id.clone(),
                command: command.id.clone(),
                at: at.clone(),
            };
            let mut entry = MenuEntry::new(&command.title, run);
            entry.divided = index == 0;
            let key = self.plugin_keys.label_of(&plugin.id, &command.id);
            entry.shortcut = key.map(|key| key.to_owned().into());
            entries.push(entry);
        }
        entries
    }

    /// Those of a terminal's menu; none for one of someone else's.
    pub(super) fn pane_plugin_entries(&self, pane: PaneId) -> Vec<MenuEntry> {
        let Some((project, _, _)) = self.workspace.find_pane(pane) else { return Vec::new() };
        let at = PluginTarget { project: Some(project.id), pane: Some(pane), file: None };
        self.plugin_entries(PluginMenu::Terminal, &at)
    }

    /// Those of a file's or folder's menu.
    pub(super) fn file_plugin_entries(&self, file: &Path) -> Vec<MenuEntry> {
        let project = self.snapshot().active_project().map(|project| project.id);
        let at = PluginTarget { project, pane: None, file: Some(file.to_owned()) };
        self.plugin_entries(PluginMenu::File, &at)
    }

    /// What a command is for that was not chosen from a menu: where the
    /// user is.
    fn here(&self) -> PluginTarget {
        let state = self.snapshot();
        PluginTarget {
            project: state.active_project().map(|project| project.id),
            pane: state.focused_pane(),
            file: None,
        }
    }

    /// Opens the list of the plugins' commands, to run one for `at`.
    pub(super) fn list_plugin_commands(&mut self, at: PluginTarget) {
        self.picker = Some(Picker::plugin_commands(at, &self.view_context()));
    }

    /// Runs the plugin's command `key` was given to, or opens the list of
    /// them; whether it was for either. Else it goes to the terminal.
    pub(super) fn on_plugin_key(&mut self, key: &KeyEvent) -> bool {
        if self.plugins.plugins.is_empty() {
            return false;
        }
        if self.commands_key.is_some_and(|binding| binding.matches(key)) {
            self.list_plugin_commands(self.here());
            return true;
        }
        let chosen = self
            .plugins
            .commands()
            .find(|(plugin, command)| self.plugin_keys.matches(key, &plugin.id, &command.id))
            .map(|(plugin, command)| (plugin.id.clone(), command.id.clone()));
        let Some((plugin, command)) = chosen else { return false };
        self.run_plugin(plugin, command, self.here());
        true
    }

    pub(super) fn run_plugin(&mut self, plugin: PluginId, command: String, at: PluginTarget) {
        let name = self.plugin_name(&plugin);
        let run = PluginRequest::Run { plugin, command, at };
        let request = self.engine.send(Command::Plugin(run));
        self.plugin_runs.insert(request, PluginRun { name, from: RunFrom::Command });
    }

    /// Says what came of a plugin's command, or of what was chosen in a
    /// view; whether `request` was one.
    pub(super) fn on_plugin_ran(
        &mut self,
        request: RequestId,
        said: Option<&str>,
        kind: ToastKind,
    ) -> bool {
        let Some(PluginRun { name, from }) = self.plugin_runs.remove(&request) else {
            return false;
        };
        match from {
            RunFrom::Command => {}
            RunFrom::Choice(view) => self.tools.plugins.acted(&view),
            RunFrom::Field(view) => {
                if let Some(viewer) = self.tools.plugins.of(&view) {
                    viewer.answered();
                }
                // The user typed on meanwhile.
                self.search_in_plugin(view);
            }
        }
        if let Some(said) = said {
            self.toasts.push(Toast::new(format!("{name}: {said}"), kind).lasting(SAID_FOR));
        }
        true
    }
}
