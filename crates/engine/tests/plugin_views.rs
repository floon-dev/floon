//! What plugins show, with more than one interface and a phone: each view
//! is asked for once, goes to those that show it, and to no one else.

use std::{collections::BTreeSet, sync::Arc, time::Duration};

use engine::{Client, ClientOptions, ForPlugins, PluginServer};
use model::{Panel, PanelPlace, PluginView, SidebarSide, View, Workspace};
use protocol::{
    Command, Event, Grant, Plugin, PluginBlock, PluginContent, PluginId, PluginViewIn, Plugins,
    Topics, ViewCommand,
};

/// What `hears` next says that `picks` takes.
async fn next<T>(hears: &mut Client, mut picks: impl FnMut(Event) -> Option<T>) -> T {
    let found = async {
        loop {
            if let Some(picked) = picks(hears.events.recv().await.expect("floon runs")) {
                return picked;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), found).await.expect("told")
}

async fn workspace(hears: &mut Client, tabs: usize) -> Arc<Workspace> {
    next(hears, |event| match event {
        Event::Model { workspace, .. } if workspace.projects[0].tabs.len() == tabs => {
            Some(workspace)
        }
        _ => None,
    })
    .await
}

async fn content(hears: &mut Client) -> Arc<PluginContent> {
    next(hears, |event| match event {
        Event::PluginView { content, .. } => Some(content),
        _ => None,
    })
    .await
}

async fn shown(plugins: &mut PluginServer) -> BTreeSet<PluginViewIn> {
    loop {
        let asked = tokio::time::timeout(Duration::from_secs(10), plugins.next()).await;
        match asked.expect("asked").expect("floon runs") {
            ForPlugins::Shown(views) => return views,
            ForPlugins::Projects(_) => {}
            other => panic!("{other:?}"),
        }
    }
}

fn says(text: &str) -> PluginContent {
    PluginContent::Blocks(vec![PluginBlock::Heading {
        text: text.into(),
        icon: None,
        detail: None,
        expanded: None,
        status: None,
        level: 0,
        action: None,
    }])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_goes_to_all_that_show_it_and_to_no_phone() {
    let folder = tempfile::tempdir().unwrap();
    let engine::Started { handle, client: mut first, .. } =
        engine::start(store::Saved::default(), None, folder.path());
    let mut plugins = handle.serve_plugins();
    assert_eq!(shown(&mut plugins).await, BTreeSet::new());
    let board: Plugin = serde_json::from_value(serde_json::json!({
        "id": "board", "about": {"name": "Board", "description": "Tasks", "version": "1.0.0"},
        "source": {"folder": "/board"}, "enabled": true, "state": {"is": "running"},
        "access": {"rights": [], "net": [], "read": [], "write": [], "unlimited": false}, "full_access": false,
        "views": [{"id": "all", "title": "Tasks", "place": "tab"}],
    }))
    .unwrap();
    plugins.publish(Plugins { plugins: vec![board], ..Plugins::default() });

    let mut second = handle.connect(ClientOptions::INTERFACE);
    let mut phone = handle.connect(ClientOptions::device(Grant::Owner, Topics::INTERFACE));
    let project = workspace(&mut first, 1).await.projects[0].id;
    let view = PluginView { plugin: PluginId("board".into()), view: "all".into() };
    let at = PluginViewIn { view: view.clone(), project, apart: None };
    next(&mut first, |event| match event {
        Event::Plugins { plugins } if !plugins.plugins.is_empty() => Some(()),
        _ => None,
    })
    .await;

    // Its tab is there for interfaces, and not for a phone.
    first.connection.send(Command::OpenPage { project, view });
    let tabs = &workspace(&mut second, 2).await.projects[0].tabs;
    assert!(tabs[1].page().is_some());

    let watch = |client: &Client, views: Vec<PluginViewIn>| {
        client.connection.send(Command::WatchPlugins { views });
    };
    watch(&phone, vec![at.clone()]);
    watch(&first, vec![at.clone()]);
    assert_eq!(shown(&mut plugins).await, BTreeSet::from([at.clone()]));
    plugins.show(at.clone(), says("one"));
    assert_eq!(*content(&mut first).await, says("one"));
    // Who comes later is told at once, and the plugin asked nothing.
    watch(&second, vec![at.clone()]);
    assert_eq!(*content(&mut second).await, says("one"));
    plugins.show(at.clone(), says("two"));
    assert_eq!(*content(&mut first).await, says("two"));
    assert_eq!(*content(&mut second).await, says("two"));
    // It shows until the last one leaves it.
    watch(&first, Vec::new());
    drop(second);
    assert_eq!(shown(&mut plugins).await, BTreeSet::new());

    first.connection.send(Command::Shutdown);
    while let Some(event) = phone.events.recv().await {
        match event {
            Event::Model { workspace, .. } => {
                assert!(workspace.projects[0].tabs.iter().all(|tab| tab.page().is_none()));
            }
            Event::PluginView { .. } | Event::Plugins { .. } | Event::PluginNotice { .. } => {
                panic!("told a phone of {event:?}")
            }
            _ => {}
        }
    }
}

/// A plugin with a panel.
fn with_panel(id: &str, enabled: bool) -> Plugin {
    serde_json::from_value(serde_json::json!({
        "id": id, "about": {"name": id, "description": "", "version": "1.0.0"},
        "source": {"folder": "/plugin"}, "enabled": enabled, "state": {"is": "running"},
        "access": {"rights": [], "net": [], "read": [], "write": [], "unlimited": false},
        "full_access": false, "views": [{"id": "p", "title": "Panel", "place": "panel"}],
    }))
    .unwrap()
}

/// The first view `hears` is told of that `is_it`.
async fn view(hears: &mut Client, is_it: impl Fn(&View) -> bool) -> Arc<View> {
    next(hears, |event| match event {
        Event::Model { view, .. } if is_it(&view) => Some(view),
        _ => None,
    })
    .await
}

/// The panels of the user's sidebar on `side`, in the one project there is.
fn panels(view: &View, side: SidebarSide) -> Vec<Panel> {
    let arrangement = view.arrangement(&Workspace::default());
    arrangement.areas(side).iter().flat_map(model::Area::tabs).cloned().collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugins_panel_is_the_users_own_and_goes_with_the_plugin() {
    let folder = tempfile::tempdir().unwrap();
    let engine::Started { handle, client: mut first, .. } =
        engine::start(store::Saved::default(), None, folder.path());
    let mut plugins = handle.serve_plugins();
    let publish = |plugins: &mut PluginServer, all: Vec<Plugin>| {
        plugins.publish(Plugins { plugins: all, ..Plugins::default() });
    };
    publish(&mut plugins, vec![with_panel("logs", true), with_panel("ci", true)]);
    let panel =
        |id: &str| Panel::Plugin(PluginView { plugin: PluginId(id.into()), view: "p".into() });
    let does = |command: ViewCommand| first.connection.send(command.into());
    let [logs, ci] = ["logs", "ci"].map(panel);
    let above = Some(Panel::Projects);
    let place = Some(PanelPlace::NewArea { side: SidebarSide::Left, above });
    does(ViewCommand::OpenPanel { panel: logs.clone(), place });
    does(ViewCommand::OpenPanel { panel: ci.clone(), place: None });
    let shows_ci = |view: &View| panels(view, SidebarSide::Right).contains(&ci);
    let now = view(&mut first, shows_ci).await;
    assert_eq!(panels(&now, SidebarSide::Left), [logs.clone(), Panel::Projects]);

    // A phone may not know which plugins there are.
    let mut phone = handle.connect(ClientOptions::device(Grant::Owner, Topics::INTERFACE));
    let on_phone = view(&mut phone, |_| true).await;
    assert!(!on_phone.names_plugins());
    assert!(now.names_plugins());

    // Turned off, it keeps its place.
    publish(&mut plugins, vec![with_panel("logs", false), with_panel("ci", true)]);
    first.connection.send(ViewCommand::OpenPanel { panel: Panel::Git, place: None }.into());
    let shows_git = |view: &View| panels(view, SidebarSide::Right).contains(&Panel::Git);
    let now = view(&mut first, shows_git).await;
    assert_eq!(panels(&now, SidebarSide::Left), [logs, Panel::Projects]);
    // Removed, it leaves nothing behind.
    publish(&mut plugins, vec![with_panel("ci", true)]);
    let now = view(&mut first, |view| panels(view, SidebarSide::Left).len() == 1).await;
    assert_eq!(panels(&now, SidebarSide::Left), [Panel::Projects]);
}
