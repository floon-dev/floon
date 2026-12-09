//! The engine with real terminals.

use std::{sync::Arc, time::Duration};

use engine::{ClientKind, Connection, SessionsSent};
use model::{Axis, View, Workspace};
use protocol::{
    Command, ErrorCode, Event, PaneInput, RequestId, Role, ViewCommand,
    wire::{ClientMessage, Hello, PROTOCOL_VERSION, ServerMessage},
};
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
                Event::Error { message, .. } => panic!("engine error: {message}"),
                _ => {}
            }
        }
    })
    .await
    .expect("the expected change");
}

/// The workspace and the client's view, which the engine sends first.
async fn first_model(events: &mut UnboundedReceiver<Event>) -> (Arc<Workspace>, Arc<View>) {
    match events.recv().await {
        Some(Event::Model { workspace, view }) => (workspace, view),
        other => panic!("not the model first: {other:?}"),
    }
}

/// The first event `pick` takes, skipping others.
async fn next<T>(events: &mut UnboundedReceiver<Event>, pick: impl Fn(Event) -> Option<T>) -> T {
    timeout(Duration::from_secs(10), async {
        loop {
            if let Some(found) = pick(events.recv().await.expect("engine running")) {
                return found;
            }
        }
    })
    .await
    .expect("the expected event")
}

fn panes_shown(workspace: &Workspace, view: &View) -> usize {
    view.active_tab(workspace).map_or(0, |tab| tab.panes.len())
}

fn type_line(engine: &Connection, pane: model::PaneId, text: &str) {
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
    let (mut workspace, mut view) = first_model(&mut started.client.events).await;
    let first = view.focused_pane(&workspace).expect("default project with a pane");

    started.client.connection.send(Command::SplitPane {
        pane: first,
        axis: Axis::Horizontal,
        launch: None,
    });
    // The new pane gets the focus.
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, v| {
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
    type_line(&started.client.connection, second, "sleep 30 & exit");
    // The exited pane is closed, though its job keeps the terminal open.
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, v| {
        panes_shown(w, v) == 1 && v.focused_pane(w) == Some(first)
    })
    .await;

    started.client.connection.send(Command::Shutdown);
    timeout(Duration::from_secs(10), async {
        while !matches!(started.client.events.recv().await, Some(Event::ShutdownComplete) | None) {}
    })
    .await
    .expect("shutdown completes");

    let saved = store.load().unwrap().expect("workspace saved");
    assert_eq!(saved.view.focused_pane(&saved.workspace), Some(first));
}

/// The error answering `request`, skipping other events.
async fn error_for(events: &mut UnboundedReceiver<Event>, request: RequestId) -> ErrorCode {
    timeout(Duration::from_secs(10), async {
        loop {
            if let Event::Error { request: Some(id), code, .. } = events.recv().await.unwrap()
                && id == request
            {
                return code;
            }
        }
    })
    .await
    .expect("an error")
}

#[tokio::test(flavor = "multi_thread")]
async fn clients_have_their_own_view_and_their_own_answers() {
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let (mut workspace, mut view) = first_model(&mut started.client.events).await;
    let mut phone = started.handle.connect(ClientKind::Remote(Role::Owner));
    let (mut phone_workspace, mut phone_view) = first_model(&mut phone.events).await;

    // A second project, made by the phone: the phone shows it, the
    // terminal interface stays where it was.
    let other = tempfile::tempdir().unwrap();
    let root = other.path().to_owned();
    phone.connection.send(Command::CreateProject { name: Some("other".into()), root });
    wait_for(&mut phone.events, &mut phone_workspace, &mut phone_view, |w, v| {
        w.projects.len() == 2 && v.active_project(w).is_some_and(|p| p.name == "other")
    })
    .await;
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, _| w.projects.len() == 2)
        .await;
    assert_eq!(view.active_project(&workspace).map(|p| p.id), Some(workspace.projects[0].id));

    // What is not a folder is refused, to the one who asked.
    let missing = dir.path().join("missing");
    let request = phone.connection.send(Command::CreateProject { name: None, root: missing });
    assert_eq!(error_for(&mut phone.events, request).await, ErrorCode::NotAFolder);

    // A phone cannot stop floon.
    let request = phone.connection.send(Command::Shutdown);
    assert_eq!(error_for(&mut phone.events, request).await, ErrorCode::NotAllowed);

    // Nor tie the engine up with a list longer than any screen shows.
    let folders = vec![dir.path().to_owned(); protocol::MOST_NAMED + 1];
    let request = phone.connection.send(Command::WatchFolders { folders });
    assert_eq!(error_for(&mut phone.events, request).await, ErrorCode::NotAllowed);
    let first = workspace.projects[0].id;
    phone.connection.send(ViewCommand::SelectProject { project: first }.into());
    wait_for(&mut phone.events, &mut phone_workspace, &mut phone_view, |w, v| {
        v.active_project(w).is_some_and(|p| p.id == first)
    })
    .await;

    // None of the phone's errors reached the terminal interface.
    while let Ok(event) = started.client.events.try_recv() {
        assert!(!matches!(event, Event::Error { .. }), "{event:?}");
    }
    started.client.connection.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_gets_what_others_watched_before() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "a").unwrap();
    let folder = dir.path().to_owned();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let watch = Command::WatchFolders { folders: vec![folder.clone()] };
    started.client.connection.send(watch.clone());
    let listed = |event| match event {
        Event::Folder { path, folder } => Some((path, folder)),
        _ => None,
    };
    let (path, listing) = next(&mut started.client.events, listed).await;
    assert_eq!(path, folder);

    // The folder is watched already: the phone gets its listing at once.
    let mut phone = started.handle.connect(ClientKind::Remote(Role::Owner));
    phone.connection.send(watch);
    assert_eq!(next(&mut phone.events, listed).await, (folder, listing));
    started.client.connection.send(Command::Shutdown);
}

/// The events a client is sent as it connects, up to its overview, which
/// comes last.
async fn until_overview(events: &mut UnboundedReceiver<Event>) -> Vec<Event> {
    timeout(Duration::from_secs(10), async {
        let mut seen = Vec::new();
        loop {
            let event = events.recv().await.expect("engine running");
            let last = matches!(event, Event::Overview { .. });
            seen.push(event);
            if last {
                return seen;
            }
        }
    })
    .await
    .expect("an overview")
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_sessions_reach_a_phone_that_asks_for_them_only_while_it_watches() {
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let sessions = |event| match event {
        Event::Sessions { sessions } => Some(sessions),
        _ => None,
    };
    // floon's own interface, and an app that does not ask, are sent them.
    next(&mut started.client.events, sessions).await;
    let mut always = started.handle.connect(ClientKind::Remote(Role::Owner));
    let seen = until_overview(&mut always.events).await;
    assert!(seen.iter().any(|event| matches!(event, Event::Sessions { .. })));

    let mut phone =
        started.handle.connect_with(ClientKind::Remote(Role::Owner), SessionsSent::WhileWatched);
    let seen = until_overview(&mut phone.events).await;
    assert!(!seen.iter().any(|event| matches!(event, Event::Sessions { .. })), "{seen:?}");
    phone.connection.send(Command::WatchSessions { watch: true });
    next(&mut phone.events, sessions).await;
    started.client.connection.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn overviews_follow_each_clients_view() {
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let (mut workspace, mut view) = first_model(&mut started.client.events).await;
    let project = workspace.projects[0].id;
    let mut phone = started.handle.connect(ClientKind::Remote(Role::Owner));
    let overview = |event| match event {
        Event::Overview { overview } => Some(overview),
        _ => None,
    };
    assert_eq!(next(&mut phone.events, overview).await.projects, [project]);

    // The phone hides the project marked to hide; the terminal interface
    // still shows it. One project at least always shows.
    let other = tempfile::tempdir().unwrap();
    let root = other.path().to_owned();
    started.client.connection.send(Command::CreateProject { name: None, root });
    let hideable = Command::SetProjectHideable { project, hideable: true };
    started.client.connection.send(hideable);
    phone.connection.send(ViewCommand::SetHiding { hiding: true }.into());
    let hidden =
        next(&mut phone.events, |event| overview(event).filter(|overview| overview.hidden == 1))
            .await;
    assert_eq!(hidden.projects.len(), 1);
    assert!(!hidden.projects.contains(&project));
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, _| w.projects[0].hideable)
        .await;
    assert!(view.shows(&workspace, &workspace.projects[0]));

    // floon's own interface works its overview out itself.
    while let Ok(event) = started.client.events.try_recv() {
        assert!(!matches!(event, Event::Overview { .. }), "{event:?}");
    }
    started.client.connection.send(Command::Shutdown);
}

/// The next message a client in another process gets that `pick` takes.
async fn next_message<T>(
    client: &mut engine::WireClient,
    pick: impl Fn(ServerMessage) -> Option<T>,
) -> T {
    timeout(Duration::from_secs(10), async {
        loop {
            if let Some(found) = pick(client.next().await.expect("connected")) {
                return found;
            }
        }
    })
    .await
    .expect("the expected message")
}

#[tokio::test(flavor = "multi_thread")]
async fn clients_in_other_processes_speak_the_wire_protocol() {
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let (mut workspace, mut view) = first_model(&mut started.client.events).await;
    let project = workspace.projects[0].id;
    started.client.connection.send(Command::CreateTab { project, launch: None, cwd: None });
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, v| panes_shown(w, v) == 1)
        .await;
    let pane = view.active_tab(&workspace).unwrap().panes[0].id;

    let mut phone = engine::WireClient::new(
        started.handle.clone(),
        started.screens.clone(),
        Role::Watcher,
        "9.9.9",
    )
    .with_attachments(dir.path().join("attachments"));
    phone.receive(ClientMessage::Request { id: RequestId(1), command: Command::Shutdown });
    let hello = Hello {
        protocol: PROTOCOL_VERSION,
        client: "test".into(),
        version: "1".into(),
        sessions_on_request: false,
    };
    phone.receive(ClientMessage::Hello(hello.clone()));
    let welcome = next_message(&mut phone, |m| match m {
        ServerMessage::Welcome { floon, attachments, .. } => Some((floon, attachments)),
        _ => None,
    });
    // A watcher writes no prompts, and so brings no files.
    assert_eq!(welcome.await, ("9.9.9".to_owned(), None));

    // Who writes prompts learns what files may come with them.
    let mut owner = engine::WireClient::new(
        started.handle.clone(),
        started.screens.clone(),
        Role::Owner,
        "9.9.9",
    )
    .with_attachments(dir.path().join("attachments"));
    owner.receive(ClientMessage::Hello(hello));
    let limits = next_message(&mut owner, |m| match m {
        ServerMessage::Welcome { attachments, .. } => Some(attachments),
        _ => None,
    });
    assert_eq!(limits.await.map(|limits| limits.files), Some(10));

    // Answers carry the client's own ids; a watcher may not write prompts.
    let prompt = Command::Prompt { pane, text: "hi".into(), attachments: Vec::new() };
    phone.receive(ClientMessage::Request { id: RequestId(41), command: prompt });
    let refused = next_message(&mut phone, |m| match m {
        ServerMessage::Event(Event::Error { request, code, .. }) => Some((request, code)),
        _ => None,
    });
    assert_eq!(refused.await, (Some(RequestId(41)), ErrorCode::NotAllowed));

    // A watched screen comes whole first.
    phone.receive(ClientMessage::WatchScreens { panes: vec![pane] });
    let screen = next_message(&mut phone, |m| match m {
        ServerMessage::Screen { pane: shown, update } => Some((shown, update.full)),
        _ => None,
    });
    assert_eq!(screen.await, (pane, true));
    started.client.connection.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn clients_of_another_protocol_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let started = engine::start(Saved::default(), None, dir.path());
    let mut phone =
        engine::WireClient::new(started.handle.clone(), started.screens.clone(), Role::Owner, "1");
    let hello = Hello {
        protocol: PROTOCOL_VERSION + 1,
        client: "test".into(),
        version: "1".into(),
        sessions_on_request: false,
    };
    phone.receive(ClientMessage::Hello(hello));
    assert!(matches!(phone.next().await, Some(ServerMessage::Refused { .. })));
    assert!(phone.ended());
    assert_eq!(phone.next().await, None);
    started.client.connection.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_a_pane_continues_is_shown_there_not_started_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::default();
    let project = workspace.add_project(None, dir.path().to_owned());
    let tab = workspace.add_tab(project, None).unwrap();
    let pane = workspace.find_tab(tab).unwrap().1.first_pane();
    // An id floon would not type into a shell: nothing starts as floon does.
    let id = "kept, not plain".to_owned();
    let session = model::SessionRef { agent: model::AgentKind::ClaudeCode, id: id.clone() };
    workspace.set_pane_session(pane, Some(session)).unwrap();
    let saved = Saved { workspace, view: View::default() };
    let mut started = engine::start(saved, None, dir.path());
    let (mut workspace, mut view) = first_model(&mut started.client.events).await;
    let tabs = workspace.project(project).unwrap().tabs.len();

    let launch = protocol::Launch::Resume { agent: model::AgentKind::ClaudeCode, id };
    started.client.connection.send(Command::CreateTab { project, launch: Some(launch), cwd: None });
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, v| {
        v.focused_pane(w) == Some(pane)
    })
    .await;
    assert_eq!(workspace.project(project).unwrap().tabs.len(), tabs);
}
