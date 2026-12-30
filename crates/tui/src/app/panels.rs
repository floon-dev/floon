//! What the user does with the panels of the sidebars: opening and closing
//! them, moving and resizing them, and which has the keys.

use std::time::Duration;

use model::{Panel, PanelPlace, PluginUse, ProjectId, SidebarSide, View};
use protocol::{Status, ViewCommand};
use ratatui::layout::Position;

use super::{App, Drag};
use crate::{
    actions::Action,
    geometry::ScreenLayout,
    hit::Hit,
    panels::{
        AreaId, SeenPanels,
        drop::landing,
        place::{PlacedArea, PlacedSidebar},
    },
    views::{
        panels::list::{self, PanelChoice},
        picker::{Choice, Picker},
        toast::{Toast, ToastKind},
    },
};

/// How long the way back is offered.
const UNDO_FOR: Duration = Duration::from_secs(8);

impl App {
    pub(super) fn panels(&self) -> SeenPanels<'_> {
        SeenPanels { workspace: &self.workspace, view: &self.view, plugins: &self.plugins }
    }

    /// How many agents wait for the user.
    pub(super) fn waiting(&self) -> usize {
        self.snapshot().panes_with(Status::NeedsInput).len()
    }

    /// Opens the `panel` the user chose, and gives it the keys.
    pub(super) fn choose_panel(&mut self, panel: Panel, place: Option<PanelPlace>) {
        if let Some(view) = panel.plugin() {
            self.remember_use(PluginUse::View(view.clone()));
        }
        self.put_panel(panel, place);
    }

    /// Opens `panel` where it is or fits best, and gives it the keys.
    pub(super) fn open_panel(&mut self, panel: Panel) {
        let place = self.panels().place_for(&panel, self.layout.middle().height);
        self.put_panel(panel, place);
    }

    /// The same in `project`, which the user goes to.
    pub(super) fn open_panel_in(&mut self, project: ProjectId, panel: Panel) {
        let mut view = View::clone(&self.view);
        let place = view.select_project(&self.workspace, project).ok().and_then(|()| {
            let there = SeenPanels { view: &view, ..self.panels() };
            there.place_for(&panel, self.layout.middle().height)
        });
        self.put_panel(panel, place);
    }

    fn put_panel(&mut self, panel: Panel, place: Option<PanelPlace>) {
        self.tools.focus_panel(&panel);
        let command = ViewCommand::OpenPanel { panel, place };
        self.showing = Some(self.engine.send(command.into()));
    }

    /// Takes the keys from a panel that is not on the screen laid out as
    /// `layout`, however that came: it was closed, its sidebar is folded or
    /// has no room. One that was asked for keeps them until it is there.
    pub(super) fn free_unseen_keys(&mut self, layout: &ScreenLayout) {
        if self.showing.is_some() {
            return;
        }
        let Some(focused) = self.tools.focused_panel() else { return };
        if !layout.areas().any(|area| area.panel == focused) {
            self.tools.focus(None);
        }
    }

    /// Shows or folds the sidebars `sides`: with several, folds them all if
    /// any is open, else opens those that have panels, or all where none
    /// has.
    pub(super) fn toggle_sidebars(&mut self, sides: &[SidebarSide]) {
        let open = !sides.iter().any(|side| self.panels().is_open(*side));
        let has_panels = |side: &SidebarSide| self.panels().areas(*side).next().is_some();
        let all = !open || !sides.iter().any(has_panels);
        let sides: Vec<_> = sides.iter().copied().filter(|side| all || has_panels(side)).collect();
        for side in sides {
            let command = ViewCommand::SetSidebar { side, open: Some(open), width: None };
            self.engine.send(command.into());
        }
    }

    /// An area, as it was last drawn.
    fn placed(&self, area: AreaId) -> Option<&PlacedArea> {
        self.layout.areas().find(|placed| placed.id == area)
    }

    /// Whether an area has one panel only: its name lists all, as there is
    /// no other tab to go to.
    pub(super) fn is_alone_in(&self, area: AreaId) -> bool {
        self.placed(area).is_some_and(|placed| placed.tabs.len() == 1)
    }

    /// The name of `panel`, where its area is drawn.
    pub(super) fn tab_of(&self, panel: &Panel) -> Option<Hit> {
        self.layout.areas().find_map(|area| {
            let index = area.tabs.iter().position(|tab| tab == panel)?;
            Some(Hit::PanelTab(area.id, index))
        })
    }

    /// Closes the panel that shows in an area.
    pub(super) fn close_panel_in(&mut self, area: AreaId) {
        self.close_panel(self.placed(area).map(|placed| placed.panel.clone()));
    }

    /// Closes the panel of a tab, whether it shows or not.
    pub(super) fn close_panel_tab(&mut self, area: AreaId, index: usize) {
        self.close_panel(self.placed(area).and_then(|placed| placed.tabs.get(index)).cloned());
    }

    fn close_panel(&mut self, panel: Option<Panel>) {
        if let Some(panel) = panel {
            self.engine.send(ViewCommand::ClosePanel { panel }.into());
        }
    }

    /// A press on the name of a panel: it shows, and moves if it is let go
    /// elsewhere. Of one alone in its area, letting go there lists all.
    pub(super) fn press_panel_tab(&mut self, area: AreaId, index: usize) {
        let Some(placed) = self.placed(area) else { return };
        let Some(panel) = placed.tabs.get(index).cloned() else { return };
        let (is_alone, shows) = (placed.tabs.len() == 1, placed.panel == panel);
        if !shows {
            self.put_panel(panel.clone(), None);
        } else if !is_alone {
            self.tools.focus_panel(&panel);
        }
        self.drag = Some(Drag::Panel { panel, area, from: self.pointer_at, moved: false });
    }

    /// Lets go of a panel dragged to where the pointer is.
    pub(super) fn drop_panel(&mut self, panel: Panel) {
        let landing = landing(self.pointer_at, &panel, &self.layout, self.panels(), &self.hits);
        if let Some(landing) = landing {
            let command = ViewCommand::OpenPanel { panel, place: Some(landing.place) };
            self.engine.send(command.into());
        }
    }

    /// Whether the panel the user drags is still there.
    pub(super) fn has_dragged_panel(&self, panel: &Panel) -> bool {
        self.panels().area_of(panel).is_some()
    }

    /// Holds the line below an area at `row`: its own bottom border, or the
    /// top one of the next.
    pub(super) fn press_area_edge(&mut self, area: AreaId, row: u16) {
        let Some(sidebar) = self.layout.sidebar(area.side) else { return };
        let Some(upper) = sidebar.areas.iter().find(|placed| placed.id == area) else { return };
        let below = (row + 1).saturating_sub(upper.card.bottom());
        self.drag = Some(Drag::AreaEdge { sidebar: sidebar.clone(), area, below });
    }

    /// Makes a sidebar, as it was when its edge was grabbed, as wide as the
    /// edge at `column` says.
    pub(super) fn drag_sidebar_edge(&mut self, sidebar: &PlacedSidebar, column: u16) {
        let (side, card) = (sidebar.side, sidebar.card);
        let width = match side {
            SidebarSide::Left => column.saturating_sub(card.x),
            SidebarSide::Right => card.right().saturating_sub(column + 1),
        };
        let resize = ViewCommand::SetSidebar { side, open: None, width: Some(width) };
        self.engine.send(resize.into());
    }

    /// Moves the line below `area` to `row`, in a sidebar as it was when the
    /// line was grabbed.
    pub(super) fn drag_area_edge(&mut self, sidebar: &PlacedSidebar, area: AreaId, row: u16) {
        if let Some(areas) = sidebar.with_line_at(area, row) {
            self.engine.send(ViewCommand::ResizePanels { areas }.into());
        }
    }

    /// Lists all panels below the names in an area, to open another there or
    /// below it.
    pub(super) fn list_panels_in(&mut self, area: AreaId) {
        let Some(placed) = self.placed(area) else { return };
        let (panel, card) = (placed.panel.clone(), placed.card);
        let at = Position::new(card.x + 2, card.y + 1);
        self.list_panels(at, card.width, area.side, Some(panel));
    }

    /// Lists all panels, to open one in an empty sidebar.
    pub(super) fn list_panels_for(&mut self, side: SidebarSide) {
        let Some(card) = self.layout.sidebar(side).map(|sidebar| sidebar.card) else { return };
        let below = self.below(Hit::OpenPanel(side), 0);
        self.list_panels(Position::new(card.x + 2, below.y), card.width, side, None);
    }

    /// Lists them at `at`, within a sidebar of `width` columns: its frame
    /// stays in sight.
    fn list_panels(&mut self, at: Position, width: u16, side: SidebarSide, from: Option<Panel>) {
        let has_room = self.panels().fits_another(None, side, self.layout.middle().height);
        let has_others = self.workspace.projects.len() > 1;
        let choice = PanelChoice { at, side, from, has_room, has_others };
        let width = width.saturating_sub(4).max(list::MIN_WIDTH);
        self.picker = Some(Picker::panels(choice, width, &self.view_context()));
        self.clamp_picker();
    }

    /// Gives every project the panels that show here. It says so with a way
    /// back, as it changes projects the user does not see.
    pub(super) fn use_panels_everywhere(&mut self) {
        self.engine.send(ViewCommand::UsePanelsEverywhere.into());
        let undo = Action::Command(ViewCommand::BringBackPanels.into());
        let toast = Toast::new("All projects use this layout now", ToastKind::Info);
        self.toasts.push(toast.with_button("Undo", undo).lasting(UNDO_FOR));
    }

    /// Opens the panel of the row at `index` of that list in an area of its
    /// own, where it has a place.
    pub(super) fn add_listed_panel(&mut self, index: usize) {
        let chosen = {
            let ctx = self.view_context();
            let Some(picker) = &self.picker else { return };
            let Choice::Panels(choice) = &picker.of else { return };
            picker.panel_at(index, &ctx).and_then(|panel| {
                let place = Some(choice.new_area(&panel, &ctx)?);
                Some((panel, place))
            })
        };
        if let Some((panel, place)) = chosen {
            self.picker = None;
            self.choose_panel(panel, place);
        }
    }
}
