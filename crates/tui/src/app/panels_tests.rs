//! What the user does with the panels of the sidebars, from the keys and the
//! pointer to what shows.

use std::sync::Arc;

use Panel::{Database, Files, Git, Projects};
use SidebarSide::{Left, Right};
use crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEventKind as Mouse};
use model::{PaneId, Panel, PanelPlace, SidebarSide};
use protocol::{AgentState, Event, PluginMark, PluginMarkAt, PluginTone, ViewCommand};
use ratatui::layout::Position;

use super::{
    Drag, Hint, Shown,
    draw::animate_new,
    testing::{TestApp, panel_of, plugin},
};
use crate::{
    animation::Animations,
    hit::{Hit, ShellButton},
};

const WIDE: (u16, u16) = (150, 40);

/// Opens `panels` in areas of their own, below what is on the right.
fn stack(test: &mut TestApp, panels: &[Panel]) {
    for panel in panels {
        let place = Some(PanelPlace::NewArea { side: Right, above: None });
        test.view(ViewCommand::OpenPanel { panel: panel.clone(), place });
    }
}

/// Opens `panels` as tabs beside `first`, which shows then.
fn tabs(test: &mut TestApp, first: &Panel, panels: &[Panel]) {
    let mut last = first.clone();
    for panel in panels {
        let place = Some(PanelPlace::TabAfter(last));
        test.view(ViewCommand::OpenPanel { panel: panel.clone(), place });
        last = panel.clone();
    }
    test.view(ViewCommand::OpenPanel { panel: first.clone(), place: None });
}

fn close(test: &mut TestApp, panel: &Panel) {
    test.click(Hit::ClosePanel(test.area_of(panel)));
}

/// Opens the list of all panels at the names of the area where `at` shows.
fn list(test: &mut TestApp, at: &Panel) {
    let area = test.area_of(at);
    let list = Hit::PanelList(area);
    test.click(if test.app.is_alone_in(area) { test.name_of(at) } else { list });
    assert!(test.app.picker.is_some());
}

fn both_sidebars(test: &mut TestApp) {
    test.press(KeyCode::Up, KeyModifiers::CONTROL | KeyModifiers::SHIFT);
}

#[test]
fn at_first_there_are_the_projects_and_the_files() {
    let test = TestApp::new(WIDE, &["logs"]);
    assert_eq!((test.panels(Left), test.panels(Right)), (vec![Projects], vec![Files]));
}

#[test]
fn the_name_lists_all_and_a_click_opens_one_as_a_tab() {
    let mut test = TestApp::new(WIDE, &["logs"]);
    list(&mut test, &Files);
    // By name, floon's own and the plugins' alike.
    let mut listed = Vec::new();
    for index in 0..5 {
        let row = test.place_of(Hit::PickerRow(index));
        test.mouse(Mouse::Moved, row.x + 4, row.y);
        listed.extend(test.lit());
    }
    assert_eq!(listed, [Database, Files, Git, panel_of("logs"), Projects]);
    test.click(Hit::PickerRow(2));
    assert_eq!((test.tabs(Right), test.panels(Right)), (vec![vec![Files, Git]], vec![Git]));
    assert!(test.app.picker.is_none() && test.app.tools.changes.focused);
    // By the keys, a plugin's.
    list(&mut test, &Git);
    test.light(&panel_of("logs"));
    test.key(KeyCode::Enter);
    // Behind the last one, wherever it was opened from.
    let all = vec![vec![Files, Git, panel_of("logs")]];
    assert_eq!((test.tabs(Right), test.panels(Right)), (all.clone(), vec![panel_of("logs")]));
    assert_eq!(test.app.tools.focused_panel(), Some(panel_of("logs")));
    // One that is a tab there shows, and keeps its place.
    list(&mut test, &panel_of("logs"));
    test.light(&Files);
    test.key(KeyCode::Enter);
    assert_eq!((test.tabs(Right), test.panels(Right)), (all.clone(), vec![Files]));
    // So does one that is open elsewhere: only dragging moves it.
    list(&mut test, &Projects);
    test.light(&Git);
    test.key(KeyCode::Enter);
    assert_eq!((test.tabs(Left), test.tabs(Right)), (vec![vec![Projects]], all));
    assert_eq!((test.panels(Right), test.app.tools.changes.focused), (vec![Git], true));
}

#[test]
fn a_press_on_a_tab_shows_it_and_gives_it_the_keys() {
    let mut test = TestApp::new(WIDE, &["logs"]);
    tabs(&mut test, &Files, &[Git, panel_of("logs")]);
    for panel in [Git, panel_of("logs"), Files, Files] {
        test.click(test.name_of(&panel));
        assert_eq!(test.panels(Right), std::slice::from_ref(&panel));
        assert_eq!(test.app.tools.focused_panel(), Some(panel.clone()));
        assert!(test.is_lit(&panel) && test.app.picker.is_none());
    }
    // One that comes to show by itself takes no keys, nor keeps the others'.
    test.view(ViewCommand::OpenPanel { panel: Git, place: None });
    assert!(!test.app.tools.focused());
    // Closing the one that shows leaves its neighbour, the middle button
    // any of them.
    close(&mut test, &Git);
    assert_eq!(
        (test.tabs(Right), test.panels(Right)),
        (vec![vec![Files, panel_of("logs")]], vec![panel_of("logs")])
    );
    let at = test.place_of(test.name_of(&Files));
    test.mouse(Mouse::Down(MouseButton::Middle), at.x + 1, at.y);
    assert_eq!(test.tabs(Right), [[panel_of("logs")]]);
}

#[test]
fn tabs_are_dragged_into_another_order_and_to_other_areas() {
    let mut test = TestApp::new(WIDE, &["logs"]);
    tabs(&mut test, &Files, &[Git, Database]);
    let left_of = |test: &TestApp, panel: &Panel| {
        let name = test.place_of(test.name_of(panel));
        (name.x, name.y)
    };
    let at = left_of(&test, &Files);
    test.drag(test.name_of(&Database), at);
    // Pressed it shows, and moves only once it is let go.
    assert_eq!(
        (test.tabs(Right), test.panels(Right)),
        (vec![vec![Files, Git, Database]], vec![Database])
    );
    test.drop_at(at);
    assert_eq!(
        (test.tabs(Right), test.panels(Right)),
        (vec![vec![Database, Files, Git]], vec![Database])
    );
    // To the names of another area, and out into one of its own.
    let at = left_of(&test, &Projects);
    test.drag(test.name_of(&Git), at);
    test.drop_at(at);
    assert_eq!(
        (test.tabs(Left), test.tabs(Right)),
        (vec![vec![Git, Projects]], vec![vec![Database, Files]])
    );
    test.drag(test.name_of(&Files), (130, 36));
    test.drop_at((130, 36));
    assert_eq!(test.tabs(Right), [[Database], [Files]]);
    assert_eq!(test.app.tools.focused_panel(), Some(Files));
    assert!(test.app.picker.is_none());
}

#[test]
fn tabs_without_room_are_in_the_list() {
    let mut test = TestApp::new(WIDE, &["one-plugin", "another-plugin"]);
    let all = [Git, Database, panel_of("one-plugin"), panel_of("another-plugin")];
    tabs(&mut test, &Files, &all);
    let names = |test: &TestApp| -> Vec<bool> {
        let area = test.app.layout.areas().last().unwrap().id;
        (0..5).map(|index| test.app.hits.area_of(Hit::PanelTab(area, index)).is_some()).collect()
    };
    assert_eq!(names(&test), [true, true, true, false, false]);
    assert!(test.text_of(Hit::PanelList(test.area_of(&Files))).contains("+2"));
    // The one that shows always has its name.
    list(&mut test, &Files);
    test.light(&panel_of("another-plugin"));
    test.key(KeyCode::Enter);
    assert!(names(&test)[0] && names(&test)[4]);
    // For two the buttons of a narrow sidebar move together.
    test.view(ViewCommand::OpenPanel { panel: Files, place: Some(PanelPlace::TabAfter(Projects)) });
    assert!(test.place_of(test.name_of(&Files)).x > test.place_of(test.name_of(&Projects)).x);
    let place = Some(PanelPlace::TabBefore(Git));
    test.view(ViewCommand::OpenPanel { panel: Files, place });
    // With room all have one.
    test.view(ViewCommand::SetSidebar { side: Right, open: None, width: Some(70) });
    assert_eq!(names(&test), [true; 5]);
}

#[test]
fn the_list_searches_and_opens_in_an_area_of_its_own() {
    let mut test = TestApp::new(WIDE, &["logs"]);
    stack(&mut test, &[Git]);
    list(&mut test, &Files);
    for typed in "data".chars() {
        test.key(KeyCode::Char(typed));
    }
    assert_eq!(test.lit(), Some(Database));
    // Right below the one it was opened from.
    test.click(Hit::PanelRowAdd(0));
    assert_eq!(test.panels(Right), [Files, Database, Git]);
    assert!(test.app.tools.database.focused);
    list(&mut test, &Projects);
    test.light(&panel_of("logs"));
    test.key(KeyCode::Char('+'));
    assert_eq!(test.panels(Left), [Projects, panel_of("logs")]);
    // One that is open has its place already.
    list(&mut test, &Projects);
    for open in [Projects, Git] {
        test.light(&open);
        test.key(KeyCode::Char('+'));
        assert!(test.app.picker.is_some());
    }
    assert_eq!(test.panels(Right), [Files, Database, Git]);
}

#[test]
fn the_list_marks_what_is_open_and_names_a_plugin_only_to_explain() {
    let mut ci = plugin("ci");
    ci.about.name = "GitHub Actions".into();
    let mut test = TestApp::new(WIDE, &[]);
    test.has_plugins(vec![ci]);
    list(&mut test, &Files);
    let rows = |test: &TestApp| -> Vec<String> {
        let rows = (0..test.app.picker_size().0).map(Hit::PickerRow);
        rows.map(|row| test.text_of(row).trim_matches(['▐', '▌', ' ']).to_owned()).collect()
    };
    test.light(&Files);
    let listed = ["ci", "Database", "✓ Files", "Git", "✓ Projects", "Use layout in all projects"];
    assert_eq!(rows(&test), listed);
    for typed in "github".chars() {
        test.key(KeyCode::Char(typed));
    }
    // The button of the lit row leaves room for less of it.
    let found = &rows(&test)[0];
    assert!(found.starts_with("ci  GitHub") && found.contains("… "), "{found}");
    assert!(found.ends_with("+ New area"), "{found}");
}

#[test]
fn the_last_row_gives_all_projects_this_layout_and_can_be_undone() {
    let mut test = TestApp::new(WIDE, &[]);
    let [one, two] = [0, 1].map(|at| test.app.workspace.projects[at].id);
    let go = |test: &mut TestApp, project| test.view(ViewCommand::SelectProject { project });
    go(&mut test, two);
    go(&mut test, one);
    tabs(&mut test, &Files, &[Git]);
    // Below floon's own four; not offered while panels are searched.
    list(&mut test, &Files);
    test.key(KeyCode::Char('g'));
    assert!(test.app.picker_size().0 < 4);
    test.key(KeyCode::Backspace);
    assert!(test.text_of(Hit::PickerRow(4)).contains("Use layout in all projects"));
    test.click(Hit::PickerRow(4));
    assert!(test.app.picker.is_none());
    go(&mut test, two);
    assert_eq!(test.tabs(Right), [[Files, Git]]);
    let undo = Hit::Toast(test.app.toasts.last().unwrap().id);
    assert_eq!(test.text_of(undo), " Undo ");
    test.click(undo);
    assert_eq!(test.app.toasts, []);
    assert_eq!(test.tabs(Right), [[Files]]);
    go(&mut test, one);
    assert_eq!(test.tabs(Right), [[Files, Git]]);
}

#[test]
fn with_many_panels_the_last_row_stays_in_sight() {
    let ids: Vec<_> = (10..40).map(|id| format!("p{id}")).collect();
    let mut test = TestApp::new(WIDE, &ids.iter().map(String::as_str).collect::<Vec<_>>());
    list(&mut test, &Files);
    let last = test.app.picker_size().0 - 1;
    let place = test.place_of(Hit::PickerRow(last));
    assert_eq!(last, 34);
    // From the first panel to the last, then on to it, and back.
    for _ in 0..last {
        assert_eq!(test.place_of(Hit::PickerRow(last)), place);
        assert!(test.lit().is_some());
        test.key(KeyCode::Down);
    }
    assert_eq!(test.lit(), None);
    let lowest = test.place_of(Hit::PickerRow(last - 1));
    assert_eq!(lowest.y + 2, place.y);
    test.key(KeyCode::Up);
    assert!(test.lit().is_some());
    test.key(KeyCode::Down);
    test.key(KeyCode::Enter);
    assert_eq!(test.app.toasts.len(), 1);
}

#[test]
fn a_name_that_begins_like_the_search_comes_first() {
    let mut ci = plugin("ci");
    ci.about.name = "GitHub Actions".into();
    let mut test = TestApp::new(WIDE, &[]);
    test.has_plugins(vec![ci]);
    list(&mut test, &Files);
    for typed in "git".chars() {
        test.key(KeyCode::Char(typed));
    }
    assert_eq!(test.lit(), Some(Git));
    test.key(KeyCode::Down);
    assert_eq!(test.lit(), Some(panel_of("ci")));
}

#[test]
fn without_room_the_list_offers_no_new_area() {
    let mut test = TestApp::new((120, 13), &[]);
    stack(&mut test, &[Git]);
    list(&mut test, &Files);
    test.light(&Database);
    test.key(KeyCode::Char('+'));
    assert!(test.app.picker.is_some());
    assert_eq!(test.tabs(Right), [[Files], [Git]]);
    // As a tab it has room.
    test.key(KeyCode::Enter);
    assert_eq!(test.tabs(Right), [vec![Files, Database], vec![Git]]);
}

#[test]
fn closing_every_panel_leaves_a_way_back() {
    let mut test = TestApp::new(WIDE, &[]);
    close(&mut test, &Files);
    assert!(!test.is_open(Right));
    close(&mut test, &Projects);
    assert!(!test.is_open(Left));
    both_sidebars(&mut test);
    assert!(test.is_open(Left) && test.is_open(Right));
    test.click(Hit::OpenPanel(Left));
    test.light(&Projects);
    test.key(KeyCode::Enter);
    assert_eq!(test.panels(Left), [Projects]);
    test.click(Hit::OpenPanel(Right));
    test.light(&Git);
    // There is none beside it: it gets the whole sidebar either way.
    test.key(KeyCode::Char('+'));
    assert_eq!(test.panels(Right), []);
    test.key(KeyCode::Enter);
    assert_eq!(test.panels(Right), [Git]);
}

#[test]
fn an_empty_sidebar_opens_and_folds_like_the_other() {
    let mut test = TestApp::new(WIDE, &[]);
    close(&mut test, &Projects);
    let rail = Hit::Shell(ShellButton::ToggleSidebar(Left));
    assert_eq!(test.place_of(rail).width, 3);
    // The key for both opens and folds the one that has something.
    both_sidebars(&mut test);
    assert!(!test.is_open(Left) && !test.is_open(Right));
    both_sidebars(&mut test);
    assert!(!test.is_open(Left) && test.is_open(Right));
    // Its own opens it empty, and folds it again.
    for open in [true, false] {
        test.press(KeyCode::Left, KeyModifiers::CONTROL | KeyModifiers::SHIFT);
        assert_eq!(test.is_open(Left), open);
    }
    // Its rail is where to let go of a panel, and some way beside it.
    for x in [2, 15] {
        test.drag(test.name_of(&Files), (x, 12));
        test.drop_at((x, 12));
        assert_eq!((test.panels(Left), test.panels(Right)), (vec![Files], vec![]));
        assert!(test.is_open(Left) && !test.is_open(Right));
        let place = Some(PanelPlace::NewArea { side: Right, above: None });
        test.view(ViewCommand::OpenPanel { panel: Files, place });
    }
}

#[test]
fn a_panel_is_dragged_between_others_and_onto_them() {
    let mut test = TestApp::new(WIDE, &[]);
    stack(&mut test, &[Git]);
    let middle = |test: &TestApp, panel: &Panel| {
        let id = test.area_of(panel);
        let card = test.app.layout.areas().find(|area| area.id == id).unwrap().card;
        (card.x + 5, card.y + card.height / 2)
    };
    // Onto one it becomes a tab of that area.
    let at = middle(&test, &Projects);
    test.drag(test.name_of(&Git), at);
    assert_eq!(test.panels(Right), [Files, Git], "only once it is let go");
    test.drop_at(at);
    assert_eq!((test.tabs(Left), test.tabs(Right)), (vec![vec![Projects, Git]], vec![vec![Files]]));
    // To the edge of one it gets an area beside it.
    let at = (120, 3);
    test.drag(test.name_of(&Git), at);
    test.drop_at(at);
    assert_eq!((test.panels(Left), test.panels(Right)), (vec![Projects], vec![Git, Files]));
    // Esc leaves it where it was.
    let at = middle(&test, &Projects);
    test.drag(test.name_of(&Git), at);
    test.key(KeyCode::Esc);
    test.drop_at(at);
    assert_eq!((test.panels(Left), test.panels(Right)), (vec![Projects], vec![Git, Files]));
    assert!(test.app.picker.is_none());
}

#[test]
fn the_line_between_two_areas_resizes_them() {
    let mut test = TestApp::new(WIDE, &[]);
    stack(&mut test, &[Git]);
    let line = Hit::AreaEdge(test.area_of(&Files));
    let heights = |test: &TestApp| -> Vec<u16> {
        test.app.layout.sidebar(Right).unwrap().areas.iter().map(|area| area.card.height).collect()
    };
    let at = test.place_of(line);
    assert_eq!((heights(&test), at.y), (vec![19, 19], 19));
    // Held at either of its two rows, nothing jumps.
    for (row, to, expected) in [(19, 24, [24, 14]), (25, 20, [19, 19])] {
        test.mouse(Mouse::Down(MouseButton::Left), at.x + 20, row);
        test.mouse(Mouse::Drag(MouseButton::Left), at.x + 20, row);
        test.mouse(Mouse::Drag(MouseButton::Left), at.x + 20, to);
        test.drop_at((at.x + 20, to));
        assert_eq!(heights(&test), expected);
    }
    let edge = test.place_of(Hit::SidebarEdge(Right));
    test.mouse(Mouse::Down(MouseButton::Left), edge.x, 30);
    test.mouse(Mouse::Drag(MouseButton::Left), edge.x - 10, 30);
    test.drop_at((edge.x - 10, 30));
    assert!(test.app.view.sidebar_width(Right) > 45);
}

#[test]
fn a_panel_out_of_sight_has_no_keys() {
    let mut test = TestApp::new(WIDE, &[]);
    test.app.open_panel(Git);
    test.settle();
    assert!(test.app.tools.changes.focused);
    close(&mut test, &Git);
    assert!(!test.app.tools.focused());
    // Another comes in its place.
    test.app.open_panel(Files);
    test.settle();
    let place = Some(PanelPlace::TabAfter(Files));
    test.view(ViewCommand::OpenPanel { panel: Git, place });
    assert!(!test.app.tools.focused());
    // Its sidebar is folded.
    test.app.open_panel(Git);
    test.settle();
    assert!(test.app.tools.focused());
    test.view(ViewCommand::SetSidebar { side: Right, open: Some(false), width: None });
    assert!(!test.app.tools.focused());
}

#[test]
fn what_opens_from_elsewhere_gets_room_or_is_a_tab_of_the_lowest_area() {
    let mut test = TestApp::new(WIDE, &["logs", "ci"]);
    test.view(ViewCommand::SetSidebar { side: Right, open: Some(false), width: None });
    for panel in [Git, Database] {
        test.app.open_panel(panel);
        test.settle();
    }
    assert_eq!(test.panels(Right), [Files, Git, Database]);
    // A fourth would leave each fewer than ten rows.
    test.app.open_panel(panel_of("logs"));
    test.settle();
    let all = [vec![Files], vec![Git], vec![Database, panel_of("logs")]];
    assert_eq!(
        (test.tabs(Right), test.panels(Right).pop()),
        (all.to_vec(), Some(panel_of("logs")))
    );
    // One that is there shows where it is, and gets the keys.
    test.app.open_panel(Database);
    test.settle();
    assert_eq!((test.tabs(Right), test.panels(Right)), (all.to_vec(), vec![Files, Git, Database]));
    assert!(test.app.tools.database.focused);
}

#[test]
fn a_mark_of_another_project_gives_its_panel_the_keys() {
    let mut test = TestApp::new(WIDE, &[]);
    let other = test.app.workspace.projects[1].id;
    let mark = PluginMark {
        at: Some(PluginMarkAt::Project(other)),
        text: "failed".into(),
        tone: PluginTone::Bad,
        sign: false,
        panel: Some("panel".into()),
    };
    let mut ci = plugin("ci");
    ci.marks = vec![mark];
    test.has_plugins(vec![ci]);
    // The project comes first, and the panel not until after it.
    assert!(test.app.open_mark(0));
    test.settle();
    assert_eq!(test.panels(Right), [Files, panel_of("ci")]);
    assert_eq!(test.app.tools.focused_panel(), Some(panel_of("ci")));
    // Where the user came from, all is as it was.
    let project = test.app.workspace.projects[0].id;
    test.view(ViewCommand::SelectProject { project });
    assert_eq!(test.panels(Right), [Files]);
}

#[test]
fn the_keys_go_with_the_panel_that_has_them() {
    let mut test = TestApp::new(WIDE, &["aa", "bb"]);
    stack(&mut test, &[panel_of("aa"), panel_of("bb")]);
    test.app.open_panel(panel_of("aa"));
    test.settle();
    // The other one leaves: this keeps them.
    test.drag(test.name_of(&panel_of("bb")), (10, 38));
    test.drop_at((10, 38));
    assert_eq!(test.panels(Left), [Projects, panel_of("bb")]);
    assert_eq!(test.app.tools.focused_panel(), Some(panel_of("aa")));
    // Dragged away itself, it takes them along.
    test.drag(test.name_of(&panel_of("aa")), (10, 38));
    test.drop_at((10, 38));
    assert_eq!(test.panels(Left), [Projects, panel_of("bb"), panel_of("aa")]);
    assert_eq!(test.app.tools.focused_panel(), Some(panel_of("aa")));
}

#[test]
fn a_panel_that_is_gone_is_not_dragged_on() {
    let mut test = TestApp::new(WIDE, &["logs"]);
    stack(&mut test, &[panel_of("logs")]);
    test.drag(test.name_of(&panel_of("logs")), (10, 38));
    assert!(test.app.drag.is_some());
    test.has_plugins(Vec::new());
    assert!(test.app.drag.is_none());
    test.drop_at((10, 38));
    assert_eq!((test.panels(Left), test.panels(Right)), (vec![Projects], vec![Files]));
}

#[test]
fn a_hint_shows_once_the_pointer_moves_on_what_came_under_it() {
    let mut test = TestApp::new(WIDE, &[]);
    let name = test.name_of(&Files);
    let at = test.place_of(name);
    test.mouse(Mouse::Moved, at.x + 1, at.y);
    assert!(matches!(test.app.hint, Hint::Since(_)));
    for open in [false, true] {
        test.view(ViewCommand::SetSidebar { side: Right, open: Some(open), width: None });
    }
    assert_eq!(test.app.hint, Hint::AfterMove);
    test.mouse(Mouse::Moved, at.x + 2, at.y);
    assert!(matches!(test.app.hint, Hint::Since(_)));
}

#[test]
fn any_place_and_any_window_size_can_be_dragged_over() {
    for (width, height) in [(1_u16, 1_u16), (20, 5), (41, 9), (60, 24), (87, 3), (120, 30)] {
        for folded in [None, Some(Left), Some(Right)] {
            let mut test = TestApp::new((width, height), &["logs"]);
            stack(&mut test, &[Git, Database, panel_of("logs")]);
            if let Some(side) = folded {
                test.view(ViewCommand::SetSidebar { side, open: Some(false), width: None });
            }
            let area = crate::panels::AreaId { side: Right, index: 0 };
            let from = Position::ORIGIN;
            test.app.drag = Some(Drag::Panel { panel: Files, area, from, moved: true });
            for x in [0, 1, width / 2, width.saturating_sub(1), width] {
                for y in [0, 1, height / 2, height] {
                    test.mouse(Mouse::Drag(MouseButton::Left), x, y);
                }
            }
            test.app.drag = None;
            test.app.list_panels_in(area);
            test.app.list_panels_for(Left);
            test.settle();
        }
    }
}

#[test]
fn beside_a_tab_with_all_the_room_the_sidebars_are_strips_that_open() {
    let mut test = TestApp::new(WIDE, &[]);
    test.app.open_panel(Files);
    test.settle();
    let pane = test.app.view.focused_pane(&test.app.workspace).unwrap();
    std::sync::Arc::make_mut(&mut test.app.workspace).widen_pane(pane).unwrap();
    test.settle();
    // What it had the keys of is not there.
    assert!(!test.app.tools.focused());
    assert!(!test.is_open(Left) && !test.is_open(Right));
    // A strip and the keys open them, and fold them again.
    test.click(Hit::Shell(ShellButton::ToggleSidebar(Left)));
    assert!(test.is_open(Left) && !test.is_open(Right));
    both_sidebars(&mut test);
    assert!(!test.is_open(Left) && !test.is_open(Right));
    // What is opened from elsewhere shows.
    test.app.open_panel(Files);
    test.settle();
    assert!(test.is_open(Right));
}

/// Has `count` agents wait for the user, each in a tab of its own.
fn waiting(test: &mut TestApp, count: usize) -> Vec<PaneId> {
    let mut workspace = (*test.app.workspace).clone();
    let project = workspace.projects[0].id;
    while workspace.panes().count() < count {
        workspace.add_tab(project, None).unwrap();
    }
    let panes: Vec<_> = workspace.panes().map(|pane| pane.id).take(count).collect();
    let view = Arc::clone(&test.app.view);
    test.app.on_engine_event(Event::Model { workspace: Arc::new(workspace), view });
    let states: Vec<_> = panes.iter().map(|pane| (*pane, Some(AgentState::NeedsInput))).collect();
    test.runs(&states);
    panes
}

#[test]
fn the_waiting_agents_stay_whatever_panels_there_are() {
    let mut test = TestApp::new(WIDE, &[]);
    let panes = waiting(&mut test, 2);
    let first = Hit::Inbox(panes[0]);
    let there = test.place_of(first);
    // The projects go to the other side: the list does not.
    let place = Some(PanelPlace::NewArea { side: Right, above: None });
    test.view(ViewCommand::OpenPanel { panel: Projects, place });
    // Without panels that sidebar folds, and its rail has a mark.
    assert!(!test.is_open(Left));
    let mark = test.place_of(first);
    assert_eq!((mark.width, mark.height), (3, 2));
    test.click(first);
    assert_eq!(test.done.last(), Some(&ViewCommand::RevealPane { pane: panes[0] }));
    let place = Some(PanelPlace::NewArea { side: Left, above: None });
    test.view(ViewCommand::OpenPanel { panel: Git, place });
    assert_eq!(test.place_of(first), there);
    test.click(first);
    assert_eq!(test.done.last(), Some(&ViewCommand::RevealPane { pane: panes[0] }));
}

#[test]
fn many_waiting_agents_scroll() {
    let mut test = TestApp::new(WIDE, &[]);
    let panes = waiting(&mut test, 8);
    let shown = |test: &TestApp| -> Vec<usize> {
        let is_shown = |pane: &PaneId| test.app.hits.area_of(Hit::Inbox(*pane)).is_some();
        (0..panes.len()).filter(|index| is_shown(&panes[*index])).collect()
    };
    assert_eq!(shown(&test), [0, 1, 2, 3, 4]);
    let row = test.place_of(Hit::Inbox(panes[2]));
    test.mouse(Mouse::ScrollDown, row.x + 5, row.y);
    assert_eq!(shown(&test), [1, 2, 3, 4, 5]);
    // By its scrollbar, which lies on the edge that resizes the sidebar.
    let track = test.place_of(Hit::InboxScrollbar);
    test.mouse(Mouse::Down(MouseButton::Left), track.x, track.y);
    test.mouse(Mouse::Drag(MouseButton::Left), track.x, track.bottom() + 3);
    test.mouse(Mouse::Up(MouseButton::Left), track.x, track.bottom() + 3);
    assert_eq!(shown(&test), [3, 4, 5, 6, 7]);
    // Some have their answer: the list has no gap.
    waiting(&mut test, 6);
    assert_eq!(shown(&test), [1, 2, 3, 4, 5]);
}

#[test]
fn the_projects_take_the_keys_like_the_other_panels() {
    let mut test = TestApp::new(WIDE, &[]);
    let [one, two] = [0, 1].map(|index| test.app.workspace.projects[index].clone());
    test.app.open_panel(Files);
    test.settle();
    test.done.clear();
    assert!(test.is_lit(&Files) && !test.is_lit(&Projects));
    // Beside the rows it has them on the active one.
    let area = test.place_of(Hit::ProjectsArea);
    test.mouse(Mouse::Down(MouseButton::Left), area.x + 3, area.bottom() - 1);
    test.mouse(Mouse::Up(MouseButton::Left), area.x + 3, area.bottom() - 1);
    assert!(test.is_lit(&Projects) && !test.is_lit(&Files));
    // Down to the second project's tab, and there.
    test.key(KeyCode::Down);
    test.key(KeyCode::Down);
    assert!(test.done.is_empty(), "the arrows open nothing: {:?}", test.done);
    test.key(KeyCode::Enter);
    assert_eq!(test.done, [ViewCommand::SelectTab { tab: two.tabs[0].id }]);
    assert!(!test.app.tools.focused() && !test.is_lit(&Projects));
    test.done.clear();
    // A click on a project folds it and keeps the keys there.
    test.click(Hit::Project(one.id));
    assert!(test.is_lit(&Projects) && !test.app.view.is_expanded(one.id));
    test.key(KeyCode::Right);
    assert!(test.app.view.is_expanded(one.id));
    // To its tab, back to it, and folded.
    for key in [KeyCode::Right, KeyCode::Left, KeyCode::Left] {
        test.key(key);
    }
    assert!(!test.app.view.is_expanded(one.id));
    test.key(KeyCode::Esc);
    assert!(!test.app.tools.focused());
    // A click on a tab goes there, and what is typed is for its terminal.
    test.click(Hit::Project(two.id));
    test.click(Hit::Project(two.id));
    test.click(Hit::SidebarTab(two.tabs[0].id));
    assert!(!test.app.tools.focused());
    // As does typing.
    test.click(Hit::Project(two.id));
    assert!(test.app.tools.focused());
    test.key(KeyCode::Char('x'));
    assert!(!test.app.tools.focused());
}

#[test]
fn a_scrollbar_is_a_heavier_part_of_the_frame() {
    let mut test = TestApp::new(WIDE, &[]);
    waiting(&mut test, 9);
    let (line, colours) = test.right_line(test.app.layout.inbox.unwrap());
    assert!(line.contains('┃') && line.contains('│'), "{line}");
    assert_eq!(colours.len(), 1, "one colour all along: {colours:?}");
}

#[test]
fn the_line_of_a_frame_ends_before_its_buttons() {
    let mut test = TestApp::new(WIDE, &["logs"]);
    stack(&mut test, &[Git, Database, panel_of("logs")]);
    let areas: Vec<_> = test.app.layout.areas().map(|area| area.id).collect();
    for area in areas {
        let close = test.text_of(Hit::ClosePanel(area));
        assert!(close.starts_with(' ') && close.ends_with(' '), "{close:?}");
    }
    let fold = test.text_of(Hit::Shell(ShellButton::ToggleSidebar(Right)));
    assert!(!fold.contains('─'), "{fold:?}");
}

#[test]
fn only_a_new_area_slides_in() {
    let mut test = TestApp::new(WIDE, &[]);
    tabs(&mut test, &Files, &[Git]);
    let slides = |test: &mut TestApp, command| {
        let (mut before, mut now) = (Shown::default(), Shown::default());
        before.see_panels(&test.app.layout);
        test.view(command);
        let mut animations = Animations::always();
        now.see_panels(&test.app.layout);
        let frame = ratatui::style::Color::Reset;
        animate_new(&mut animations, &now, &before, &test.app.layout, frame);
        animations.is_running()
    };
    let open = |panel, place| ViewCommand::OpenPanel { panel, place };
    // Another tab, and a new one.
    assert!(!slides(&mut test, open(Git, None)));
    assert!(!slides(&mut test, open(Database, Some(PanelPlace::TabAfter(Git)))));
    // One that leaves its area was there before; what was not slides in.
    let below = Some(PanelPlace::NewArea { side: Right, above: None });
    assert!(!slides(&mut test, open(Git, below.clone())));
    test.view(ViewCommand::ClosePanel { panel: Git });
    assert!(slides(&mut test, open(Git, below)));
    test.view(ViewCommand::SetSidebar { side: Right, open: Some(false), width: None });
    let unfold = ViewCommand::SetSidebar { side: Right, open: Some(true), width: None };
    assert!(slides(&mut test, unfold));
}
