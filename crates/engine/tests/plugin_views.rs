//! What plugins show, with more than one interface and a phone: each view
//! is asked for once, goes to those that show it, and to no one else.

use std::{collections::BTreeSet, sync::Arc, time::Duration};

use engine::{Client, ClientOptions, ForPlugins, PluginServer};
use model::{PluginView, Workspace};
use protocol::{
    Command, Event, Grant, Plugin, PluginBlock, PluginContent, PluginId, PluginViewIn, Plugins,
    Topics,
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
    PluginContent::Blocks(vec![PluginBlock::Heading { text: text.into() }])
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
