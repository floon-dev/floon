//! The Plugins dialog's behaviour: what the user does about their plugins
//! goes to floon, and what comes of it back to the dialog.

use crossterm::event::KeyEvent;
use protocol::{
    Command, Failure, PluginAdded, PluginId, PluginLog, PluginRequest, PluginsFound, RequestId,
};

use super::{App, POP_UP_GRACE};
use crate::{
    actions::Action,
    hit::{Hit, PluginsHit},
    views::{
        dialog::Dialog,
        plugins_dialog::{PluginsDialog, PluginsOutcome},
        toast::ToastKind,
    },
};

/// What the dialog asked for, for its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum DialogAsk {
    /// The end of a plugin's log.
    Log(PluginId),
    /// What the public list has for this text.
    Search(String),
    /// The plugin's newer version, which the dialog waits for.
    Update(PluginId),
    /// Allows a plugin what it asks for.
    Allow(PluginId),
    /// Whether agents are told of the plugins.
    TellAgents(bool),
    /// Something to do, which shows in how the plugins are.
    Done,
}

impl App {
    /// Opens the dialog; where this window runs no plugins, says why.
    pub(super) fn open_plugins(&mut self) {
        if !self.plugins.served {
            let app = meta::APP_DISPLAY_NAME;
            let lines = [format!("Plugins run in the first {app} window. Use that one.")];
            self.dialog = Some(Dialog::notice("Plugins", &lines));
            return;
        }
        let mut dialog = PluginsDialog::new(&self.plugins, self.here());
        let updating = self.plugins_asks.values().find_map(|ask| match ask {
            DialogAsk::Update(plugin) => Some(plugin.clone()),
            _ => None,
        });
        if let Some(plugin) = updating {
            dialog.updating(plugin);
        }
        self.plugins_dialog = Some(dialog);
    }

    pub(super) fn on_plugins_dialog_key(&mut self, key: KeyEvent) {
        let Some(dialog) = &mut self.plugins_dialog else { return };
        let outcomes = dialog.key(key, &self.plugins);
        self.do_in_plugins(outcomes);
    }

    /// A click while the dialog is open.
    pub(super) fn on_plugins_dialog_press(&mut self, hit: Option<Hit>, row: u16) {
        let Some(dialog) = &mut self.plugins_dialog else { return };
        let outcomes = match hit {
            Some(Hit::PluginsDialog(bar @ (PluginsHit::Scrollbar | PluginsHit::ListScrollbar))) => {
                let list = bar == PluginsHit::ListScrollbar;
                let grab = dialog.grab(list, row, &self.plugins);
                self.drag = grab.map(|grab| super::Drag::PluginsScrollbar { grab });
                return;
            }
            Some(Hit::PluginsDialog(hit)) => dialog.click(hit, &self.plugins),
            Some(Hit::Backdrop) => dialog.close(),
            _ => return,
        };
        self.do_in_plugins(outcomes);
    }

    pub(super) fn do_in_plugins(&mut self, outcomes: Vec<PluginsOutcome>) {
        for outcome in outcomes {
            match outcome {
                PluginsOutcome::None => {}
                PluginsOutcome::Close => self.plugins_dialog = None,
                PluginsOutcome::Start(action) => {
                    self.plugins_dialog = None;
                    self.perform(action);
                }
                PluginsOutcome::Copy(text) => {
                    self.perform(Action::CopyText(text));
                }
                // Not what stood there a moment ago.
                PluginsOutcome::Ask(
                    PluginRequest::Allow { .. } | PluginRequest::Add { allow: Some(_), .. },
                ) if self
                    .plugins_dialog
                    .as_ref()
                    .is_some_and(|dialog| dialog.asks_anew(POP_UP_GRACE)) => {}
                PluginsOutcome::Ask(request) => self.ask_plugins(request),
            }
        }
    }

    pub(super) fn ask_plugins(&mut self, request: PluginRequest) {
        let ask = match &request {
            PluginRequest::ReadLog { plugin } => DialogAsk::Log(plugin.clone()),
            PluginRequest::Search { text } => DialogAsk::Search(text.clone()),
            PluginRequest::Update { plugin } => DialogAsk::Update(plugin.clone()),
            PluginRequest::Allow { plugin, .. } => DialogAsk::Allow(plugin.clone()),
            PluginRequest::TellAgents { tell } => DialogAsk::TellAgents(*tell),
            _ => DialogAsk::Done,
        };
        let id = self.engine.send(Command::Plugin(request));
        self.plugins_asks.insert(id, ask);
    }

    /// Whether the dialog shows a log, which may go on.
    pub(super) fn follows_plugin_log(&self) -> bool {
        self.plugins_dialog.as_ref().is_some_and(|dialog| dialog.log_of().is_some())
    }

    /// Reads the log that shows again.
    pub(super) fn read_plugin_log(&mut self) {
        let shown = self.plugins_dialog.as_ref().and_then(PluginsDialog::log_of).cloned();
        // One answer after the other.
        if let Some(plugin) = shown
            && !self.plugins_asks.values().any(|ask| matches!(ask, DialogAsk::Log(_)))
        {
            self.ask_plugins(PluginRequest::ReadLog { plugin });
        }
    }

    pub(super) fn on_plugins_done(&mut self, request: RequestId) {
        match (self.plugins_asks.remove(&request), &mut self.plugins_dialog) {
            (Some(DialogAsk::Update(_)), Some(dialog)) => dialog.done(),
            (Some(DialogAsk::Allow(plugin)), Some(dialog)) => {
                if dialog.allowed(&plugin) {
                    self.say_installed(&plugin);
                }
            }
            (Some(DialogAsk::TellAgents(true)), _) => {
                self.toast("Agents you start from now on can use your plugins", ToastKind::Info);
            }
            (Some(DialogAsk::TellAgents(false)), _) => {
                self.toast("Agents you start from now on won't use your plugins", ToastKind::Info);
            }
            _ => {}
        }
    }

    /// Says that `plugin` is there, and who can use it.
    fn say_installed(&mut self, plugin: &PluginId) {
        let Some(plugin) = self.plugins.plugins.iter().find(|one| one.id == *plugin) else {
            return;
        };
        let agents = self.plugins.agents && plugin.has_something_for_agents();
        let too = if agents { ". Your agents can use it too." } else { "" };
        self.toast(format!("{} is installed{too}", plugin.about.name), ToastKind::Info);
    }

    pub(super) fn on_plugins_found(&mut self, request: RequestId, found: PluginsFound) -> bool {
        let Some(DialogAsk::Search(text)) = self.plugins_asks.remove(&request) else {
            return false;
        };
        let Some(dialog) = &mut self.plugins_dialog else { return false };
        dialog.take_found(&text, found);
        true
    }

    /// Shows the plugin that was just added, which its answer comes after.
    pub(super) fn on_plugin_added(&mut self, request: RequestId, added: &PluginAdded) -> bool {
        self.plugins_asks.remove(&request);
        let Some(dialog) = &mut self.plugins_dialog else { return false };
        if dialog.added(added.plugin.clone(), &self.plugins) {
            self.say_installed(&added.plugin);
        }
        true
    }

    pub(super) fn on_plugin_log(&mut self, request: RequestId, log: PluginLog) -> bool {
        let Some(DialogAsk::Log(plugin)) = self.plugins_asks.remove(&request) else {
            return false;
        };
        let Some(dialog) = &mut self.plugins_dialog else { return false };
        dialog.take_log(&plugin, log.text);
        true
    }

    /// Says what went wrong with what the dialog asked for; whether
    /// `request` was that.
    pub(super) fn on_plugins_failure(&mut self, request: RequestId, failure: &Failure) -> bool {
        let Some(asked) = self.plugins_asks.remove(&request) else { return false };
        match &mut self.plugins_dialog {
            Some(dialog) if matches!(asked, DialogAsk::Search(_)) => {
                dialog.search_failed(failure.message.clone());
            }
            Some(dialog) => dialog.failed(failure.message.clone()),
            None => self.toast(failure.message.clone(), ToastKind::Error),
        }
        true
    }
}
