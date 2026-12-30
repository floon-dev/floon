//! The sidebars: each is a stack of areas, and each area has panels as its
//! tabs, of which one shows.
//!
//! An [`Arrangement`] is what both sidebars have in one project. A panel is
//! in one area at most, so it names its area too. [`Sidebars`] has the
//! arrangement of every project, and what is the same in all of them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{PluginId, PluginView, ProjectId};

/// Something an area of a sidebar can show.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Panel {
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

impl Panel {
    /// floon's own.
    pub const OWN: [Self; 4] = [Self::Projects, Self::Files, Self::Git, Self::Database];

    /// The plugin's panel it is, if it is one.
    #[must_use]
    pub fn plugin(&self) -> Option<&PluginView> {
        match self {
            Self::Plugin(view) => Some(view),
            _ => None,
        }
    }
}

/// The side of the window a sidebar is on.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SidebarSide {
    Left,
    Right,
}

impl SidebarSide {
    pub const ALL: [Self; 2] = [Self::Left, Self::Right];

    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// An area of a sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Area {
    /// Its panels, from left to right; never none.
    tabs: Vec<Panel>,
    /// Which of them shows.
    #[serde(default)]
    shown: usize,
    /// Its part of the sidebar's height, compared with those of the areas
    /// above and below it.
    height: u16,
}

impl Area {
    /// The height of an area that has none to compare with.
    const HEIGHT: u16 = 20;

    fn with(panel: Panel, height: u16) -> Self {
        Self { tabs: vec![panel], shown: 0, height }
    }

    /// Its panels, from left to right.
    #[must_use]
    pub fn tabs(&self) -> &[Panel] {
        &self.tabs
    }

    /// Which of its panels shows.
    #[must_use]
    pub fn shown(&self) -> usize {
        self.shown
    }

    #[must_use]
    pub fn height(&self) -> u16 {
        self.height
    }

    fn position(&self, panel: &Panel) -> Option<usize> {
        self.tabs.iter().position(|tab| tab == panel)
    }

    /// Takes the tab at `index` out. The one that shows stays; without it,
    /// the next one shows, or the last.
    fn remove(&mut self, index: usize) {
        self.tabs.remove(index);
        if index < self.shown {
            self.shown -= 1;
        }
        self.shown = self.shown.min(self.tabs.len().saturating_sub(1));
    }
}

/// How high the area of a panel is to be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AreaHeight {
    /// Any of its panels.
    pub panel: Panel,
    pub height: u16,
}

/// Where a panel opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PanelPlace {
    /// A tab, left of this one.
    TabBefore(Panel),
    /// A tab, right of this one.
    TabAfter(Panel),
    /// An area of its own.
    NewArea {
        side: SidebarSide,
        /// A panel of the area it goes above, which may be its own; below
        /// all without one.
        above: Option<Panel>,
    },
}

/// The areas of one sidebar, from top to bottom.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
struct Sidebar {
    #[serde(default)]
    areas: Vec<Area>,
    /// Whether it shows, rather than being folded to the window's edge.
    #[serde(default)]
    open: bool,
}

impl Sidebar {
    fn with(panel: Panel) -> Self {
        Self { areas: vec![Area::with(panel, Area::HEIGHT)], open: true }
    }

    /// A height like that of the others.
    fn usual_height(&self) -> u16 {
        let sum: usize = self.areas.iter().map(|area| usize::from(area.height)).sum();
        let usual = sum.checked_div(self.areas.len()).and_then(|usual| u16::try_from(usual).ok());
        usual.unwrap_or(Area::HEIGHT).max(1)
    }
}

/// Where a panel is: its sidebar, which of the areas there, and which tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct At {
    side: SidebarSide,
    area: usize,
    tab: usize,
}

/// What the sidebars have in a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Arrangement {
    left: Sidebar,
    right: Sidebar,
}

impl Default for Arrangement {
    fn default() -> Self {
        Self { left: Sidebar::with(Panel::Projects), right: Sidebar::with(Panel::Files) }
    }
}

impl Arrangement {
    fn sidebar(&self, side: SidebarSide) -> &Sidebar {
        match side {
            SidebarSide::Left => &self.left,
            SidebarSide::Right => &self.right,
        }
    }

    fn sidebar_mut(&mut self, side: SidebarSide) -> &mut Sidebar {
        match side {
            SidebarSide::Left => &mut self.left,
            SidebarSide::Right => &mut self.right,
        }
    }

    /// The areas of a sidebar, from top to bottom.
    #[must_use]
    pub fn areas(&self, side: SidebarSide) -> &[Area] {
        &self.sidebar(side).areas
    }

    /// Whether a sidebar shows, rather than being folded.
    #[must_use]
    pub fn is_open(&self, side: SidebarSide) -> bool {
        self.sidebar(side).open
    }

    /// Shows a sidebar, or folds it. It may be empty.
    pub fn set_open(&mut self, side: SidebarSide, open: bool) {
        self.sidebar_mut(side).open = open;
    }

    /// The sidebar that has `panel`.
    #[must_use]
    pub fn side_of(&self, panel: &Panel) -> Option<SidebarSide> {
        self.find(panel).map(|at| at.side)
    }

    fn find(&self, panel: &Panel) -> Option<At> {
        SidebarSide::ALL.into_iter().find_map(|side| {
            let mut areas = self.areas(side).iter().enumerate();
            areas.find_map(|(area, has)| Some(At { side, area, tab: has.position(panel)? }))
        })
    }

    fn area_mut(&mut self, at: At) -> &mut Area {
        &mut self.sidebar_mut(at.side).areas[at.area]
    }

    /// Opens `panel`, or moves it, and shows it and its sidebar. Without a
    /// place it stays where it is, or comes below all others on the right.
    pub fn open(&mut self, panel: Panel, place: Option<PanelPlace>) {
        let there = |place: &PanelPlace| match place {
            PanelPlace::TabBefore(other) | PanelPlace::TabAfter(other) => {
                self.find(other).is_some()
            }
            PanelPlace::NewArea { .. } => true,
        };
        let at = match place.filter(there) {
            Some(PanelPlace::TabBefore(other)) => self.add_tab(panel, &other, 0),
            Some(PanelPlace::TabAfter(other)) => self.add_tab(panel, &other, 1),
            Some(PanelPlace::NewArea { side, above }) => {
                Some(self.split_off(panel, side, above.as_ref()))
            }
            None => {
                let at = self.find(&panel);
                at.or_else(|| Some(self.split_off(panel, SidebarSide::Right, None)))
            }
        };
        if let Some(at) = at {
            self.area_mut(at).shown = at.tab;
            self.set_open(at.side, true);
        }
    }

    /// Makes `panel` a tab beside `other`, `after` tabs further right;
    /// returns where it is then.
    fn add_tab(&mut self, panel: Panel, other: &Panel, after: usize) -> Option<At> {
        if panel == *other {
            return self.find(other);
        }
        self.take(&panel);
        let beside = self.find(other)?;
        let at = At { tab: beside.tab + after, ..beside };
        self.area_mut(at).tabs.insert(at.tab, panel);
        Some(at)
    }

    /// Gives `panel` an area of its own on `side`, above the one that has
    /// the panel `above`; returns where it is then.
    fn split_off(&mut self, panel: Panel, side: SidebarSide, above: Option<&Panel>) -> At {
        let above = above.and_then(|above| self.find(above)).filter(|at| at.side == side);
        let mut index = above.map_or(self.areas(side).len(), |at| at.area);
        let mut height = None;
        if let Some((from, gone)) = self.take(&panel)
            && let Some(gone) = gone.filter(|_| from.side == side)
        {
            // Among the same areas it stays as high as it is.
            height = Some(gone.height);
            index -= usize::from(from.area < index);
        }
        let sidebar = self.sidebar_mut(side);
        let height = height.unwrap_or_else(|| sidebar.usual_height());
        sidebar.areas.insert(index, Area::with(panel, height));
        At { side, area: index, tab: 0 }
    }

    /// Takes `panel` out of its area, and the area away with the last one;
    /// returns where it was, and that area. A sidebar without any folds: it
    /// would only take room.
    fn take(&mut self, panel: &Panel) -> Option<(At, Option<Area>)> {
        let at = self.find(panel)?;
        if self.area_mut(at).tabs.len() > 1 {
            self.area_mut(at).remove(at.tab);
            return Some((at, None));
        }
        let gone = self.sidebar_mut(at.side).areas.remove(at.area);
        self.fold_empty();
        Some((at, Some(gone)))
    }

    /// Closes `panel`, and its area if it was the only one there.
    pub fn close(&mut self, panel: &Panel) {
        self.take(panel);
    }

    /// Makes the areas of the panels in `areas` as high as those say.
    pub fn resize(&mut self, areas: &[AreaHeight]) {
        for AreaHeight { panel, height } in areas {
            if let Some(at) = self.find(panel) {
                self.area_mut(at).height = (*height).max(1);
            }
        }
    }

    /// Folds the sidebars that have nothing to show.
    fn fold_empty(&mut self) {
        for side in SidebarSide::ALL {
            let sidebar = self.sidebar_mut(side);
            sidebar.open &= !sidebar.areas.is_empty();
        }
    }

    fn plugins(&self) -> impl Iterator<Item = &PluginView> {
        let areas = SidebarSide::ALL.into_iter().flat_map(|side| self.areas(side));
        areas.flat_map(Area::tabs).filter_map(Panel::plugin)
    }

    /// Closes the panels of plugins that are `gone`.
    fn forget_plugins(&mut self, gone: impl Fn(&PluginId) -> bool) {
        let gone: Vec<_> = self.plugins().filter(|view| gone(&view.plugin)).cloned().collect();
        for view in gone {
            self.close(&Panel::Plugin(view));
        }
    }

    /// Puts right what a file edited by hand may say: a panel in two places,
    /// an area without any or without a height, or a tab shown that is not
    /// there.
    fn repair(&mut self) {
        let mut seen = Vec::new();
        for side in SidebarSide::ALL {
            self.sidebar_mut(side).areas.retain_mut(|area| {
                area.height = area.height.max(1);
                area.tabs.retain(|panel| {
                    let is_new = !seen.contains(panel);
                    seen.push(panel.clone());
                    is_new
                });
                area.shown = area.shown.min(area.tabs.len().saturating_sub(1));
                !area.tabs.is_empty()
            });
        }
    }
}

/// The sidebars of a window.
///
/// Every project has an arrangement of its own. How wide the sidebars are,
/// and whether they show beside a program that wants all the room, is the
/// same for all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Sidebars {
    /// The columns of the left one.
    left_width: u16,
    /// The columns of the right one.
    right_width: u16,
    /// The arrangement of each project the user was in.
    by_project: BTreeMap<ProjectId, Arrangement>,
    /// The one that showed last: a project the user was not in before starts
    /// with it.
    last: Arrangement,
    /// The sidebars opened beside a tab that wants all the room, see
    /// [`Pane::wide`](crate::Pane::wide): the others are folded there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    beside_wide: Vec<SidebarSide>,
    /// What the other projects had before they all got one arrangement, to
    /// bring it back; not kept for long, so not saved.
    #[serde(skip)]
    replaced: Vec<(ProjectId, Option<Arrangement>)>,
}

impl Default for Sidebars {
    fn default() -> Self {
        Self {
            left_width: 28,
            right_width: 38,
            by_project: BTreeMap::new(),
            last: Arrangement::default(),
            beside_wide: Vec::new(),
            replaced: Vec::new(),
        }
    }
}

/// What the user looks at, for which the sidebars show something.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Shown {
    pub project: Option<ProjectId>,
    /// Whether its tab wants all the room there is.
    pub wide: bool,
}

impl Sidebars {
    pub const MIN_WIDTH: u16 = 16;
    pub const MAX_WIDTH: u16 = 80;

    #[must_use]
    pub fn width(&self, side: SidebarSide) -> u16 {
        match side {
            SidebarSide::Left => self.left_width,
            SidebarSide::Right => self.right_width,
        }
    }

    pub(crate) fn set_width(&mut self, side: SidebarSide, width: u16) {
        let width = width.clamp(Self::MIN_WIDTH, Self::MAX_WIDTH);
        match side {
            SidebarSide::Left => self.left_width = width,
            SidebarSide::Right => self.right_width = width,
        }
    }

    /// What they have where `shown` shows.
    pub(crate) fn of(&self, shown: Shown) -> &Arrangement {
        let own = shown.project.and_then(|project| self.by_project.get(&project));
        own.unwrap_or(&self.last)
    }

    /// Whether one is open where `shown` shows.
    pub(crate) fn is_open(&self, shown: Shown, side: SidebarSide) -> bool {
        if shown.wide { self.beside_wide.contains(&side) } else { self.of(shown).is_open(side) }
    }

    /// Changes what they have where `shown` shows. Beside a tab that wants
    /// all the room, what opens or folds does so only there.
    pub(crate) fn change(&mut self, shown: Shown, change: impl FnOnce(&mut Arrangement)) {
        let mut now = self.of(shown).clone();
        if shown.wide {
            let elsewhere = SidebarSide::ALL.map(|side| (side, now.is_open(side)));
            for side in SidebarSide::ALL {
                now.set_open(side, self.beside_wide.contains(&side));
            }
            change(&mut now);
            self.beside_wide = SidebarSide::ALL.into_iter().filter(|s| now.is_open(*s)).collect();
            for (side, open) in elsewhere {
                now.set_open(side, open);
            }
            now.fold_empty();
        } else {
            change(&mut now);
        }
        if let Some(project) = shown.project {
            self.by_project.insert(project, now.clone());
        }
        self.last = now;
    }

    /// The user goes from a project to another, which has what it had when
    /// they left it. One they were not in before starts with what shows.
    pub(crate) fn go(&mut self, from: Option<ProjectId>, to: ProjectId) {
        let now = self.of(Shown { project: from, wide: false }).clone();
        if let Some(from) = from {
            self.by_project.entry(from).or_insert_with(|| now.clone());
        }
        self.last = self.by_project.entry(to).or_insert(now).clone();
    }

    /// Gives all `projects` what shows where `shown` shows. From then on each
    /// changes on its own again.
    pub(crate) fn use_everywhere(
        &mut self,
        shown: Shown,
        projects: impl Iterator<Item = ProjectId>,
    ) {
        let now = self.of(shown).clone();
        let others: Vec<_> = projects.filter(|project| Some(*project) != shown.project).collect();
        // Done twice, what the first time replaced can still come back.
        if others.iter().all(|project| self.by_project.get(project) == Some(&now)) {
            return;
        }
        let replace = |project| (project, self.by_project.insert(project, now.clone()));
        self.replaced = others.into_iter().map(replace).collect();
        self.last = now;
    }

    /// Gives the other projects back what [`Self::use_everywhere`] replaced.
    pub(crate) fn bring_back(&mut self, shown: Shown) {
        for (project, had) in std::mem::take(&mut self.replaced) {
            let is_there = self.by_project.remove(&project).is_some();
            if let Some(had) = had.filter(|_| is_there) {
                self.by_project.insert(project, had);
            }
        }
        self.last = self.of(shown).clone();
    }

    fn all_mut(&mut self) -> impl Iterator<Item = &mut Arrangement> {
        let replaced = self.replaced.iter_mut().filter_map(|(_, had)| had.as_mut());
        self.by_project.values_mut().chain([&mut self.last]).chain(replaced)
    }

    /// Folds those with nothing to show, as floon starts: one opened to put
    /// something there is not in the way the next time.
    pub(crate) fn fold_empty(&mut self) {
        self.all_mut().for_each(Arrangement::fold_empty);
    }

    pub(crate) fn have_plugins(&self) -> bool {
        let mut all = self.by_project.values().chain([&self.last]);
        all.any(|arrangement| arrangement.plugins().next().is_some())
    }

    /// Closes the panels of plugins that are `gone`, in every project.
    pub(crate) fn forget_plugins(&mut self, gone: &impl Fn(&PluginId) -> bool) {
        self.all_mut().for_each(|arrangement| arrangement.forget_plugins(gone));
    }

    /// Forgets the projects that are gone, and with the last wide tab what
    /// was open beside it.
    pub(crate) fn prune(&mut self, is_there: impl Fn(ProjectId) -> bool, any_wide: bool) {
        self.by_project.retain(|project, _| is_there(*project));
        if !any_wide {
            self.beside_wide.clear();
        }
    }

    /// Puts right what was read.
    pub(crate) fn repair(&mut self) {
        for side in SidebarSide::ALL {
            self.set_width(side, self.width(side));
        }
        self.all_mut().for_each(Arrangement::repair);
    }
}
