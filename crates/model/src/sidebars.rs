//! The tabs of the two sidebars: which there are, in what order, and which
//! show.

use serde::{Deserialize, Serialize};

use crate::{PanelKind, PluginView, Tool};

/// Something a sidebar can have a tab for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PanelTab {
    /// Projects and their terminals.
    Projects,
    /// The folders of the active tab's terminals.
    Files,
    /// What changed in their repositories.
    Git,
    /// The project's databases.
    Database,
    /// A plugin's panel.
    Plugin(PluginView),
}

impl PanelTab {
    /// floon's own, in the order they have at first.
    pub const OWN: [Self; 4] = [Self::Projects, Self::Files, Self::Git, Self::Database];

    /// The tool it is of; none for the projects.
    #[must_use]
    pub fn tool(&self) -> Option<Tool> {
        match self {
            Self::Projects => None,
            Self::Files => Some(Tool::Files),
            Self::Git => Some(Tool::Git),
            Self::Database => Some(Tool::Database),
            Self::Plugin(_) => Some(Tool::Plugin),
        }
    }

    /// The plugin's panel it is for, if it is for one.
    #[must_use]
    pub fn plugin(&self) -> Option<&PluginView> {
        match self {
            Self::Plugin(view) => Some(view),
            _ => None,
        }
    }
}

/// The tabs of a sidebar.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
struct SidebarTabs {
    /// All, in order.
    #[serde(default, alias = "kept")]
    tabs: Vec<PanelTab>,
    /// The one that shows; the first where it is not there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shown: Option<PanelTab>,
}

impl SidebarTabs {
    fn new(tabs: &[PanelTab]) -> Self {
        Self { tabs: tabs.to_vec(), shown: None }
    }

    /// Where a file says nothing of a sidebar, unlike one without tabs: it
    /// shows what it does not have, as no other does.
    fn unsaid() -> Self {
        Self { tabs: Vec::new(), shown: Some(PanelTab::Projects) }
    }

    fn shown(&self) -> Option<&PanelTab> {
        self.shown.as_ref().filter(|shown| self.tabs.contains(shown)).or(self.tabs.first())
    }

    /// Takes `tab` away. Where it showed, its neighbour does.
    fn remove(&mut self, tab: &PanelTab) {
        let Some(at) = self.tabs.iter().position(|known| known == tab) else { return };
        let showed = self.shown() == Some(tab);
        self.tabs.remove(at);
        if showed {
            self.shown = self.tabs.get(at).or(self.tabs.last()).cloned();
        }
    }
}

/// The tabs of both sidebars. Each tab is in one of them at most.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Sidebars {
    /// The tabs of the left sidebar.
    #[serde(default = "SidebarTabs::unsaid")]
    #[schemars(default)]
    left: SidebarTabs,
    /// The tabs of the right sidebar.
    #[serde(default = "SidebarTabs::unsaid")]
    #[schemars(default)]
    right: SidebarTabs,
}

impl Default for Sidebars {
    fn default() -> Self {
        let (left, right) = PanelTab::OWN.split_at(1);
        Self { left: SidebarTabs::new(left), right: SidebarTabs::new(right) }
    }
}

impl Sidebars {
    fn of(&self, panel: PanelKind) -> &SidebarTabs {
        match panel {
            PanelKind::Left => &self.left,
            PanelKind::Right => &self.right,
        }
    }

    fn of_mut(&mut self, panel: PanelKind) -> &mut SidebarTabs {
        match panel {
            PanelKind::Left => &mut self.left,
            PanelKind::Right => &mut self.right,
        }
    }

    /// The tabs of a sidebar, in order. There may be none.
    #[must_use]
    pub fn tabs_in(&self, panel: PanelKind) -> &[PanelTab] {
        &self.of(panel).tabs
    }

    /// The tab a sidebar shows, also while it is hidden itself.
    #[must_use]
    pub fn shown_in(&self, panel: PanelKind) -> Option<&PanelTab> {
        self.of(panel).shown()
    }

    /// The tabs that show, one of each sidebar that has any.
    pub(crate) fn shown(&self) -> impl Iterator<Item = &PanelTab> {
        PanelKind::ALL.into_iter().filter_map(|panel| self.shown_in(panel))
    }

    /// The sidebar that has a tab for `tab`.
    #[must_use]
    pub fn sidebar_of(&self, tab: &PanelTab) -> Option<PanelKind> {
        PanelKind::ALL.into_iter().find(|panel| self.tabs_in(*panel).contains(tab))
    }

    /// The sidebar `tab` is in, or would be once opened: the right one,
    /// unless only the left one has tabs. The projects open at the left.
    #[must_use]
    pub fn opens_in(&self, tab: &PanelTab) -> PanelKind {
        let only_left = self.right.tabs.is_empty() && !self.left.tabs.is_empty();
        let at_left = only_left || *tab == PanelTab::Projects;
        let otherwise = if at_left { PanelKind::Left } else { PanelKind::Right };
        self.sidebar_of(tab).unwrap_or(otherwise)
    }

    /// Whether any tab is for a plugin's panel.
    pub(crate) fn have_plugins(&self) -> bool {
        PanelKind::ALL
            .into_iter()
            .flat_map(|panel| self.tabs_in(panel))
            .any(|tab| tab.plugin().is_some())
    }

    /// Shows `tab` in the sidebar that has it. Without one, it gets a tab
    /// behind the others.
    pub(crate) fn show(&mut self, tab: PanelTab) {
        let tabs = self.of_mut(self.opens_in(&tab));
        if !tabs.tabs.contains(&tab) {
            tabs.tabs.push(tab.clone());
        }
        tabs.shown = Some(tab);
    }

    /// Moves `tab` to a sidebar, before another one there or behind all. It
    /// shows there when it comes from elsewhere or showed before.
    pub(crate) fn put(&mut self, tab: &PanelTab, to: PanelKind, before: Option<&PanelTab>) {
        if before == Some(tab) {
            return;
        }
        let shows = self.sidebar_of(tab) != Some(to) || self.shown_in(to) == Some(tab);
        self.remove(tab);
        let tabs = self.of_mut(to);
        // What shows stays, also where it only did as the first.
        tabs.shown = if shows { Some(tab.clone()) } else { tabs.shown().cloned() };
        let at = tabs.tabs.iter().position(|known| Some(known) == before);
        tabs.tabs.insert(at.unwrap_or(tabs.tabs.len()), tab.clone());
    }

    /// Takes `tab` away, wherever it is.
    pub(crate) fn remove(&mut self, tab: &PanelTab) {
        for panel in PanelKind::ALL {
            self.of_mut(panel).remove(tab);
        }
    }

    /// Whether what was read says nothing of tabs: an older floon wrote it.
    pub(crate) fn are_unknown(&self) -> bool {
        self.left == SidebarTabs::unsaid() && self.right == SidebarTabs::unsaid()
    }

    /// Has each tab once, whatever was read.
    pub(crate) fn repair(&mut self) {
        let mut known: Vec<PanelTab> = Vec::new();
        for panel in PanelKind::ALL {
            self.of_mut(panel).tabs.retain(|tab| {
                let new = !known.contains(tab);
                known.extend(new.then(|| tab.clone()));
                new
            });
        }
        for tabs in [&mut self.left, &mut self.right] {
            tabs.shown.take_if(|_| tabs.tabs.is_empty());
        }
    }
}
