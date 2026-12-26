//! The side of the Plugins dialog that finds plugins in the public list:
//! what is searched, what was found, and which of it shows. floon searches;
//! this asks it again with every letter.

use protocol::{PluginAccess, PluginFound, PluginId, PluginRequest, PluginSource, PluginsFound};

use crate::widgets::{ListScroll, TextInput};

#[derive(Debug, Default)]
pub(super) struct Discover {
    pub(super) search: TextInput,
    /// Nothing before the first answer.
    pub(super) found: Option<PluginsFound>,
    /// Why there is no answer.
    pub(super) failed: Option<String>,
    chosen: Option<PluginId>,
    /// How many plugins the list has.
    pub(super) all: Option<usize>,
    pub(super) list: ListScroll,
}

impl Discover {
    /// Searches for what is typed.
    pub(super) fn ask(&mut self) -> PluginRequest {
        self.failed = None;
        PluginRequest::Search { text: self.search.value().to_owned() }
    }

    pub(super) fn plugins(&self) -> &[PluginFound] {
        self.found.as_ref().map(|found| found.plugins.as_slice()).unwrap_or_default()
    }

    /// Where the one that shows is in the list.
    pub(super) fn at(&self) -> Option<usize> {
        self.plugins().iter().position(|plugin| Some(&plugin.id) == self.chosen.as_ref())
    }

    /// The one that shows.
    pub(super) fn plugin(&self) -> Option<&PluginFound> {
        self.plugins().get(self.at()?)
    }

    /// Shows the plugin at `at`; whether that is another one.
    pub(super) fn choose(&mut self, at: usize) -> bool {
        let Some(plugin) = self.plugins().get(at) else { return false };
        let another = self.chosen.as_ref() != Some(&plugin.id);
        self.chosen = Some(plugin.id.clone());
        self.list.reveal();
        another
    }

    /// Shows the one `by` further down; whether that is another one.
    pub(super) fn step(&mut self, by: isize) -> bool {
        let last = self.plugins().len().saturating_sub(1);
        self.choose(self.at().unwrap_or(0).saturating_add_signed(by).min(last))
    }

    /// Takes what was found for `text`, unless something else is typed by
    /// now. Whether something else shows than before.
    pub(super) fn take(&mut self, text: &str, found: PluginsFound) -> bool {
        if text != self.search.value() {
            return false;
        }
        if text.trim().is_empty() {
            self.all = Some(found.total);
        }
        let before = self.plugin().cloned();
        self.found = Some(found);
        self.failed = None;
        if self.at().is_none() {
            self.chosen = None;
            self.list.reset();
            self.choose(0);
        }
        self.plugin() != before.as_ref()
    }

    /// Adds the one that shows, allowed what was shown.
    pub(super) fn install(&self) -> Option<PluginRequest> {
        let plugin = self.plugin()?;
        let allow: Option<PluginAccess> = Some(plugin.access.clone());
        Some(PluginRequest::Add { source: PluginSource::Listed(plugin.id.clone()), allow })
    }
}
