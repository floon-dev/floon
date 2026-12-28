//! What the user does with the tabs of the sidebars, from the keys and the
//! pointer to what shows.

use PanelKind::{Left, Right};
use PanelTab::{Database, Files, Git, Projects};
use crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEventKind as Mouse};
use model::{PanelKind, PanelTab};
use protocol::{PluginMark, PluginMarkAt, PluginTone, ViewCommand};

use super::{
    Hint,
    testing::{TestApp, plugin, tab_of},
};
use crate::hit::{Hit, ShellButton};

const WIDE: (u16, u16) = (150, 40);

fn open(test: &mut TestApp, tab: PanelTab) {
    test.view(ViewCommand::ShowPanelTab { tab });
}

/// Moves a tab as dragging it does.
fn arrange(test: &mut TestApp, tab: &PanelTab, panel: PanelKind, before: Option<PanelTab>) {
    test.app.move_tab(tab, panel, before);
    test.settle();
}

fn resizes(test: &TestApp) -> usize {
    test.done.iter().filter(|done| matches!(done, ViewCommand::UpdatePanel { .. })).count()
}

#[test]
fn a_tool_out_of_sight_has_no_keys() {
    // Its tab is hidden from the list.
    let mut test = TestApp::new(WIDE, &[]);
    test.click(Hit::PanelTab(Right, 1));
    assert!(test.app.tools.changes.focused);
    test.click(Hit::Panels(Right));
    test.light(&Git);
    test.key(KeyCode::Delete);
    test.key(KeyCode::Esc);
    assert_eq!(test.tabs(Right), [Files, Database]);
    assert!(!test.app.tools.focused());
    // Another tab comes to show in its sidebar.
    let mut test = TestApp::new(WIDE, &[]);
    test.click(Hit::PanelTab(Right, 1));
    arrange(&mut test, &Projects, Right, Some(Files));
    assert_eq!(test.shown(Right), Some(Projects));
    assert!(!test.app.tools.focused());
    // Its sidebar is hidden.
    let mut test = TestApp::new(WIDE, &[]);
    test.click(Hit::PanelTab(Right, 0));
    test.view(ViewCommand::UpdatePanel { kind: Right, visible: Some(false), size: None });
    assert!(!test.app.tools.focused());
}

#[test]
fn what_is_opened_from_the_list_has_the_keys() {
    let mut test = TestApp::new(WIDE, &["logs"]);
    test.click(Hit::PanelTab(Right, 0));
    test.click(Hit::Panels(Right));
    test.light(&Git);
    test.key(KeyCode::Enter);
    assert_eq!(test.shown(Right), Some(Git));
    assert!(test.app.tools.changes.focused && !test.app.tools.files.focused);
    test.click(Hit::Panels(Right));
    test.light(&tab_of("logs"));
    test.key(KeyCode::Enter);
    assert_eq!(test.shown(Right), Some(tab_of("logs")));
    assert_eq!(test.app.tools.plugins.focused, Some(Right));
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
    assert_eq!(test.shown(Right), Some(tab_of("ci")));
    assert_eq!(test.app.tools.plugins.focused, Some(Right));
}

#[test]
fn the_list_hides_tabs_and_brings_them_back_where_it_was_opened() {
    let mut test = TestApp::new(WIDE, &["pull requests"]);
    test.click(Hit::Panels(Right));
    // Below the heading: Projects, Files, Git, DB.
    let row = test.place_of(Hit::PickerRow(3));
    test.mouse(Mouse::Moved, row.x + 4, row.y);
    assert_eq!(test.lit(), Some(Git));
    test.click(Hit::PanelRowHide(3));
    assert_eq!(test.tabs(Right), [Files, Database]);
    // It stays open, for the next, which is lit without the pointer too.
    test.mouse(Mouse::Moved, 0, 0);
    assert_eq!(test.lit(), Some(Database));
    let row = test.place_of(Hit::PickerRow(3));
    test.mouse(Mouse::Moved, row.x + 4, row.y);
    assert_eq!(test.lit(), Some(Database));
    test.key(KeyCode::Esc);
    test.click(Hit::Panels(Left));
    test.light(&Git);
    test.key(KeyCode::Enter);
    assert_eq!(test.tabs(Left), [Projects, Git]);
    assert!(test.app.picker.is_none() && test.app.tools.changes.focused);
    // Opened beside others, it has room.
    let before = resizes(&test);
    test.app.show_tab(tab_of("pull requests"));
    test.settle();
    assert_eq!((test.shown(Right), resizes(&test)), (Some(tab_of("pull requests")), before + 1));
    test.app.show_tab(tab_of("pull requests"));
    test.settle();
    assert_eq!(resizes(&test), before + 1);
}

#[test]
fn a_sidebar_without_tabs_stays_and_opens_like_the_other() {
    let is_open = |test: &TestApp, panel| test.app.view.panel(panel).unwrap().visible;
    let both = |test: &mut TestApp| {
        test.press(KeyCode::Up, KeyModifiers::CONTROL | KeyModifiers::SHIFT);
    };
    let mut test = TestApp::new(WIDE, &[]);
    arrange(&mut test, &Projects, Right, None);
    let rail = Hit::Shell(ShellButton::TogglePanel(Left));
    assert_eq!(test.place_of(rail).width, 3);
    // The key for both opens and hides the one that has something.
    both(&mut test);
    assert!(!is_open(&test, Left) && !is_open(&test, Right));
    test.place_of(rail);
    test.place_of(Hit::Shell(ShellButton::TogglePanel(Right)));
    both(&mut test);
    assert!(!is_open(&test, Left) && is_open(&test, Right));
    // Its own opens it empty, and there is a way to fill it.
    test.press(KeyCode::Left, KeyModifiers::CONTROL | KeyModifiers::SHIFT);
    assert!(is_open(&test, Left));
    test.click(Hit::Panels(Left));
    assert_eq!(test.tabs(Right), [Files, Git, Database, Projects]);
    test.light(&Git);
    test.key(KeyCode::Enter);
    assert_eq!(test.tabs(Left), [Git]);
    test.view(ViewCommand::HidePanelTab { tab: Git });
    assert!(!is_open(&test, Left));
    // Its rail is where to let go of a tab, and some way beside it.
    for x in [2, 15] {
        test.drag(Hit::PanelTab(Right, 0), (x, 12));
        test.mouse(Mouse::Up(MouseButton::Left), x, 12);
        assert_eq!(test.tabs(Left), [Files]);
        assert!(is_open(&test, Left));
        arrange(&mut test, &Files, Right, Some(Database));
    }
}

#[test]
fn with_every_tab_hidden_there_is_a_way_back() {
    let mut test = TestApp::new(WIDE, &[]);
    for tab in PanelTab::OWN {
        test.app.hide_tab(tab);
    }
    test.settle();
    test.press(KeyCode::Up, KeyModifiers::CONTROL | KeyModifiers::SHIFT);
    test.click(Hit::Panels(Left));
    test.light(&Projects);
    test.key(KeyCode::Enter);
    assert_eq!(test.tabs(Left), [Projects]);
}

#[test]
fn the_keys_go_with_a_plugins_tab_only_when_it_had_them() {
    let mut test = TestApp::new(WIDE, &["aa", "bb"]);
    open(&mut test, tab_of("bb"));
    open(&mut test, tab_of("aa"));
    arrange(&mut test, &tab_of("bb"), Right, None);
    test.view(ViewCommand::UpdatePanel { kind: Right, visible: None, size: Some(50) });
    test.click(Hit::PanelTab(Right, 3));
    assert_eq!(test.app.tools.plugins.focused, Some(Right));
    // The other one leaves: this keeps them.
    arrange(&mut test, &tab_of("bb"), Left, None);
    assert_eq!(test.shown(Right), Some(tab_of("aa")));
    assert_eq!(test.app.tools.plugins.focused, Some(Right));
    // Dragged away itself, it takes them along.
    test.drag(Hit::PanelTab(Right, 3), (10, 12));
    test.mouse(Mouse::Up(MouseButton::Left), 10, 12);
    assert_eq!(test.shown(Left), Some(tab_of("aa")));
    assert_eq!(test.app.tools.plugins.focused, Some(Left));
}

#[test]
fn a_sidebar_grows_for_a_new_tab_only() {
    let mut test = TestApp::new(WIDE, &["pull requests"]);
    open(&mut test, tab_of("pull requests"));
    test.view(ViewCommand::UpdatePanel { kind: Right, visible: None, size: Some(20) });
    let before = resizes(&test);
    arrange(&mut test, &Git, Right, Some(Files));
    assert_eq!((test.tabs(Right)[0].clone(), resizes(&test)), (Git, before));
    arrange(&mut test, &Projects, Right, None);
    assert_eq!(resizes(&test), before + 1);
}

#[test]
fn there_is_no_moving_to_a_sidebar_without_room() {
    let labels = |test: &TestApp| -> Vec<String> {
        test.app.panel_tab_menu(Left, 1).iter().map(|entry| entry.label.clone()).collect()
    };
    let to_right = "Move to the right sidebar".to_owned();
    let mut wide = TestApp::new(WIDE, &[]);
    arrange(&mut wide, &Files, Left, None);
    assert!(labels(&wide).contains(&to_right));
    let mut small = TestApp::new((60, 24), &[]);
    arrange(&mut small, &Files, Left, None);
    assert!(!labels(&small).contains(&to_right));
    small.drag(Hit::PanelTab(Left, 1), (55, 10));
    small.mouse(Mouse::Up(MouseButton::Left), 55, 10);
    assert_eq!(small.tabs(Left), [Projects, Files]);
}

#[test]
fn a_tab_that_is_gone_is_not_dragged_on() {
    let mut test = TestApp::new(WIDE, &["logs"]);
    test.view(ViewCommand::ShowPanelTab { tab: tab_of("logs") });
    test.drag(Hit::PanelTab(Right, 3), (10, 10));
    assert!(test.app.drag.is_some());
    test.has_plugins(Vec::new());
    assert!(test.app.drag.is_none());
    test.mouse(Mouse::Up(MouseButton::Left), 10, 10);
    assert_eq!(test.tabs(Left), [Projects]);
}

#[test]
fn a_hint_shows_once_the_pointer_moves_on_what_came_under_it() {
    let mut test = TestApp::new(WIDE, &[]);
    let at = test.place_of(Hit::PanelTab(Right, 1));
    test.mouse(Mouse::Moved, at.x + 1, at.y);
    assert!(matches!(test.app.hint, Hint::Since(_)));
    for visible in [false, true] {
        let visible = Some(visible);
        test.view(ViewCommand::UpdatePanel { kind: Right, visible, size: None });
    }
    assert_eq!(test.app.hint, Hint::AfterMove);
    test.mouse(Mouse::Moved, at.x + 2, at.y);
    assert!(matches!(test.app.hint, Hint::Since(_)));
    // Not after a click on it.
    test.click(Hit::PanelTab(Right, 1));
    test.mouse(Mouse::Moved, at.x + 1, at.y);
    assert_eq!(test.app.hint, Hint::None);
}

#[test]
fn any_place_and_any_window_size_can_be_dragged_over() {
    for (width, height) in [(1_u16, 1_u16), (20, 5), (41, 9), (60, 24), (87, 3), (120, 30)] {
        for hidden in [None, Some(Left), Some(Right)] {
            let mut test = TestApp::new((width, height), &["logs"]);
            if let Some(kind) = hidden {
                test.view(ViewCommand::UpdatePanel { kind, visible: Some(false), size: None });
            }
            let moved = super::Drag::PanelTab {
                tab: Files,
                from: ratatui::layout::Position::ORIGIN,
                moved: true,
            };
            test.app.drag = Some(moved);
            for x in [0, 1, width / 2, width.saturating_sub(1), width] {
                for y in [0, 1, height / 2, height] {
                    test.mouse(Mouse::Drag(MouseButton::Left), x, y);
                }
            }
            test.app.drag = None;
            test.app.list_panels(Right);
            test.settle();
        }
    }
}

#[test]
fn beside_a_tab_with_all_the_room_the_sidebars_are_strips_that_open() {
    let mut test = TestApp::new(WIDE, &[]);
    test.click(Hit::PanelTab(Right, 1));
    assert!(test.app.tools.changes.focused);
    let pane = test.app.view.focused_pane(&test.app.workspace).unwrap();
    std::sync::Arc::make_mut(&mut test.app.workspace).widen_pane(pane).unwrap();
    test.settle();
    // What it had the keys of is not there.
    assert!(!test.app.tools.focused());
    assert_eq!((test.app.visible_tab(Left), test.app.visible_tab(Right)), (None, None));
    // A strip and the keys open them, and fold them again.
    test.click(Hit::Shell(ShellButton::TogglePanel(Left)));
    assert_eq!((test.app.visible_tab(Left), test.app.visible_tab(Right)), (Some(Projects), None));
    test.press(KeyCode::Up, KeyModifiers::CONTROL | KeyModifiers::SHIFT);
    test.settle();
    assert_eq!((test.app.visible_tab(Left), test.app.visible_tab(Right)), (None, None));
    // What is opened from elsewhere shows.
    open(&mut test, Files);
    assert_eq!(test.app.visible_tab(Right), Some(Files));
    assert!(test.app.view.panels().iter().all(|panel| panel.visible), "as they were elsewhere");
}
