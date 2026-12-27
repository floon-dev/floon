//! What happens to the tabs of the sidebars, and what older interfaces and
//! files make of them.

use crate::{PanelKind, PanelTab, PluginId, PluginUse, PluginView, Tool, View};

use PanelKind::{Left, Right};
use PanelTab::{Database, Files, Git, Projects};

fn plugin(id: &str) -> PanelTab {
    PanelTab::Plugin(panel(id))
}

fn panel(id: &str) -> PluginView {
    PluginView { plugin: PluginId(id.into()), view: "p".into() }
}

fn tabs(view: &View, panel: PanelKind) -> Vec<PanelTab> {
    view.sidebars().tabs_in(panel).to_vec()
}

fn shown(view: &View, panel: PanelKind) -> Option<&PanelTab> {
    view.sidebars().shown_in(panel)
}

fn read(text: &str) -> View {
    serde_json::from_str(text).unwrap()
}

fn read_again(view: &View) -> View {
    read(&serde_json::to_string(view).unwrap())
}

fn is_open(view: &View, panel: PanelKind) -> bool {
    view.panel(panel).unwrap().visible
}

#[test]
fn a_new_floon_shows_all_of_its_own() {
    let view = View::default();
    assert_eq!(tabs(&view, Left), [Projects]);
    assert_eq!(tabs(&view, Right), [Files, Git, Database]);
    assert!(is_open(&view, Left) && is_open(&view, Right));
}

#[test]
fn what_is_opened_stays_until_the_user_hides_it() {
    let mut view = View::default();
    view.show_tab(plugin("ci"));
    view.show_tab(plugin("tests"));
    view.show_tab(Git);
    assert_eq!(tabs(&view, Right), [Files, Git, Database, plugin("ci"), plugin("tests")]);
    view.hide_tab(&Database);
    assert_eq!(shown(&view, Right), Some(&Git));
    // What shows goes with its tab, and its neighbour comes.
    view.show_tab(plugin("ci"));
    view.hide_tab(&plugin("ci"));
    assert_eq!(shown(&view, Right), Some(&plugin("tests")));
    view.show_tab(Database);
    assert_eq!(tabs(&view, Right), [Files, Git, plugin("tests"), Database]);
}

#[test]
fn a_sidebar_without_tabs_folds_and_can_be_opened() {
    let mut view = View::default();
    for tab in [Files, Git, Database] {
        assert!(is_open(&view, Right));
        view.hide_tab(&tab);
    }
    assert!(!is_open(&view, Right) && is_open(&view, Left));
    view.update_panel(Right, Some(true), None);
    assert!(is_open(&read_again(&view), Right), "another interface sees it open");
    // Not the next time floon starts.
    view.fold_empty_sidebars();
    assert!(!is_open(&view, Right) && is_open(&view, Left));
    // What is opened goes to where there are tabs, or where it is put.
    view.show_tab(Git);
    assert_eq!(view.sidebars().sidebar_of(&Git), Some(Left));
    view.move_tab(&Files, Right, None);
    assert!(is_open(&view, Right));
    // The last one moved away folds it too.
    view.move_tab(&Files, Left, None);
    assert!(!is_open(&view, Right));
}

#[test]
fn all_tabs_can_be_hidden_and_stay_so() {
    let mut view = View::default();
    for tab in PanelTab::OWN {
        view.hide_tab(&tab);
    }
    assert!(!is_open(&view, Left) && !is_open(&view, Right));
    assert_eq!(read_again(&view), view);
    // Each comes back where it was at first.
    view.show_tab(Git);
    view.show_tab(Projects);
    assert_eq!((tabs(&view, Left), tabs(&view, Right)), (vec![Projects], vec![Git]));
}

#[test]
fn tabs_move_within_a_sidebar_and_to_the_other() {
    let mut view = View::default();
    view.move_tab(&Database, Right, Some(&Files));
    assert_eq!(tabs(&view, Right), [Database, Files, Git]);
    assert_eq!(shown(&view, Right), Some(&Files), "another order shows the same");
    // To the other side, which shows it, even if it was hidden.
    view.update_panel(Left, Some(false), None);
    view.move_tab(&Files, Left, None);
    assert_eq!(tabs(&view, Left), [Projects, Files]);
    assert_eq!(shown(&view, Left), Some(&Files));
    assert_eq!(shown(&view, Right), Some(&Git), "its neighbour takes its place");
    assert!(view.panel(Left).unwrap().visible);
    // Both show something of their own.
    view.show_tab(Database);
    assert_eq!(shown(&view, Left), Some(&Files));
    // The projects too, until nothing is left on their side.
    view.move_tab(&Files, Right, Some(&Git));
    view.move_tab(&Projects, Right, Some(&Database));
    assert_eq!(tabs(&view, Right), [Projects, Database, Files, Git]);
    assert_eq!(shown(&view, Left), None);
    // Before itself is where it is.
    view.move_tab(&Files, Right, Some(&Files));
    assert_eq!(tabs(&view, Right), [Projects, Database, Files, Git]);
    // What had no tab has one where it is moved to.
    view.move_tab(&plugin("ci"), Left, None);
    assert_eq!(tabs(&view, Left), [plugin("ci")]);
}

#[test]
fn older_interfaces_choose_tools_and_learn_what_shows() {
    let mut view = View::default();
    // They hide and show the sidebar themselves.
    view.update_panel(Right, Some(false), None);
    view.select_tool(Tool::Git);
    assert_eq!(shown(&view, Right), Some(&Git));
    assert!(!view.panel(Right).unwrap().visible);
    view.select_plugin_panel(panel("ci"));
    view.select_tool(Tool::Files);
    view.select_tool(Tool::Plugin);
    assert_eq!(shown(&view, Right), Some(&plugin("ci")), "the one shown last");

    let told = |view: &View| {
        let told = serde_json::to_value(view).unwrap();
        (told["tool"].as_str().unwrap().to_owned(), told["plugin_panel"]["plugin"].is_string())
    };
    assert_eq!(told(&view), ("plugin".into(), true));
    view.hide_tab(&plugin("ci"));
    assert_eq!(told(&view), ("database".into(), false), "its neighbour");
    view.move_tab(&Database, Left, None);
    assert_eq!(told(&view), ("database".into(), false));
    view.move_tab(&plugin("tests"), Right, None);
    assert_eq!(told(&view), ("plugin".into(), true));
}

#[test]
fn a_removed_plugin_leaves_nothing_behind() {
    let used = |id: &str| PluginUse::View(panel(id));
    let mut view = View::default();
    assert!(!view.names_plugins());
    for id in ["ci", "tests"] {
        view.move_tab(&plugin(id), Left, None);
        view.use_plugin(used(id));
    }
    view.forget_plugins(|id| id.0 == "tests");
    assert_eq!(tabs(&view, Left), [Projects, plugin("ci")]);
    assert_eq!(view.plugin_uses(), [used("ci")]);
    view.forget_plugins(|_| true);
    assert!(!view.names_plugins());
    assert_eq!(shown(&view, Left), Some(&Projects));
}

#[test]
fn a_view_an_older_floon_saved_shows_what_it_showed() {
    let view = read(r#"{"tool": "git"}"#);
    assert_eq!(tabs(&view, Left), PanelTab::OWN[..1]);
    assert_eq!(tabs(&view, Right), PanelTab::OWN[1..]);
    assert_eq!(shown(&view, Right), Some(&Git));
    let view = read(r#"{"tool": "plugin", "plugin_panel": {"plugin": "ci", "view": "p"}}"#);
    assert_eq!(shown(&view, Right), Some(&plugin("ci")));
}

#[test]
fn tabs_saved_under_their_first_name_are_read() {
    let view = read(r#"{"left": {"kept": []}, "right": {"kept": ["git", "projects"]}}"#);
    assert_eq!(tabs(&view, Left), []);
    assert_eq!(tabs(&view, Right), [Git, Projects]);
}

#[test]
fn a_file_that_makes_no_sense_is_repaired() {
    let view = read(r#"{"left": {"tabs": ["git", "git"]}, "right": {"tabs": ["git", "files"]}}"#);
    assert_eq!(tabs(&view, Left), [Git]);
    assert_eq!(tabs(&view, Right), [Files]);
}

type Step = Box<dyn Fn(&mut View)>;

/// Whatever is done, in any order: each tab is there once, a sidebar without any was folded, and reading what was written
/// changes nothing.
#[test]
fn no_order_of_changes_breaks_the_tabs() {
    let all = || PanelTab::OWN.into_iter().chain([plugin("a"), plugin("b")]);
    let mut steps: Vec<Step> = Vec::new();
    for tab in all() {
        let of = |tab: &PanelTab| tab.clone();
        let (show, left, first) = (of(&tab), of(&tab), of(&tab));
        steps.push(Box::new(move |view| view.show_tab(show.clone())));
        steps.push(Box::new(move |view| view.hide_tab(&tab)));
        steps.push(Box::new(move |view| view.move_tab(&left, Left, None)));
        steps.push(Box::new(move |view| view.move_tab(&first, Right, Some(&Git))));
    }
    let count = steps.len();
    for run in 0..count.pow(3) {
        let mut view = View::default();
        for step in [run % count, run / count % count, run / count / count] {
            steps[step](&mut view);
            let there: Vec<_> = [Left, Right].into_iter().flat_map(|at| tabs(&view, at)).collect();
            assert!(all().all(|tab| there.iter().filter(|known| **known == tab).count() <= 1));
            for panel in [Left, Right] {
                assert_eq!(is_open(&view, panel), !tabs(&view, panel).is_empty());
            }
        }
        assert_eq!(read_again(&view), view);
    }
}
