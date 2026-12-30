//! What the sidebars have, as the user opens, moves and closes panels.

use std::path::PathBuf;

use Panel::{Database, Files, Git, Projects};
use SidebarSide::{Left, Right};

use crate::{
    AreaHeight, Panel, PanelPlace, PluginId, PluginView, ProjectId, SidebarSide, View, Workspace,
};

struct Window {
    workspace: Workspace,
    view: View,
}

impl Window {
    /// With two projects, in the first of them.
    fn new() -> Self {
        let mut workspace = Workspace::default();
        for name in ["/one", "/two"] {
            workspace.add_project(None, PathBuf::from(name));
        }
        let mut window = Self { workspace, view: View::default() };
        window.go(0);
        window
    }

    fn project(&self, index: usize) -> ProjectId {
        self.workspace.projects[index].id
    }

    fn go(&mut self, index: usize) {
        self.view.select_project(&self.workspace, self.project(index)).unwrap();
    }

    fn open(&mut self, panel: Panel, place: impl Into<Option<PanelPlace>>) {
        self.view.open_panel(&self.workspace, panel, place.into());
    }

    fn close(&mut self, panel: &Panel) {
        self.view.close_panel(&self.workspace, panel);
    }

    /// The tabs of each area of a sidebar, and which of them shows.
    fn areas(&self, side: SidebarSide) -> Vec<(Vec<Panel>, usize)> {
        let areas = self.view.arrangement(&self.workspace).areas(side);
        areas.iter().map(|area| (area.tabs().to_vec(), area.shown())).collect()
    }

    /// Its panels, where every area has one.
    fn panels(&self, side: SidebarSide) -> Vec<Panel> {
        let only = |(tabs, _): (Vec<Panel>, usize)| {
            let [panel] = <[Panel; 1]>::try_from(tabs).expect("an area with several tabs");
            panel
        };
        self.areas(side).into_iter().map(only).collect()
    }

    fn heights(&self, side: SidebarSide) -> Vec<u16> {
        let areas = self.view.arrangement(&self.workspace).areas(side);
        areas.iter().map(crate::Area::height).collect()
    }

    fn open_sides(&self) -> [bool; 2] {
        SidebarSide::ALL.map(|side| self.view.is_open(&self.workspace, side))
    }

    fn fold(&mut self, side: SidebarSide) {
        self.view.set_sidebar_open(&self.workspace, side, false);
    }

    /// Whether the program in the tab shown wants all the room.
    fn set_wide(&mut self) {
        let pane = self.view.focused_pane(&self.workspace).unwrap();
        self.workspace.widen_pane(pane).unwrap();
    }

    /// Read again, as from the saved state.
    fn read_again(&mut self) {
        let json = serde_json::to_string(&self.view).unwrap();
        self.view = serde_json::from_str(&json).unwrap();
    }
}

fn new_area(side: SidebarSide, above: Option<Panel>) -> PanelPlace {
    PanelPlace::NewArea { side, above }
}

fn plugin(id: &str) -> Panel {
    Panel::Plugin(PluginView { plugin: PluginId(id.into()), view: "panel".into() })
}

fn before(panel: Panel) -> PanelPlace {
    PanelPlace::TabBefore(panel)
}

fn after(panel: Panel) -> PanelPlace {
    PanelPlace::TabAfter(panel)
}

fn area(panel: Panel, height: u16) -> AreaHeight {
    AreaHeight { panel, height }
}

#[test]
fn at_first_there_are_the_projects_and_the_files() {
    let window = Window::new();
    assert_eq!((window.panels(Left), window.panels(Right)), (vec![Projects], vec![Files]));
    assert_eq!(window.open_sides(), [true, true]);
}

#[test]
fn a_panel_opens_in_an_area_of_its_own() {
    let mut window = Window::new();
    window.open(Git, new_area(Right, None));
    window.open(Database, new_area(Right, Some(Files)));
    assert_eq!(window.panels(Right), [Database, Files, Git]);
    // Without a place it comes last on the right, unless it is there.
    window.open(plugin("ci"), None);
    window.open(Files, None);
    window.open(Projects, None);
    assert_eq!(window.panels(Right), [Database, Files, Git, plugin("ci")]);
    assert_eq!(window.panels(Left), [Projects]);
    // Moved there, it leaves the area it had.
    window.open(Projects, new_area(Right, Some(Git)));
    assert_eq!(window.panels(Right), [Database, Files, Projects, Git, plugin("ci")]);
    // Where it is already, nothing moves.
    for place in [new_area(Right, Some(Projects)), new_area(Right, Some(Git))] {
        window.open(Projects, place);
        assert_eq!(window.panels(Right), [Database, Files, Projects, Git, plugin("ci")]);
    }
}

#[test]
fn a_panel_opens_as_a_tab_and_shows() {
    let mut window = Window::new();
    window.open(Git, after(Files));
    window.open(Database, before(Files));
    window.open(plugin("ci"), after(Git));
    let tabs = vec![Database, Files, Git, plugin("ci")];
    assert_eq!(window.areas(Right), [(tabs.clone(), 3)]);
    // One that is there shows where it is.
    window.open(Files, None);
    assert_eq!(window.areas(Right), [(tabs, 1)]);
    // Another place among them.
    window.open(Database, after(Git));
    assert_eq!(window.areas(Right), [(vec![Files, Git, Database, plugin("ci")], 2)]);
    window.open(plugin("ci"), before(Files));
    assert_eq!(window.areas(Right), [(vec![plugin("ci"), Files, Git, Database], 0)]);
    window.open(Git, after(Git));
    assert_eq!(window.areas(Right), [(vec![plugin("ci"), Files, Git, Database], 2)]);
}

#[test]
fn a_tab_moves_to_another_area_and_out_into_its_own() {
    let mut window = Window::new();
    window.open(Git, after(Files));
    window.open(Database, after(Git));
    // The next one shows where it was; the area stays.
    window.open(Git, after(Projects));
    assert_eq!(window.areas(Left), [(vec![Projects, Git], 1)]);
    assert_eq!(window.areas(Right), [(vec![Files, Database], 1)]);
    // Above and below the area it is in.
    window.open(Database, new_area(Right, Some(Database)));
    assert_eq!(window.panels(Right), [Database, Files]);
    window.open(Git, new_area(Left, None));
    assert_eq!(window.panels(Left), [Projects, Git]);
    // The last one takes its area along.
    window.open(Files, before(Database));
    assert_eq!(window.areas(Right), [(vec![Files, Database], 0)]);
    window.open(Projects, after(Git));
    assert_eq!(window.areas(Left), [(vec![Git, Projects], 1)]);
}

#[test]
fn a_neighbour_shows_when_a_tab_closes() {
    let mut window = Window::new();
    for panel in [Git, Database, plugin("ci")] {
        window.open(panel.clone(), None);
        window.open(panel, after(Files));
    }
    assert_eq!(window.areas(Right), [(vec![Files, plugin("ci"), Database, Git], 1)]);
    window.close(&plugin("ci"));
    assert_eq!(window.areas(Right), [(vec![Files, Database, Git], 1)]);
    // One that does not show closes behind the one that does.
    window.close(&Files);
    assert_eq!(window.areas(Right), [(vec![Database, Git], 0)]);
    window.open(Git, None);
    window.close(&Git);
    assert_eq!(window.areas(Right), [(vec![Database], 0)]);
    window.close(&Database);
    assert_eq!((window.areas(Right), window.open_sides()), (vec![], [true, false]));
}

#[test]
fn a_place_that_is_gone_meanwhile_is_no_problem() {
    let mut window = Window::new();
    window.open(Git, after(Database));
    assert_eq!(window.panels(Right), [Files, Git]);
    window.open(Files, before(Database));
    window.open(plugin("ci"), new_area(Left, Some(Database)));
    window.open(plugin("logs"), new_area(Left, Some(Git)));
    assert_eq!(
        (window.panels(Left), window.panels(Right)),
        (vec![Projects, plugin("ci"), plugin("logs")], vec![Files, Git])
    );
    window.close(&Database);
}

#[test]
fn every_panel_can_close_and_an_empty_sidebar_folds() {
    let mut window = Window::new();
    window.close(&Files);
    window.close(&Projects);
    assert_eq!((window.panels(Left), window.panels(Right)), (vec![], vec![]));
    assert_eq!(window.open_sides(), [false, false]);
    // It opens all the same, also with something in it.
    window.view.set_sidebar_open(&window.workspace, Left, true);
    assert_eq!(window.open_sides(), [true, false]);
    window.open(Git, new_area(Right, None));
    assert_eq!(window.open_sides(), [true, true]);
    // The next time floon starts, an empty one is not in the way.
    window.view.fold_empty_sidebars();
    assert_eq!(window.open_sides(), [false, true]);
}

#[test]
fn moving_the_last_panel_away_folds_its_sidebar() {
    let mut window = Window::new();
    window.open(Projects, new_area(Right, None));
    assert_eq!(window.open_sides(), [false, true]);
    window.fold(Right);
    // What opens shows, wherever it is.
    window.open(Files, None);
    assert_eq!(window.open_sides(), [false, true]);
}

#[test]
fn an_area_keeps_its_height_among_the_same_others() {
    let mut window = Window::new();
    window.open(Git, None);
    window.view.resize_panels(&window.workspace, &[area(Files, 30), area(Git, 10)]);
    window.open(Git, new_area(Right, Some(Files)));
    assert_eq!((window.panels(Right), window.heights(Right)), (vec![Git, Files], vec![10, 30]));
    // A new one is as high as the others are on average.
    window.open(Database, None);
    assert_eq!(window.heights(Right), [10, 30, 20]);
    // Tabs share one, whichever of them is named.
    window.open(plugin("ci"), after(Git));
    window.view.resize_panels(&window.workspace, &[area(Git, 12)]);
    assert_eq!(window.heights(Right), [12, 30, 20]);
    window.close(&plugin("ci"));
    // Never nothing at all.
    window.view.resize_panels(&window.workspace, &[area(Files, 0), area(Projects, 7)]);
    assert_eq!((window.heights(Right), window.heights(Left)), (vec![12, 1, 20], vec![7]));
}

#[test]
fn each_project_has_its_own_panels() {
    let mut window = Window::new();
    window.open(Git, None);
    // One the user was not in before starts with what shows.
    window.go(1);
    assert_eq!(window.panels(Right), [Files, Git]);
    window.close(&Files);
    window.close(&Projects);
    window.view.resize_panels(&window.workspace, &[area(Git, 7)]);
    window.open(Database, after(Git));
    window.open(Git, None);
    window.go(0);
    assert_eq!((window.panels(Left), window.panels(Right)), (vec![Projects], vec![Files, Git]));
    window.fold(Right);
    window.read_again();
    window.go(1);
    // Also which tab shows.
    assert_eq!(
        (window.panels(Left), window.areas(Right)),
        (vec![], vec![(vec![Git, Database], 0)])
    );
    assert_eq!((window.open_sides(), window.heights(Right)), ([false, true], vec![7]));
    window.go(0);
    assert_eq!(window.open_sides(), [true, false]);
}

#[test]
fn a_project_looked_at_once_does_not_follow_the_others() {
    let mut window = Window::new();
    window.go(1);
    window.close(&Files);
    window.go(0);
    assert_eq!(window.panels(Right), [Files]);
}

#[test]
fn the_width_is_the_same_in_every_project_and_within_reason() {
    let mut window = Window::new();
    window.view.set_sidebar_width(Left, 40);
    window.view.set_sidebar_width(Right, 500);
    window.go(1);
    let widths = SidebarSide::ALL.map(|side| window.view.sidebar_width(side));
    assert_eq!(widths, [40, crate::Sidebars::MAX_WIDTH]);
}

#[test]
fn a_removed_project_leaves_nothing_behind() {
    let mut window = Window::new();
    window.go(1);
    let before = window.workspace.clone();
    window.close(&Files);
    window.workspace.remove_project(window.project(1)).unwrap();
    window.view.follow(&before, &window.workspace);
    // The one that shows now is as it was left.
    assert_eq!(window.panels(Right), [Files]);
    let saved = serde_json::to_value(&window.view).unwrap();
    assert_eq!(saved["sidebars"]["by_project"].as_object().unwrap().len(), 1);
}

#[test]
fn a_removed_plugin_closes_its_panels_everywhere() {
    let mut window = Window::new();
    let gone = |id: &PluginId| id.0 == "ci";
    window.open(plugin("ci"), before(Projects));
    window.close(&Projects);
    window.open(plugin("logs"), None);
    window.go(1);
    window.open(plugin("ci"), before(Files));
    assert!(window.view.names_plugins());
    window.view.forget_plugins(gone);
    assert_eq!((window.panels(Left), window.panels(Right)), (vec![], vec![Files, plugin("logs")]));
    assert_eq!(window.open_sides(), [false, true]);
    window.go(0);
    assert_eq!((window.panels(Left), window.panels(Right)), (vec![], vec![Files, plugin("logs")]));
    window.view.forget_plugins(|_| true);
    assert!(!window.view.names_plugins());
}

#[test]
fn all_projects_can_get_what_one_has() {
    let mut window = Window::new();
    let third = window.workspace.add_project(None, PathBuf::from("/three"));
    window.go(1);
    window.open(Database, after(Files));
    window.go(0);
    window.open(Git, after(Files));
    window.fold(Left);
    let shared = window.view.arrangement(&window.workspace).clone();
    window.view.use_panels_everywhere(&window.workspace);
    // Again, by mistake: what was there before is still known.
    window.view.use_panels_everywhere(&window.workspace);
    window.go(1);
    assert_eq!(*window.view.arrangement(&window.workspace), shared);
    // One changes on its own again, and one never seen has it too.
    window.close(&Git);
    window.view.select_project(&window.workspace, third).unwrap();
    assert_eq!(*window.view.arrangement(&window.workspace), shared);
    window.view.bring_back_panels(&window.workspace);
    window.go(1);
    assert_eq!(window.areas(Right), [(vec![Files, Database], 1)]);
    assert_eq!(window.open_sides(), [true, true]);
    window.go(0);
    assert_eq!(*window.view.arrangement(&window.workspace), shared);
    // There is nothing more to bring back.
    let before = window.view.clone();
    window.view.bring_back_panels(&window.workspace);
    assert_eq!(window.view, before);
}

#[test]
fn a_removed_project_does_not_come_back() {
    let mut window = Window::new();
    window.go(1);
    window.go(0);
    window.open(Git, after(Files));
    window.view.use_panels_everywhere(&window.workspace);
    window.workspace.remove_project(window.project(1)).unwrap();
    window.view.prune(&window.workspace);
    let before = serde_json::to_value(&window.view).unwrap();
    window.view.bring_back_panels(&window.workspace);
    assert_eq!(serde_json::to_value(&window.view).unwrap(), before);
}

#[test]
fn beside_a_program_that_wants_the_room_they_fold_only_there() {
    let mut window = Window::new();
    let first = window.view.active_tab(&window.workspace).unwrap().id;
    let wide = window.workspace.add_tab(window.project(0), None).unwrap();
    window.view.select_tab(&window.workspace, wide).unwrap();
    window.set_wide();
    assert_eq!(window.open_sides(), [false, false]);
    // One opened there is open only there, and what opens in it stays.
    window.open(Git, None);
    assert_eq!(window.open_sides(), [false, true]);
    window.view.select_tab(&window.workspace, first).unwrap();
    assert_eq!((window.open_sides(), window.panels(Right)), ([true, true], vec![Files, Git]));
    window.fold(Left);
    window.view.select_tab(&window.workspace, wide).unwrap();
    assert_eq!(window.open_sides(), [false, true]);
    // One that lost its last panel folds everywhere.
    window.close(&Files);
    window.close(&Git);
    assert_eq!(window.open_sides(), [false, false]);
    window.view.select_tab(&window.workspace, first).unwrap();
    assert_eq!(window.open_sides(), [false, false]);
}

#[test]
fn a_file_of_an_older_floon_starts_afresh() {
    let old = r#"{"panels": [{"kind": "tools", "side": "right", "size": 60, "visible": false}],
        "tool": "git", "right": {"tabs": ["files", "git"], "shown": "git"}, "left_open": {}}"#;
    let view: View = serde_json::from_str(old).unwrap();
    assert_eq!(view, View::default());
}

#[test]
fn a_file_edited_by_hand_is_put_right() {
    let area = |tabs: &[&str]| serde_json::json!({ "tabs": tabs, "shown": 7, "height": 0 });
    let left = serde_json::json!({ "areas": [area(&["git"]), area(&["git"])], "open": true });
    let right = [area(&["git", "files", "projects"]), area(&[])];
    let right = serde_json::json!({ "areas": right, "open": true });
    let last = serde_json::json!({ "left": left, "right": right });
    let saved = serde_json::json!({ "sidebars": { "left_width": 2, "last": last } });
    let mut window = Window::new();
    window.view = serde_json::from_value(saved).unwrap();
    assert_eq!(window.areas(Left), [(vec![Git], 0)]);
    assert_eq!(window.areas(Right), [(vec![Files, Projects], 1)]);
    assert_eq!(window.heights(Left), [1]);
    assert_eq!(window.view.sidebar_width(Left), crate::Sidebars::MIN_WIDTH);
    assert_eq!(window.view.sidebar_width(Right), 38);
}
