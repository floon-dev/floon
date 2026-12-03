//! The engine with real terminals.

use std::{sync::Arc, time::Duration};

use model::{Axis, View, Workspace};
use protocol::{Command, Event, PaneInput};
use store::{Saved, StateStore};
use term::{KeyCode, KeyInput, Modifiers};
use tokio::{sync::mpsc::UnboundedReceiver, time::timeout};

/// Follows the workspace and view the engine publishes until `done` holds
/// for them. Other changes, such as folders the shells report, may come
/// first.
async fn wait_for(
    events: &mut UnboundedReceiver<Event>,
    workspace: &mut Arc<Workspace>,
    view: &mut Arc<View>,
    done: impl Fn(&Workspace, &View) -> bool,
) {
    timeout(Duration::from_secs(10), async {
        while !done(workspace, view) {
            match events.recv().await.expect("engine running") {
                Event::Model { workspace: new_workspace, view: new_view } => {
                    *workspace = new_workspace;
                    *view = new_view;
                }
                Event::Error { message } => panic!("engine error: {message}"),
                _ => {}
            }
        }
    })
    .await
    .expect("the expected change");
}

fn panes_shown(workspace: &Workspace, view: &View) -> usize {
    view.active_tab(workspace).map_or(0, |tab| tab.panes.len())
}

fn type_line(engine: &engine::EngineHandle, pane: model::PaneId, text: &str) {
    for c in text.chars() {
        let key = KeyInput::new(KeyCode::Char(c), Modifiers::empty());
        engine.send(Command::Pane { pane, input: PaneInput::Key(key) });
    }
    let enter = KeyInput::new(KeyCode::Enter, Modifiers::empty());
    engine.send(Command::Pane { pane, input: PaneInput::Key(enter) });
}

#[tokio::test(flavor = "multi_thread")]
async fn splits_closes_exited_panes_and_saves_on_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let store = StateStore::new(dir.path().join("state.json"));
    let mut started = engine::start(Saved::default(), Some(store.clone()), dir.path());
    let (mut workspace, mut view) = (Arc::clone(&started.workspace), Arc::clone(&started.view));
    let first = view.focused_pane(&workspace).expect("default project with a pane");

    started.handle.send(Command::SplitPane { pane: first, axis: Axis::Horizontal, launch: None });
    // The new pane gets the focus.
    wait_for(&mut started.events, &mut workspace, &mut view, |w, v| {
        panes_shown(w, v) == 2 && v.focused_pane(w) != Some(first)
    })
    .await;
    let second = view.focused_pane(&workspace).unwrap();

    // Wait until the second shell has drawn something, then end it,
    // leaving a job behind that keeps the terminal open.
    timeout(Duration::from_secs(10), async {
        while started.screens.screen(second).is_none_or(|s| s.cursor().is_none()) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("second shell starts");
    type_line(&started.handle, second, "sleep 30 & exit");
    // The exited pane is closed, though its job keeps the terminal open.
    wait_for(&mut started.events, &mut workspace, &mut view, |w, v| {
        panes_shown(w, v) == 1 && v.focused_pane(w) == Some(first)
    })
    .await;

    started.handle.send(Command::Shutdown);
    timeout(Duration::from_secs(10), async {
        while !matches!(started.events.recv().await, Some(Event::ShutdownComplete) | None) {}
    })
    .await
    .expect("shutdown completes");

    let saved = store.load().unwrap().expect("workspace saved");
    assert_eq!(saved.view.focused_pane(&saved.workspace), Some(first));
}
