//! What plugins add to the interface: what they do, in one list, and on the
//! keys the user gave them. floon runs them; nothing here waits
//! for a plugin.

use std::{path::Path, sync::Arc, time::Duration};

use crossterm::event::KeyEvent;
use model::{PaneId, PluginUse, ProjectId};
use protocol::{
    Command, PluginId, PluginRan, PluginRequest, PluginTarget, Plugins, RequestId, ViewCommand,
};

use super::{
    App,
    plugin_ui::{PluginRun, RunFrom},
};
use crate::{
    actions::{Action, MenuEntry},
    views::{
        picker::Picker,
        plugin_list,
        plugin_text::Told,
        toast::{Toast, ToastKind},
    },
};

/// How long what a plugin says shows: it may come as a surprise.
pub(super) const SAID_FOR: Duration = Duration::from_secs(6);

impl App {
    pub(super) fn on_plugins(&mut self, plugins: Arc<Plugins>) {
        let before = std::mem::replace(&mut self.plugins, plugins);
        if let Some(dialog) = &mut self.plugins_dialog
            && let Some(request) = dialog.follow(&self.plugins, &before)
        {
            self.ask_plugins(request);
        }
        self.forget_what_is_gone();
        // The list of what they do may have shrunk.
        self.clamp_picker();
        self.follow_plugin_views();
    }

    pub(super) fn plugin_name(&self, plugin: &PluginId) -> String {
        let known = self.plugins.plugins.iter().find(|known| known.id == *plugin);
        known.map_or_else(|| plugin.to_string(), |known| known.about.name.clone())
    }

    /// The plugins' entry of a menu, for [`actions::with_plugins`]: one,
    /// however many there are and whatever they do. None where nothing goes with
    /// `at`.
    fn plugin_entry(&self, at: PluginTarget) -> Option<MenuEntry> {
        if !plugin_list::has_some(&self.plugins, &at) {
            return None;
        }
        Some(MenuEntry::new(plugin_list::NAME, Action::ListPlugins(at)))
    }

    pub(super) fn project_plugin_entry(&self, project: ProjectId) -> Option<MenuEntry> {
        self.plugin_entry(PluginTarget { project: Some(project), ..PluginTarget::default() })
    }

    /// That of a terminal's menu; none for one of someone else's.
    pub(super) fn pane_plugin_entry(&self, pane: PaneId) -> Option<MenuEntry> {
        let (project, _, _) = self.workspace.find_pane(pane)?;
        self.plugin_entry(PluginTarget { project: Some(project.id), pane: Some(pane), file: None })
    }

    /// That of a file's or folder's menu.
    pub(super) fn file_plugin_entry(&self, file: &Path) -> Option<MenuEntry> {
        let project = self.snapshot().active_project().map(|project| project.id);
        self.plugin_entry(PluginTarget { project, pane: None, file: Some(file.to_owned()) })
    }

    /// What a command is for that was not chosen from a menu: where the
    /// user is.
    pub(super) fn here(&self) -> PluginTarget {
        let state = self.snapshot();
        PluginTarget {
            project: state.active_project().map(|project| project.id),
            pane: state.focused_pane(),
            file: None,
        }
    }

    /// Carries out what has to do with plugins and their panels.
    pub(super) fn perform_for_plugins(&mut self, action: Action) {
        match action {
            Action::RunPlugin { plugin, command, at } => self.run_plugin(plugin, command, at),
            Action::OpenPluginView { view, project } => {
                self.remember_use(PluginUse::View(view.clone()));
                self.open_plugin_view(view, project);
            }
            Action::ActInPlugin { at, chosen } => self.act_in_plugin(at, chosen),
            Action::PressPluginKey { spot, index } => self.press_plugin_key(spot, index, None),
            Action::ManagePlugins => self.open_plugins(),
            Action::ListPlugins(at) => self.list_plugins(at),
            _ => {}
        }
    }

    /// Opens the list of what the plugins do, to do it for `at`.
    pub(super) fn list_plugins(&mut self, at: PluginTarget) {
        self.picker = Some(Picker::plugins(at, &self.view_context()));
    }

    /// Remembers what the user chose of a plugin, for the list to offer it
    /// first.
    pub(super) fn remember_use(&mut self, used: PluginUse) {
        if self.view.plugin_uses().first() != Some(&used) {
            self.engine.tell(ViewCommand::UsePlugin { used }.into());
        }
    }

    /// Runs the plugin's command `key` was given to, or opens the list of
    /// them; whether it was for either. Else it goes to the terminal.
    pub(super) fn on_plugin_key(&mut self, key: &KeyEvent) -> bool {
        if self.plugins.plugins.is_empty() {
            return false;
        }
        if self.commands_key.is_some_and(|binding| binding.matches(key)) {
            self.list_plugins(self.here());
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
        self.remember_use(PluginUse::Command { plugin: plugin.clone(), command: command.clone() });
        let name = self.plugin_name(&plugin);
        let run = PluginRequest::Run { plugin, command, at, texts: Vec::new() };
        let request = self.engine.send(Command::Plugin(run));
        self.plugin_runs.insert(request, PluginRun { name, from: RunFrom::Command });
    }

    /// Says what came of a plugin's command, or of what was chosen in a
    /// view; whether `request` was one.
    pub(super) fn on_plugin_ran(
        &mut self,
        request: RequestId,
        ran: Result<&PluginRan, &str>,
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
            RunFrom::Text(view, id) => {
                let told = match ran {
                    Ok(ran) if ran.stale => Told::Stale,
                    Ok(_) => Told::Taken,
                    Err(_) => Told::Failed,
                };
                self.on_text_told(view, &id, told);
            }
        }
        let (said, kind) = match ran {
            Ok(ran) => (ran.message.as_deref(), ToastKind::Info),
            Err(why) => (Some(why), ToastKind::Error),
        };
        if let Some(said) = said {
            self.toasts.push(Toast::new(format!("{name}: {said}"), kind).lasting(SAID_FOR));
        }
        true
    }
}
