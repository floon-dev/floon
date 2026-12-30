//! Where a dragged panel goes when it is let go.

use model::{Panel, PanelPlace, SidebarSide};
use ratatui::layout::{Position, Rect};

use super::{
    SeenPanels,
    place::{PlacedArea, has_room},
};
use crate::{
    geometry::{ScreenLayout, card_inner},
    hit::{Hit, HitMap},
};

/// How far from the window's edge a panel can be let go for a folded
/// sidebar, at most: its rail is narrow.
const REACH: u16 = 24;

/// Where a panel goes if it is let go now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landing {
    pub side: SidebarSide,
    pub place: PanelPlace,
    pub mark: Mark,
}

/// What shows where a panel goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// What it takes: a frame's inside, or half of that; or a rail.
    Room(Rect),
    /// Between two names, or beside the last one.
    Between(Position),
}

/// Where a panel is let go for a folded sidebar, which it opens: the rail,
/// and some way beside it. `None` where the sidebar shows, or has no room.
#[must_use]
pub fn reach(
    side: SidebarSide,
    panel: &Panel,
    layout: &ScreenLayout,
    seen: SeenPanels<'_>,
) -> Option<Rect> {
    let rail = layout.rail(side)?.area;
    if !has_room(layout.middle(), side, panel, seen) {
        return None;
    }
    let width = REACH.min(layout.screen().width / 3).max(rail.width);
    let x = match side {
        SidebarSide::Left => rail.x,
        SidebarSide::Right => rail.right().saturating_sub(width),
    };
    Some(Rect { x, width, ..rail })
}

/// Where `panel` goes when it is let go at `at`; `None` where that changes
/// nothing. The names of the tabs are where `hits` has them.
#[must_use]
pub fn landing(
    at: Position,
    panel: &Panel,
    layout: &ScreenLayout,
    seen: SeenPanels<'_>,
    hits: &HitMap,
) -> Option<Landing> {
    // Over the waiting agents, it goes to the bottom of the panels.
    let inbox = layout.inbox.filter(|inbox| inbox.contains(at));
    let at = inbox.map_or(at, |inbox| Position { y: inbox.y.saturating_sub(1), ..at });
    if let Some(sidebar) = layout.sidebars.iter().find(|sidebar| sidebar.card.contains(at)) {
        let Some(area) = sidebar.areas.iter().find(|area| area.card.contains(at)) else {
            // It has none yet.
            let side = sidebar.side;
            let mark = Mark::Room(card_inner(sidebar.card));
            return Some(Landing { side, place: seen.new_area(side, 0), mark });
        };
        return if at.y == area.card.y {
            among(at, area, panel, hits)
        } else {
            over(at, area, panel, layout, seen)
        };
    }
    let reaches = |side: &SidebarSide| {
        reach(*side, panel, layout, seen).is_some_and(|area| area.contains(at))
    };
    let side = SidebarSide::ALL.into_iter().find(reaches)?;
    let mark = Mark::Room(layout.rail(side)?.area);
    // Folded, it may have panels all the same.
    Some(Landing { side, place: seen.new_area(side, usize::MAX), mark })
}

/// On the top line of `area`: a tab where it is let go among the others.
/// Those without room for their name have no place there.
fn among(at: Position, area: &PlacedArea, panel: &Panel, hits: &HitMap) -> Option<Landing> {
    let name = |index| hits.area_of(Hit::PanelTab(area.id, index));
    let names = area.tabs.iter().enumerate().filter_map(|(index, tab)| Some((tab, name(index)?)));
    let names: Vec<_> = names.collect();
    let next = names.iter().position(|(_, name)| at.x < name.x + name.width / 2);
    let next = next.unwrap_or(names.len());
    let before = next.checked_sub(1).and_then(|last| names.get(last));
    let after = names.get(next);
    // Beside itself, it is there already.
    if [before, after].into_iter().flatten().any(|(tab, _)| *tab == panel) {
        return None;
    }
    let (place, x) = match (after, before) {
        (Some((tab, name)), None) => (PanelPlace::TabBefore((*tab).clone()), name.x),
        (_, Some((tab, name))) => {
            let x = name.right().saturating_sub(u16::from(after.is_none()));
            (PanelPlace::TabAfter((*tab).clone()), x)
        }
        (None, None) => return None,
    };
    let mark = Mark::Between(Position::new(x, area.card.y));
    Some(Landing { side: area.id.side, place, mark })
}

/// Over the rest of `area`: an area above it in its upper third, one below
/// it in the lower one, and a tab of it between them.
fn over(
    at: Position,
    area: &PlacedArea,
    panel: &Panel,
    layout: &ScreenLayout,
    seen: SeenPanels<'_>,
) -> Option<Landing> {
    let (side, card) = (area.id.side, area.card);
    let third = card.height / 3;
    let row = at.y - card.y;
    let fits = seen.fits_another(Some(panel), side, layout.middle().height);
    let inner = card_inner(card);
    let half = inner.height / 2;
    let index = seen.areas(side).position(|other| other.id == area.id)?;
    let (index, mark) = if fits && row < third {
        (index, Rect { height: half, ..inner })
    } else if fits && row >= card.height - third {
        (index + 1, Rect { y: inner.y + half, height: inner.height - half, ..inner })
    } else {
        let place = seen.last_tab(&area.panel).filter(|_| !area.tabs.contains(panel))?;
        return Some(Landing { side, place, mark: Mark::Room(inner) });
    };
    // In an area of its own, it is above and below that already.
    let own = seen.areas(side).position(|other| other.has_only(panel));
    let stays = own.is_some_and(|own| index == own || index == own + 1);
    let place = seen.new_area(side, index);
    (!stays).then_some(Landing { side, place, mark: Mark::Room(mark) })
}

#[cfg(test)]
mod tests {
    use Panel::{Database, Files, Git, Projects};
    use SidebarSide::{Left, Right};
    use protocol::Plugins;

    use super::{super::tests::with, *};

    /// Lets go of `panel` in a window of this size, with the areas `right`
    /// on the right, and the names of their tabs ten columns apart.
    fn drop_among(
        size: (u16, u16),
        right: &[&[Panel]],
        panel: &Panel,
        at: (u16, u16),
    ) -> Option<(PanelPlace, Mark)> {
        let firsts: Vec<_> = right.iter().map(|tabs| tabs[0].clone()).collect();
        let ((workspace, mut view), plugins) = (with(&firsts), Plugins::default());
        for tabs in right {
            for pair in tabs.windows(2) {
                let place = PanelPlace::TabAfter(pair[0].clone());
                view.open_panel(&workspace, pair[1].clone(), Some(place));
            }
        }
        let seen = SeenPanels { workspace: &workspace, view: &view, plugins: &plugins };
        let layout = ScreenLayout::shell(Rect::new(0, 0, size.0, size.1), seen, 0);
        let mut hits = HitMap::default();
        for area in layout.areas() {
            for (index, x) in (0..area.tabs.len()).zip((area.card.x + 1..).step_by(10)) {
                hits.add(Rect::new(x, area.card.y, 9, 1), Hit::PanelTab(area.id, index));
            }
        }
        let landing = landing(at.into(), panel, &layout, seen, &hits)?;
        Some((landing.place, landing.mark))
    }

    /// The same with Files above Git.
    fn drop_in(size: (u16, u16), panel: &Panel, at: (u16, u16)) -> Option<(PanelPlace, Mark)> {
        drop_among(size, &[&[Files], &[Git]], panel, at)
    }

    fn own(side: SidebarSide, above: Option<Panel>) -> PanelPlace {
        PanelPlace::NewArea { side, above }
    }

    #[test]
    fn an_area_has_a_place_above_it_below_it_and_among_its_tabs() {
        // Files is in rows 1 to 18, Git in rows 19 to 36.
        let place = |panel, row| drop_in((120, 38), panel, (100, row));
        let above = place(&Database, 2).unwrap();
        assert_eq!(above, (own(Right, Some(Files)), Mark::Room(Rect::new(82, 2, 36, 8))));
        let tab = place(&Database, 10).unwrap();
        assert_eq!(tab, (PanelPlace::TabAfter(Files), Mark::Room(Rect::new(82, 2, 36, 16))));
        // Between the two is the same place from both sides.
        assert_eq!(place(&Database, 17).unwrap().0, own(Right, Some(Git)));
        assert_eq!(place(&Database, 20).unwrap().0, own(Right, Some(Git)));
        assert_eq!(place(&Database, 36).unwrap().0, own(Right, None));
    }

    #[test]
    fn on_the_names_it_goes_between_them() {
        // Files is in columns 82 to 90, Git in 92 to 100.
        let tabs: &[&[Panel]] = &[&[Files, Git]];
        let place = |panel, column| drop_among((120, 38), tabs, panel, (column, 1));
        let between = |x| Mark::Between(Position::new(x, 1));
        assert_eq!(place(&Database, 82), Some((PanelPlace::TabBefore(Files), between(82))));
        for column in [89, 91, 94] {
            assert_eq!(place(&Database, column), Some((PanelPlace::TabAfter(Files), between(91))));
        }
        for column in [98, 116] {
            assert_eq!(place(&Database, column), Some((PanelPlace::TabAfter(Git), between(100))));
        }
        // The order changes; beside itself it stays.
        assert_eq!(place(&Git, 82).unwrap().0, PanelPlace::TabBefore(Files));
        assert_eq!(place(&Files, 99).unwrap().0, PanelPlace::TabAfter(Git));
        assert_eq!((place(&Git, 90), place(&Git, 99), place(&Files, 82)), (None, None, None));
    }

    #[test]
    fn a_tab_leaves_its_area_for_one_above_or_below() {
        let tabs: &[&[Panel]] = &[&[Files, Git], &[Database]];
        let place =
            |panel, row| drop_among((120, 38), tabs, panel, (100, row)).map(|(place, _)| place);
        // Files does not show: Git does.
        assert_eq!(place(&Files, 4), Some(own(Right, Some(Git))));
        assert_eq!(place(&Git, 4), Some(own(Right, Some(Git))));
        assert_eq!(place(&Git, 10), None);
        assert_eq!(place(&Git, 16), Some(own(Right, Some(Database))));
        // Without room for a third area, only among the others.
        let small = |row| drop_among((120, 14), tabs, &Git, (100, row)).map(|(place, _)| place);
        assert_eq!((small(2), small(10)), (None, Some(PanelPlace::TabAfter(Database))));
    }

    #[test]
    fn over_the_waiting_agents_it_goes_below_the_panels() {
        // They are in rows 34 to 36, the projects above them.
        let place = |row| drop_in((120, 38), &Git, (10, row)).map(|(place, _)| place);
        assert_eq!(place(33), Some(own(Left, None)));
        assert_eq!(place(35), Some(own(Left, None)));
    }

    #[test]
    fn where_it_is_already_nothing_happens() {
        let place = |panel, row| drop_in((120, 38), panel, (100, row)).map(|(place, _)| place);
        assert_eq!(place(&Files, 5), None);
        assert_eq!(place(&Files, 20), None);
        assert_eq!(place(&Git, 17), None);
        assert_eq!(place(&Files, 28), Some(PanelPlace::TabAfter(Git)));
        assert_eq!(place(&Files, 36), Some(own(Right, None)));
        assert_eq!(place(&Git, 2), Some(own(Right, Some(Files))));
        assert_eq!(drop_in((120, 38), &Git, (60, 10)), None, "over the terminals");
    }

    #[test]
    fn without_room_for_another_area_it_is_a_tab() {
        // Twelve rows have room for two areas.
        let place = |panel, row| drop_in((120, 14), panel, (100, row)).map(|(place, _)| place);
        assert_eq!(place(&Database, 2), Some(PanelPlace::TabAfter(Files)));
        assert_eq!(place(&Projects, 12), Some(PanelPlace::TabAfter(Git)));
        // Those that are there only change their order.
        assert_eq!(place(&Git, 2), Some(own(Right, Some(Files))));
    }

    #[test]
    fn an_empty_sidebar_takes_it_anywhere() {
        let (workspace, mut view) = with(&[]);
        let plugins = Plugins::default();
        let at = |view: &model::View, x, y| {
            let seen = SeenPanels { workspace: &workspace, view, plugins: &plugins };
            let layout = ScreenLayout::shell(Rect::new(0, 0, 120, 38), seen, 0);
            landing(Position::new(x, y), &Projects, &layout, seen, &HitMap::default())
        };
        // Folded, some way beside its rail too.
        for x in [117, 100] {
            let landing = at(&view, x, 20).unwrap();
            let is_rail = matches!(landing.mark, Mark::Room(Rect { width: 3, .. }));
            assert!(landing.place == own(Right, None) && is_rail);
        }
        assert_eq!(at(&view, 80, 20), None);
        view.set_sidebar_open(&workspace, Right, true);
        let landing = at(&view, 90, 20).unwrap();
        let mark = Mark::Room(Rect::new(82, 2, 36, 34));
        assert_eq!((landing.place, landing.mark), (own(Right, None), mark));
        assert_eq!(at(&view, 5, 20), None, "{Left:?} is where it is");
    }
}
