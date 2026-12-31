//! The views of plugins this window shows, the panels in the sidebars and
//! one in a tab, and what those shown before last said: shown again, it is there
//! at once.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use model::PluginView;
use protocol::{PluginContent, PluginViewIn};
use ratatui::layout::Position;

use crate::{hit::PluginSpot, views::plugin_view::PluginViewer};

/// How many views are kept that do not show.
const KEPT: usize = 32;

#[derive(Debug, Default)]
pub struct PluginViews {
    /// Each with when it last showed.
    viewers: BTreeMap<PluginViewIn, (u64, PluginViewer)>,
    /// Counts what showed.
    now: u64,
    shown: BTreeMap<PluginSpot, PluginViewIn>,
    /// The panel that has the keys instead of the terminal.
    pub focused: Option<PluginView>,
}

impl PluginViews {
    /// Which show now; those to ask floon for, if they are others than
    /// before.
    pub fn follow(
        &mut self,
        shown: BTreeMap<PluginSpot, PluginViewIn>,
    ) -> Option<Vec<PluginViewIn>> {
        if self.shown == shown {
            return None;
        }
        self.shown = shown;
        self.now += 1;
        let shown: BTreeSet<_> = self.shown.values().cloned().collect();
        for view in &shown {
            self.viewers.entry(view.clone()).or_default().0 = self.now;
        }
        while self.viewers.len() > KEPT + shown.len() {
            let oldest = self.viewers.iter().min_by_key(|(_, (at, _))| *at);
            let Some(oldest) = oldest.map(|(view, _)| view.clone()) else { break };
            self.viewers.remove(&oldest);
        }
        Some(shown.into_iter().collect())
    }

    /// Which view shows at `spot`.
    #[must_use]
    pub fn at(&self, spot: PluginSpot) -> Option<&PluginViewIn> {
        self.shown.get(&spot)
    }

    /// Where the panel that has the keys shows.
    #[must_use]
    pub fn focused_spot(&self) -> Option<PluginSpot> {
        let focused = self.focused.as_ref()?;
        let is_it = |(spot, at): &(&PluginSpot, &PluginViewIn)| {
            matches!(spot, PluginSpot::Panel(_)) && at.view == *focused
        };
        self.shown.iter().find(is_it).map(|(spot, _)| *spot)
    }

    /// The view at `spot`, as this window shows it.
    pub fn viewer(&mut self, spot: PluginSpot) -> Option<&mut PluginViewer> {
        let view = self.shown.get(&spot)?;
        self.viewers.get_mut(view).map(|(_, viewer)| viewer)
    }

    /// The same, to look at it only.
    #[must_use]
    pub fn shown(&self, spot: PluginSpot) -> Option<&PluginViewer> {
        self.viewers.get(self.at(spot)?).map(|(_, viewer)| viewer)
    }

    /// Where the cursor of the field at `spot` is, while the user types.
    #[must_use]
    pub fn cursor(&self, spot: PluginSpot) -> Option<Position> {
        self.shown(spot)?.cursor
    }

    /// The viewer of `view`, whether it shows or not.
    pub fn of(&mut self, view: &PluginViewIn) -> Option<&mut PluginViewer> {
        self.viewers.get_mut(view).map(|(_, viewer)| viewer)
    }

    /// `view` shows something else now; whether it is on screen.
    pub fn show(&mut self, view: &PluginViewIn, content: Arc<PluginContent>) -> bool {
        if let Some((_, viewer)) = self.viewers.get_mut(view) {
            viewer.show(content);
        }
        self.shown.values().any(|shown| shown == view)
    }

    /// What was chosen in `view` is on its way.
    pub fn acts(&mut self, view: &PluginViewIn) {
        if let Some((_, viewer)) = self.viewers.get_mut(view) {
            viewer.acts();
        }
    }

    /// What was chosen in `view` is done.
    pub fn acted(&mut self, view: &PluginViewIn) {
        if let Some((_, viewer)) = self.viewers.get_mut(view) {
            viewer.acted();
        }
    }

    /// No menu is open any more for lines of a text.
    pub fn unmark(&mut self) {
        self.viewers.values_mut().for_each(|(_, viewer)| viewer.unmark());
    }

    /// Whether one that shows needs frames for its spinners.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.shown
            .values()
            .filter_map(|view| self.viewers.get(view))
            .any(|(_, viewer)| viewer.is_busy())
    }
}

#[test]
fn a_view_shown_again_still_has_what_it_said() {
    use crate::panels::AreaId;
    use model::{PluginId, ProjectId, SidebarSide};
    let project = ProjectId::new();
    let view = |name: String| PluginViewIn {
        view: PluginView { plugin: PluginId("p".into()), view: name },
        project,
        apart: None,
    };
    let (one, two) = (view("one".into()), view("two".into()));
    let mut views = PluginViews::default();
    let panel = PluginSpot::Panel(AreaId { side: SidebarSide::Right, index: 0 });
    let only = |view: &PluginViewIn| BTreeMap::from([(panel, view.clone())]);
    assert_eq!(views.follow(only(&one)), Some(vec![one.clone()]));
    assert_eq!(views.follow(only(&one)), None, "nothing new to ask for");
    assert!(views.show(&one, Arc::new(PluginContent::Failed("no".into()))));
    let both = BTreeMap::from([(panel, two.clone()), (PluginSpot::Page, two.clone())]);
    assert_eq!(views.follow(both), Some(vec![two]));
    assert!(!views.show(&one, Arc::new(PluginContent::Failed("still".into()))));
    for other in 0..KEPT + 5 {
        views.follow(only(&view(format!("{other}"))));
    }
    assert_eq!(views.viewers.len(), KEPT + 1);
    assert!(!views.viewers.contains_key(&one), "the oldest goes");
}
