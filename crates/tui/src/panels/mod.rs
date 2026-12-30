//! The panels of the sidebars, as this window shows them: which there are,
//! where they go on the screen, and where one that is dragged would go.
//!
//! What the sidebars have is the service's, see [`model::Arrangement`]. This
//! adds what depends on the window: what fits, and which plugins there are.
//! How a panel is drawn is in [`crate::views::panels`].

pub mod drop;
pub mod place;
pub mod tabs;

use model::{Panel, PanelPlace, PluginView, SidebarSide, View, Workspace};
use protocol::{Plugin, PluginPlace, Plugins};

use place::{MIN_HEIGHT, fitting, room};

/// The rows every area keeps when a panel opens in one of its own without
/// the user having said where.
const ROOMY: u16 = 10;

/// floon's own panels that have a list and take the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    Files,
    Git,
    Database,
}

impl Tool {
    #[must_use]
    pub fn of(panel: &Panel) -> Option<Self> {
        match panel {
            Panel::Files => Some(Self::Files),
            Panel::Git => Some(Self::Git),
            Panel::Database => Some(Self::Database),
            Panel::Projects | Panel::Plugin(_) => None,
        }
    }

    #[must_use]
    pub fn panel(self) -> Panel {
        match self {
            Self::Files => Panel::Files,
            Self::Git => Panel::Git,
            Self::Database => Panel::Database,
        }
    }
}

/// What a panel of floon's own is called, everywhere.
#[must_use]
pub fn own_title(panel: &Panel) -> Option<&'static str> {
    match panel {
        Panel::Projects => Some("Projects"),
        Panel::Files => Some("Files"),
        Panel::Git => Some("Git"),
        Panel::Database => Some("Database"),
        Panel::Plugin(_) => None,
    }
}

/// An area of a sidebar, by its place in the model's list of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AreaId {
    pub side: SidebarSide,
    pub index: usize,
}

/// An area as this window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenArea<'a> {
    pub id: AreaId,
    /// The panels that are there, from left to right.
    pub tabs: Vec<&'a Panel>,
    /// The one that shows.
    pub shown: &'a Panel,
    /// Its part of the sidebar's height.
    pub height: u16,
}

impl SeenArea<'_> {
    #[must_use]
    pub fn has(&self, panel: &Panel) -> bool {
        self.tabs.contains(&panel)
    }

    /// Whether `panel` is all it has.
    #[must_use]
    pub fn has_only(&self, panel: &Panel) -> bool {
        self.tabs == [panel]
    }
}

/// The sidebars where the user is. The model also remembers the panels of
/// plugins that are turned off: they are not there until the plugin is.
#[derive(Debug, Clone, Copy)]
pub struct SeenPanels<'a> {
    pub workspace: &'a Workspace,
    pub view: &'a View,
    pub plugins: &'a Plugins,
}

impl<'a> SeenPanels<'a> {
    /// The plugin whose panel is `view`, while there is that one, and what
    /// the panel is called.
    #[must_use]
    pub fn plugin(self, view: &PluginView) -> Option<(&'a Plugin, &'a str)> {
        let mut panels = self.plugins.views(PluginPlace::Panel);
        panels
            .find(|(plugin, info)| plugin.id == view.plugin && info.id == view.view)
            .map(|(plugin, info)| (plugin, info.title.as_str()))
    }

    /// Until floon said which plugins there are, their panels keep their
    /// room: the others would jump.
    fn is_there(self, panel: &Panel) -> bool {
        !self.plugins.served || panel.plugin().is_none_or(|view| self.plugin(view).is_some())
    }

    /// The areas of a sidebar, from top to bottom.
    pub fn areas(self, side: SidebarSide) -> impl Iterator<Item = SeenArea<'a>> {
        let areas = self.view.arrangement(self.workspace).areas(side).iter().enumerate();
        areas.filter_map(move |(index, area)| {
            let is_there = |panel: &&Panel| self.is_there(panel);
            // In place of one that is not there, the next one shows.
            let (before, from) = area.tabs().split_at(area.shown());
            let next = from.iter().find(is_there);
            let shown = next.or_else(|| before.iter().rfind(is_there))?;
            let tabs = area.tabs().iter().filter(is_there).collect();
            Some(SeenArea { id: AreaId { side, index }, tabs, shown, height: area.height() })
        })
    }

    /// The area that has `panel`.
    #[must_use]
    pub fn area_of(self, panel: &Panel) -> Option<SeenArea<'a>> {
        SidebarSide::ALL.into_iter().find_map(|side| self.areas(side).find(|area| area.has(panel)))
    }

    #[must_use]
    pub fn is_open(self, side: SidebarSide) -> bool {
        self.view.is_open(self.workspace, side)
    }

    /// Whether `panel` shows: its tab, in a sidebar that is not folded.
    #[must_use]
    pub fn shows(self, panel: &Panel) -> bool {
        self.area_of(panel).is_some_and(|area| area.shown == panel && self.is_open(area.id.side))
    }

    /// What a panel is called, everywhere.
    #[must_use]
    pub fn title<'t>(self, panel: &'t Panel) -> &'t str
    where
        'a: 't,
    {
        let Some(view) = panel.plugin() else { return own_title(panel).unwrap_or_default() };
        self.plugin(view).map_or(view.plugin.0.as_str(), |(_, title)| title)
    }

    /// Whether another area fits `side`, in a sidebar as high as `height`;
    /// for `panel`, which may leave one.
    #[must_use]
    pub fn fits_another(self, panel: Option<&Panel>, side: SidebarSide, height: u16) -> bool {
        let leaves = |area: &SeenArea<'_>| panel.is_some_and(|panel| area.has_only(panel));
        let others = self.areas(side).filter(|area| !leaves(area)).count();
        others < usize::from(room(side, height) / MIN_HEIGHT)
    }

    /// An area of its own on `side`, above the one that is the `index`th
    /// there, or below all.
    #[must_use]
    pub fn new_area(self, side: SidebarSide, index: usize) -> PanelPlace {
        PanelPlace::NewArea { side, above: self.areas(side).nth(index).map(|a| a.shown.clone()) }
    }

    /// An area of its own, right below that of `panel`.
    #[must_use]
    pub fn below(self, panel: &Panel) -> Option<PanelPlace> {
        let side = self.area_of(panel)?.id.side;
        let index = self.areas(side).position(|area| area.has(panel))?;
        Some(self.new_area(side, index + 1))
    }

    /// A tab behind all others in the area of `panel`.
    #[must_use]
    pub fn last_tab(self, panel: &Panel) -> Option<PanelPlace> {
        self.area_of(panel).and_then(|area| after_all(&area))
    }

    /// Where `panel` opens when the user did not say: where it is, or below
    /// the others on the right, as long as all have some room; else as a tab
    /// of the lowest area there. The sidebars are `height` high.
    #[must_use]
    pub fn place_for(self, panel: &Panel, height: u16) -> Option<PanelPlace> {
        let has_it = self.area_of(panel);
        let side = has_it.as_ref().map_or(SidebarSide::Right, |area| area.id.side);
        let areas: Vec<_> = self.areas(side).collect();
        let drawn = &areas[..fitting(areas.len(), room(side, height))];
        let as_tab = || drawn.last().and_then(after_all);
        if let Some(area) = has_it {
            // One there is no room for comes to where there is some.
            return if drawn.contains(&area) { None } else { as_tab() };
        }
        let crowded = areas.len() >= usize::from(height / ROOMY).max(1);
        as_tab().filter(|_| crowded).or_else(|| Some(self.new_area(side, areas.len())))
    }
}

fn after_all(area: &SeenArea<'_>) -> Option<PanelPlace> {
    area.tabs.last().map(|last| PanelPlace::TabAfter((*last).clone()))
}

#[cfg(test)]
pub(crate) mod tests {
    use Panel::{Database, Files, Git, Projects};
    use SidebarSide::{Left, Right};
    use protocol::PluginId;

    use super::*;

    /// A window with the panels `right` in its right sidebar.
    pub fn with(right: &[Panel]) -> (Workspace, View) {
        let (workspace, mut view) = (Workspace::default(), View::default());
        view.close_panel(&workspace, &Files);
        for panel in right {
            let place = PanelPlace::NewArea { side: Right, above: None };
            view.open_panel(&workspace, panel.clone(), Some(place));
        }
        (workspace, view)
    }

    fn seen<'a>(window: &'a (Workspace, View), plugins: &'a Plugins) -> SeenPanels<'a> {
        SeenPanels { workspace: &window.0, view: &window.1, plugins }
    }

    #[test]
    fn a_plugins_panel_is_there_only_while_the_plugin_is() {
        let gone = PluginView { plugin: PluginId("gone".into()), view: "p".into() };
        let gone = Panel::Plugin(gone);
        let window = with(&[gone.clone(), Files]);
        let panels = |plugins: &Plugins| {
            let areas = seen(&window, plugins).areas(Right);
            areas.map(|area| (area.id.index, area.shown.clone())).collect::<Vec<_>>()
        };
        // Not known yet, it keeps its room.
        assert_eq!(panels(&Plugins::default()), [(0, gone), (1, Files)]);
        let served = Plugins { served: true, ..Plugins::default() };
        assert_eq!(panels(&served), [(1, Files)]);
    }

    #[test]
    fn beside_a_tab_that_is_not_there_the_next_one_shows() {
        let gone = PluginView { plugin: PluginId("gone".into()), view: "p".into() };
        let gone = Panel::Plugin(gone);
        let served = Plugins { served: true, ..Plugins::default() };
        let mut window = with(&[Files]);
        for panel in [Database, gone.clone(), Git] {
            window.1.open_panel(&window.0, panel, Some(PanelPlace::TabAfter(Files)));
        }
        let shown = |window: &(Workspace, View)| {
            let area = seen(window, &served).areas(Right).next().unwrap();
            assert_eq!(area.tabs, [&Files, &Git, &Database]);
            area.shown.clone()
        };
        window.1.open_panel(&window.0, gone.clone(), None);
        assert_eq!(shown(&window), Database);
        // Behind all others, the last one does.
        window.1.open_panel(&window.0, gone, Some(PanelPlace::TabAfter(Database)));
        assert_eq!(shown(&window), Database);
    }

    #[test]
    fn what_opens_gets_an_area_as_long_as_all_have_room() {
        let plugins = Plugins::default();
        let window = with(&[Files]);
        let own = PanelPlace::NewArea { side: Right, above: None };
        let beside = |panel| Some(PanelPlace::TabAfter(panel));
        let place = |window, panel, height| seen(window, &plugins).place_for(panel, height);
        assert_eq!(place(&window, &Git, 38), Some(own.clone()));
        assert_eq!(place(&window, &Git, 19), beside(Files));
        // Where it is open it stays.
        assert_eq!(place(&window, &Files, 38), None);
        assert_eq!(place(&window, &Projects, 38), None);
        // An empty sidebar takes one however small the window is.
        let empty = with(&[]);
        assert_eq!(place(&empty, &Git, 4), Some(own));
        // One that has an area but no room for it comes into view.
        let window = with(&[Files, Git, Database]);
        assert_eq!(place(&window, &Database, 12), beside(Git));
        assert_eq!(place(&window, &Git, 12), None);
    }

    #[test]
    fn below_a_panel_is_above_the_next() {
        let plugins = Plugins::default();
        let window = with(&[Files, Git]);
        let place = |above, side| Some(PanelPlace::NewArea { side, above });
        assert_eq!(seen(&window, &plugins).below(&Files), place(Some(Git), Right));
        assert_eq!(seen(&window, &plugins).below(&Git), place(None, Right));
        assert_eq!(seen(&window, &plugins).below(&Projects), place(None, Left));
        assert_eq!(seen(&window, &plugins).below(&Database), None);
    }

    #[test]
    fn a_panel_already_there_needs_no_more_room() {
        let plugins = Plugins::default();
        let window = with(&[Files, Git]);
        let fits =
            |window, panel, height| seen(window, &plugins).fits_another(Some(panel), Right, height);
        assert!(fits(&window, &Database, 3 * MIN_HEIGHT));
        assert!(!fits(&window, &Database, 3 * MIN_HEIGHT - 1));
        assert!(fits(&window, &Git, 2 * MIN_HEIGHT));
        // One of several tabs leaves an area behind.
        let mut window = with(&[Files]);
        window.1.open_panel(&window.0, Git, Some(PanelPlace::TabAfter(Files)));
        assert!(!fits(&window, &Git, 2 * MIN_HEIGHT - 1));
    }
}
