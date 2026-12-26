//! What plugins show: which of their views any client shows, and what
//! those say. The part that runs plugins hears which show, and tells what
//! they say; each goes to the clients that show it.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use protocol::{ErrorCode, Event, Failure, PluginContent, PluginPage, PluginView, PluginViewIn};

use crate::{Engine, clients::ClientId};

/// The views some client shows, each with what it says, once it said so.
#[derive(Debug, Default)]
pub(crate) struct PluginViews(BTreeMap<PluginViewIn, Option<Arc<PluginContent>>>);

impl PluginViews {
    /// Takes the views that show now; whether these are others.
    fn show(&mut self, shown: &BTreeSet<PluginViewIn>) -> bool {
        let before = self.0.len();
        self.0.retain(|view, _| shown.contains(view));
        let mut changed = self.0.len() != before;
        for view in shown {
            if !self.0.contains_key(view) {
                self.0.insert(view.clone(), None);
                changed = true;
            }
        }
        changed
    }
}

impl Engine {
    /// Takes the views `client` shows, and tells it what is known already
    /// of those new to it.
    pub(crate) fn watch_plugins(&mut self, client: ClientId, views: Vec<PluginViewIn>) {
        let Some(new) = self.clients.watch_plugins(client, views) else { return };
        self.show_plugin_views();
        for at in new {
            if let Some(Some(content)) = self.plugin_views.0.get(&at) {
                let content = Arc::clone(content);
                self.clients.to(client, Event::PluginView { at, content });
            }
        }
    }

    /// Has the part that runs plugins know which views show.
    pub(crate) fn show_plugin_views(&mut self) {
        let shown = self.clients.plugin_views();
        if self.plugin_views.show(&shown) {
            self.tell_shown(shown);
        }
    }

    /// Takes what a view says; nothing where it shows no longer.
    pub(crate) fn on_plugin_content(&mut self, at: &PluginViewIn, content: &Arc<PluginContent>) {
        let Some(said) = self.plugin_views.0.get_mut(at) else { return };
        if said.as_ref() == Some(content) {
            return;
        }
        *said = Some(Arc::clone(content));
        for client in self.clients.watching_plugin(at) {
            let content = Arc::clone(content);
            self.clients.to(client, Event::PluginView { at: at.clone(), content });
        }
    }

    /// The page `view` is, to open a tab of it.
    pub(crate) fn plugin_page(&self, view: PluginView) -> Result<PluginPage, Failure> {
        let plugins = self.plugins_now();
        let title = plugins.view(&view).map(|(_, known)| known.title.clone());
        let title = title.ok_or_else(|| {
            let why = format!("There is no page {} of a plugin {}", view.view, view.plugin);
            Failure::new(ErrorCode::NotFound, why)
        })?;
        Ok(PluginPage { view, title })
    }
}
