//! What the user sees of the sidebars' tabs, and how they change them. The
//! view also remembers the tabs of plugins that are off or gone, which are
//! not there until the plugin is.

use model::{PanelKind, PanelTab, PluginView, View};
use protocol::{Plugin, PluginPlace, Plugins, ViewCommand};
use ratatui::layout::Rect;

use crate::geometry::ScreenLayout;

/// The tabs of both sidebars.
#[derive(Debug, Clone, Copy)]
pub struct SeenTabs<'a> {
    pub view: &'a View,
    pub plugins: &'a Plugins,
}

impl<'a> SeenTabs<'a> {
    /// The plugin whose panel is `view`, while there is that one, and what
    /// the panel is called.
    #[must_use]
    pub fn plugin_panel(self, view: &PluginView) -> Option<(&'a Plugin, &'a str)> {
        let mut panels = self.plugins.views(PluginPlace::Panel);
        panels
            .find(|(plugin, info)| plugin.id == view.plugin && info.id == view.view)
            .map(|(plugin, info)| (plugin, info.title.as_str()))
    }

    /// The tabs of a sidebar, in order. A plugin's only while there is its
    /// panel, unless there would be none.
    #[must_use]
    pub fn of(self, panel: PanelKind) -> Vec<PanelTab> {
        let all = self.view.sidebars().tabs_in(panel);
        let there =
            |tab: &PanelTab| tab.plugin().is_none_or(|view| self.plugin_panel(view).is_some());
        let tabs: Vec<_> = all.iter().filter(|tab| there(tab)).cloned().collect();
        if tabs.is_empty() { all.to_vec() } else { tabs }
    }

    /// The tab a sidebar shows.
    #[must_use]
    pub fn shown(self, panel: PanelKind) -> Option<PanelTab> {
        let tabs = self.of(panel);
        let shown = self.view.sidebars().shown_in(panel).filter(|shown| tabs.contains(shown));
        shown.cloned().or_else(|| tabs.into_iter().next())
    }

    /// What a tab is called, everywhere.
    #[must_use]
    pub fn title<'t>(self, tab: &'t PanelTab) -> &'t str
    where
        'a: 't,
    {
        match tab {
            PanelTab::Projects => "Projects",
            PanelTab::Files => "Files",
            PanelTab::Git => "Git",
            PanelTab::Database => "Database",
            PanelTab::Plugin(view) => {
                self.plugin_panel(view).map_or(view.plugin.0.as_str(), |(_, title)| title)
            }
        }
    }

    /// Moves `tab` to `panel`, before another one there or behind all;
    /// `None` where it is there.
    #[must_use]
    pub fn put(
        self,
        tab: &PanelTab,
        panel: PanelKind,
        before: Option<PanelTab>,
    ) -> Option<ViewCommand> {
        let tabs = self.of(panel);
        let now = tabs.iter().position(|known| known == tab);
        let stays = now.is_some_and(|now| tabs.get(now + 1) == before.as_ref());
        (!stays).then(|| ViewCommand::MovePanelTab { tab: tab.clone(), panel, before })
    }

    /// Whether the sidebar `panel` has room on a screen of this size with
    /// `tab` moved there.
    #[must_use]
    pub fn has_room(self, tab: &PanelTab, panel: PanelKind, screen: Rect) -> bool {
        let mut moved = self.view.clone();
        moved.move_tab(tab, panel, None);
        ScreenLayout::shell(screen, moved.panels().iter().copied()).panel(panel).is_some()
    }
}

#[cfg(test)]
mod tests {
    use PanelKind::{Left, Right};
    use PanelTab::{Database, Files, Git, Projects};
    use protocol::PluginId;

    use super::*;

    fn moved(command: Option<ViewCommand>) -> Option<(PanelKind, Option<PanelTab>)> {
        match command? {
            ViewCommand::MovePanelTab { panel, before, .. } => Some((panel, before)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_plugins_tab_shows_only_while_there_is_the_plugin() {
        let (mut view, plugins) = (View::default(), Plugins::default());
        let gone = PluginView { plugin: PluginId("gone".into()), view: "p".into() };
        let gone = PanelTab::Plugin(gone);
        view.show_tab(gone.clone());
        let seen = SeenTabs { view: &view, plugins: &plugins };
        assert_eq!(seen.of(Right), PanelTab::OWN[1..]);
        assert_eq!(seen.shown(Right), Some(Files));
        // Alone in its sidebar, it says that it is gone.
        view.move_tab(&Projects, Right, None);
        view.move_tab(&gone, Left, None);
        assert_eq!(SeenTabs { view: &view, plugins: &plugins }.shown(Left), Some(gone));
    }

    #[test]
    fn a_tab_put_where_it_is_does_not_move() {
        let (view, plugins) = (View::default(), Plugins::default());
        let seen = SeenTabs { view: &view, plugins: &plugins };
        assert_eq!(moved(seen.put(&Files, Right, Some(Git))), None);
        assert_eq!(moved(seen.put(&Database, Right, None)), None);
        assert_eq!(moved(seen.put(&Files, Right, None)), Some((Right, None)));
        assert_eq!(moved(seen.put(&Files, Left, None)), Some((Left, None)));
    }

    #[test]
    fn a_sidebar_without_room_is_no_place_to_move_to() {
        let (view, plugins) = (View::default(), Plugins::default());
        let seen = SeenTabs { view: &view, plugins: &plugins };
        let has_room = |tab, panel, width| seen.has_room(tab, panel, Rect::new(0, 0, width, 24));
        assert!(has_room(&Files, Right, 150));
        assert!(!has_room(&Files, Right, 60));
        // The left one is hidden then.
        assert!(has_room(&Projects, Right, 60));
    }
}
