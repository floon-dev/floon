//! The views of plugins this window shows, one in the tools panel and one
//! in a tab, and what those shown before last said: shown again, it is there
//! at once.

use std::{collections::BTreeMap, sync::Arc};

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
    panel: Option<PluginViewIn>,
    page: Option<PluginViewIn>,
    /// Whether the panel has the keys instead of the terminal.
    pub focused: bool,
}

impl PluginViews {
    /// Which show now; those to ask floon for, if they are others than
    /// before.
    pub fn follow(
        &mut self,
        panel: Option<PluginViewIn>,
        page: Option<PluginViewIn>,
    ) -> Option<Vec<PluginViewIn>> {
        if (&self.panel, &self.page) == (&panel, &page) {
            return None;
        }
        (self.panel, self.page) = (panel, page);
        self.now += 1;
        let mut shown: Vec<_> = [&self.panel, &self.page].into_iter().flatten().cloned().collect();
        shown.dedup();
        for view in &shown {
            self.viewers.entry(view.clone()).or_default().0 = self.now;
        }
        while self.viewers.len() > KEPT + shown.len() {
            let oldest = self.viewers.iter().min_by_key(|(_, (at, _))| *at);
            let Some(oldest) = oldest.map(|(view, _)| view.clone()) else { break };
            self.viewers.remove(&oldest);
        }
        Some(shown)
    }

    /// Which view shows at `spot`.
    #[must_use]
    pub fn at(&self, spot: PluginSpot) -> Option<&PluginViewIn> {
        match spot {
            PluginSpot::Panel => self.panel.as_ref(),
            PluginSpot::Page => self.page.as_ref(),
        }
    }

    /// The view at `spot`, as this window shows it.
    pub fn viewer(&mut self, spot: PluginSpot) -> Option<&mut PluginViewer> {
        let view = match spot {
            PluginSpot::Panel => self.panel.as_ref()?,
            PluginSpot::Page => self.page.as_ref()?,
        };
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
        [&self.panel, &self.page].into_iter().flatten().any(|shown| shown == view)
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

    /// Whether one that shows needs frames for its spinners.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        let shown = [&self.panel, &self.page].into_iter().flatten();
        shown.filter_map(|view| self.viewers.get(view)).any(|(_, viewer)| viewer.is_busy())
    }
}

#[test]
fn a_view_shown_again_still_has_what_it_said() {
    use model::{PluginId, PluginView, ProjectId};
    let project = ProjectId::new();
    let view = |name: String| PluginViewIn {
        view: PluginView { plugin: PluginId("p".into()), view: name },
        project,
        apart: None,
    };
    let (one, two) = (view("one".into()), view("two".into()));
    let mut views = PluginViews::default();
    assert_eq!(views.follow(Some(one.clone()), None), Some(vec![one.clone()]));
    assert_eq!(views.follow(Some(one.clone()), None), None, "nothing new to ask for");
    assert!(views.show(&one, Arc::new(PluginContent::Failed("no".into()))));
    assert_eq!(views.follow(Some(two.clone()), Some(two.clone())), Some(vec![two]));
    assert!(!views.show(&one, Arc::new(PluginContent::Failed("still".into()))));
    for other in 0..KEPT + 5 {
        views.follow(Some(view(format!("{other}"))), None);
    }
    assert_eq!(views.viewers.len(), KEPT + 1);
    assert!(!views.viewers.contains_key(&one), "the oldest goes");
}
