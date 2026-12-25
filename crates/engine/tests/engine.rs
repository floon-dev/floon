//! The engine with real terminals.

use std::{sync::Arc, time::Duration};

use engine::{ClientOptions, Connection, SessionsSent};
use model::{Axis, View, Workspace};
use protocol::{
    AskKind, Command, DatabaseReply, DatabaseRequest, DeviceRequest, Devices, DiskReply,
    DiskRequest, ErrorCode, Event, Grant, PaneInput, RequestId, Unshare, UpdateRequest, Value,
    ViewCommand, VisitRequest, Visits, WindowUse,
    edits::{Edits, RowEdit, RowId},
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
    view.active_tab(workspace).map_or(0, |tab| tab.panes().len())
}

fn type_line(engine: &Connection, pane: model::PaneId, text: &str) {
    for c in text.chars() {
        let key = KeyInput::new(KeyCode::Char(c), Modifiers::empty());
        engine.send(Command::Pane { pane, input: PaneInput::Key(key) });
    }
    let enter = KeyInput::new(KeyCode::Enter, Modifiers::empty());
    engine.send(Command::Pane { pane, input: PaneInput::Key(enter) });
}

/// Runs a stand-in agent in `pane`; see [`engine::testing::start_agent`].
async fn start_agent(started: &mut engine::Started, dir: &std::path::Path, pane: model::PaneId) {
    engine::testing::start_agent(&mut started.client, dir, pane).await;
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
    let mut phone = started.handle.connect(ClientOptions::device(Grant::Owner));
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
    let mut phone = started.handle.connect(ClientOptions::device(Grant::Owner));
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
    let mut always = started.handle.connect(ClientOptions::device(Grant::Owner));
    let seen = until_overview(&mut always.events).await;
    assert!(seen.iter().any(|event| matches!(event, Event::Sessions { .. })));

    let mut phone = started.handle.connect(ClientOptions {
        sessions: SessionsSent::WhileWatched,
        ..ClientOptions::device(Grant::Owner)
    });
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
    let mut phone = started.handle.connect(ClientOptions::device(Grant::Owner));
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
    let pane = view.active_tab(&workspace).unwrap().panes()[0].id;

    let mut phone = engine::WireClient::new(
        started.handle.clone(),
        started.screens.clone(),
        Grant::Guest(model::PersonId::new()),
        "9.9.9",
    )
    .with_attachments(dir.path().join("attachments"));
    phone.receive(ClientMessage::Request { id: RequestId(1), command: Command::Shutdown });
    let hello = Hello {
        protocol: PROTOCOL_VERSION,
        client: "test".into(),
        version: "1".into(),
        sessions_on_request: false,
        follow_view: false,
    };
    phone.receive(ClientMessage::Hello(hello.clone()));
    let welcome = next_message(&mut phone, |m| match m {
        ServerMessage::Welcome { floon, attachments, .. } => Some((floon, attachments)),
        _ => None,
    });
    // A guest brings no files.
    assert_eq!(welcome.await, ("9.9.9".to_owned(), None));

    // The owner learns what files may come with prompts.
    let mut owner = engine::WireClient::new(
        started.handle.clone(),
        started.screens.clone(),
        Grant::Owner,
        "9.9.9",
    )
    .with_attachments(dir.path().join("attachments"));
    owner.receive(ClientMessage::Hello(hello));
    let limits = next_message(&mut owner, |m| match m {
        ServerMessage::Welcome { attachments, .. } => Some(attachments),
        _ => None,
    });
    assert_eq!(limits.await.map(|limits| limits.files), Some(10));

    // Answers carry the client's own ids; a guest of no session may not
    // write prompts.
    let prompt = Command::Prompt { pane, text: "hi".into(), attachments: Vec::new() };
    phone.receive(ClientMessage::Request { id: RequestId(41), command: prompt });
    let refused = next_message(&mut phone, |m| match m {
        ServerMessage::Event(Event::Error { request, code, .. }) => Some((request, code)),
        _ => None,
    });
    assert_eq!(refused.await, (Some(RequestId(41)), ErrorCode::NotAllowed));
    // Nor is it sent the pane's screen, which it may ask for.
    phone.receive(ClientMessage::WatchScreens { panes: vec![pane] });
    let stop = Command::Interrupt { pane };
    phone.receive(ClientMessage::Request { id: RequestId(42), command: stop });
    next_message(&mut phone, |m| match m {
        ServerMessage::Screen { .. } => panic!("a screen not shared with the guest"),
        ServerMessage::Event(Event::Error { request: Some(RequestId(42)), .. }) => Some(()),
        _ => None,
    })
    .await;

    // A watched screen comes whole first.
    owner.receive(ClientMessage::WatchScreens { panes: vec![pane] });
    let screen = next_message(&mut owner, |m| match m {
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
        engine::WireClient::new(started.handle.clone(), started.screens.clone(), Grant::Owner, "1");
    let hello = Hello {
        protocol: PROTOCOL_VERSION + 1,
        client: "test".into(),
        version: "1".into(),
        sessions_on_request: false,
        follow_view: false,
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
    let pane = workspace.find_tab(tab).unwrap().1.first_pane().unwrap();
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

#[tokio::test(flavor = "multi_thread")]
async fn a_guest_joins_one_session_sees_only_it_and_writes_when_let() {
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let (mut workspace, mut view) = first_model(&mut started.client.events).await;
    let shared = view.focused_pane(&workspace).unwrap();
    started.client.connection.send(Command::SplitPane {
        pane: shared,
        axis: Axis::Vertical,
        launch: None,
    });
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, v| panes_shown(w, v) == 2)
        .await;
    start_agent(&mut started, dir.path(), shared).await;
    let owner = &mut started.client;

    // The owner shares; the part of floon that took the guest's
    // connection asks for them, and the owner lets them in.
    owner.connection.send(Command::Share { pane: shared });
    let invite = next(&mut owner.events, |event| match event {
        Event::Sharing { invites, .. } => invites.first().map(|invite| invite.id),
        _ => None,
    })
    .await;
    let join = Command::AskToJoin {
        invite,
        name: "Ana".into(),
        device: "Pixel 9".into(),
        platform: "android".into(),
        code: "1234".into(),
        person: None,
    };
    let request = owner.connection.send(join);
    let ask = next(&mut owner.events, |event| match event {
        Event::Asked { request: asked, ask } if asked == request => Some(ask),
        _ => None,
    })
    .await;
    owner.connection.send(Command::Allow { ask });
    let ana = next(&mut owner.events, |event| match event {
        Event::Joined { ask: joined, person } if joined == ask => person,
        _ => None,
    })
    .await;

    // The guest is told their session, and nothing of the rest.
    let mut guest = started.handle.connect(ClientOptions::device(Grant::Guest(ana)));
    let sessions = next(&mut guest.events, |event| match event {
        Event::Model { .. } | Event::Sessions { .. } | Event::GitBusy { .. } => {
            panic!("a guest told the owner's state: {event:?}")
        }
        Event::Shared { sessions } => Some(sessions),
        _ => None,
    })
    .await;
    assert_eq!(sessions.iter().map(|session| session.pane).collect::<Vec<_>>(), [shared]);
    assert!(!sessions[0].writes);
    // What its agent does comes with it, and only of their session.
    let activity = next(&mut guest.events, |event| match event {
        Event::Activity { activity } if activity.panes.contains_key(&shared) => Some(activity),
        _ => None,
    })
    .await;
    assert!(activity.panes.keys().all(|pane| *pane == shared), "{activity:?}");
    // An owner's device connecting now is told the sharing as it is.
    let mut phone = started.handle.connect(ClientOptions::device(Grant::Owner));
    let online = next(&mut phone.events, |event| match event {
        Event::Sharing { presence, .. } => Some(presence.online.clone()),
        _ => None,
    })
    .await;
    assert_eq!(online, [ana]);
    let other = view
        .active_tab(&workspace)
        .unwrap()
        .panes()
        .iter()
        .map(|p| p.id)
        .find(|p| *p != shared)
        .unwrap();
    let request = guest.connection.send(Command::ClosePane { pane: other });
    assert_eq!(error_for(&mut guest.events, request).await, ErrorCode::NotAllowed);
    let prompt = Command::Prompt { pane: shared, text: "hi".into(), attachments: Vec::new() };
    let request = guest.connection.send(prompt.clone());
    assert_eq!(error_for(&mut guest.events, request).await, ErrorCode::NotAllowed);

    // They ask to write; the owner lets them.
    guest.connection.send(Command::AskToWrite { pane: shared });
    let ask = next(&mut started.client.events, |event| match event {
        Event::Sharing { asks, .. } => {
            asks.iter().find(|ask| ask.kind == AskKind::Write { person: ana }).map(|ask| ask.id)
        }
        _ => None,
    })
    .await;
    started.client.connection.send(Command::Allow { ask });
    next(&mut guest.events, |event| match event {
        Event::Shared { sessions } if sessions[0].writes => Some(()),
        _ => None,
    })
    .await;
    // Writing now, their prompt is taken.
    let request = guest.connection.send(prompt);
    taken(&mut guest.events, request).await;

    // Taken out, they are told so at once.
    started.client.connection.send(Command::RemoveGuest { pane: shared, person: ana });
    let why = next(&mut guest.events, |event| match event {
        Event::Unshared { pane, why } if pane == shared => Some(why),
        _ => None,
    })
    .await;
    assert_eq!(why, Unshare::Removed);
    started.client.connection.send(Command::Shutdown);
}

/// Waits until `request` is taken; panics if it is refused.
async fn taken(events: &mut UnboundedReceiver<Event>, request: RequestId) {
    next(events, |event| match event {
        Event::Taken { request: taken } if taken == request => Some(()),
        Event::Error { request: Some(id), message, .. } if id == request => {
            panic!("refused: {message}")
        }
        _ => None,
    })
    .await;
}

/// Opens an invite to `pane` from `owner`, floon's own interface.
async fn open_invite(owner: &mut engine::Client, pane: model::PaneId) -> protocol::InviteId {
    owner.connection.send(Command::Share { pane });
    next(&mut owner.events, |event| match event {
        Event::Sharing { invites, .. } => {
            invites.iter().find(|invite| invite.pane == pane).map(|invite| invite.id)
        }
        _ => None,
    })
    .await
}

/// What floon's service that took a guest's connection says: `name`
/// asks to join through `invite`, as `person` if they joined before.
fn ask_to_join(invite: protocol::InviteId, name: &str, person: Option<model::PersonId>) -> Command {
    Command::AskToJoin {
        invite,
        name: name.into(),
        device: "Pixel 9".into(),
        platform: "android".into(),
        code: "123 456".into(),
        person,
    }
}

/// `name` joins through `invite`, asked by `service`, as `known` if
/// they joined before, the owner allowing it; their person.
async fn joins(
    service: &mut engine::Client,
    invite: protocol::InviteId,
    name: &str,
    known: Option<model::PersonId>,
) -> model::PersonId {
    let request = service.connection.send(ask_to_join(invite, name, known));
    let ask = next(&mut service.events, |event| match event {
        Event::Asked { request: asked, ask } if asked == request => Some(ask),
        _ => None,
    })
    .await;
    service.connection.send(Command::Allow { ask });
    next(&mut service.events, |event| match event {
        Event::Joined { ask: joined, person } if joined == ask => person,
        _ => None,
    })
    .await
}

/// The reason `pane` is no longer shared with the guest of `events`.
async fn unshared(events: &mut UnboundedReceiver<Event>, pane: model::PaneId) -> Unshare {
    next(events, |event| match event {
        Event::Unshared { pane: gone, why } if gone == pane => Some(why),
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn joins_are_asked_by_floon_alone_and_answered_by_the_owner() {
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let (mut workspace, mut view) = first_model(&mut started.client.events).await;
    let pane = view.focused_pane(&workspace).unwrap();
    start_agent(&mut started, dir.path(), pane).await;
    let mut service = started.handle.connect(ClientOptions::SERVICE);
    let invite = open_invite(&mut service, pane).await;

    // The owner's phone may not ask for someone to join.
    let mut phone = started.handle.connect(ClientOptions::device(Grant::Owner));
    let request = phone.connection.send(ask_to_join(invite, "Eve", None));
    assert_eq!(error_for(&mut phone.events, request).await, ErrorCode::NotAllowed);

    // Denied, no one joins.
    let request = service.connection.send(ask_to_join(invite, "Eve", None));
    let ask = next(&mut service.events, |event| match event {
        Event::Asked { request: asked, ask } if asked == request => Some(ask),
        _ => None,
    })
    .await;
    started.client.connection.send(Command::Deny { ask });
    let person = next(&mut service.events, |event| match event {
        Event::Joined { ask: joined, person } if joined == ask => Some(person),
        _ => None,
    })
    .await;
    assert_eq!(person, None);

    // Cancelled, the invite lets no one ask.
    started.client.connection.send(Command::CancelInvite { invite });
    next(&mut service.events, |event| match event {
        Event::Sharing { invites, .. } if invites.is_empty() => Some(()),
        _ => None,
    })
    .await;
    let request = service.connection.send(ask_to_join(invite, "Eve", None));
    assert_eq!(error_for(&mut service.events, request).await, ErrorCode::NotFound);

    // No more invites are open at once than the relay keeps.
    for _ in 0..protocol::MOST_INVITES {
        started.client.connection.send(Command::SplitPane {
            pane,
            axis: Axis::Vertical,
            launch: None,
        });
    }
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, v| {
        panes_shown(w, v) == protocol::MOST_INVITES + 1
    })
    .await;
    let panes: Vec<_> = view.active_tab(&workspace).unwrap().panes().iter().map(|p| p.id).collect();
    for pane in &panes {
        if *pane != panes[0] {
            start_agent(&mut started, dir.path(), *pane).await;
        }
    }
    for pane in &panes[..protocol::MOST_INVITES] {
        open_invite(&mut service, *pane).await;
    }
    let last = panes[protocol::MOST_INVITES];
    let request = service.connection.send(Command::Share { pane: last });
    assert_eq!(error_for(&mut service.events, request).await, ErrorCode::NotAllowed);
    started.client.connection.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn guests_out_of_a_session_hear_why_and_nothing_more_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let (mut workspace, mut view) = first_model(&mut started.client.events).await;
    let shared = view.focused_pane(&workspace).unwrap();
    started.client.connection.send(Command::SplitPane {
        pane: shared,
        axis: Axis::Vertical,
        launch: None,
    });
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, v| panes_shown(w, v) == 2)
        .await;
    let other = view.focused_pane(&workspace).unwrap();
    start_agent(&mut started, dir.path(), shared).await;
    start_agent(&mut started, dir.path(), other).await;
    let mut service = started.handle.connect(ClientOptions::SERVICE);
    let invite = open_invite(&mut service, shared).await;
    let ana = joins(&mut service, invite, "Ana", None).await;
    let ben = joins(&mut service, invite, "Ben", None).await;
    let invite = open_invite(&mut service, other).await;
    assert_eq!(joins(&mut service, invite, "Ana", Some(ana)).await, ana);
    let mut ana_phone = started.handle.connect(ClientOptions::device(Grant::Guest(ana)));
    let mut ben_phone = started.handle.connect(ClientOptions::device(Grant::Guest(ben)));
    let owner = &started.client.connection;

    // Ana writes until Ben is let write instead: she is refused then.
    owner.send(Command::GiveWriting { pane: shared, person: ana });
    owner.send(Command::GiveWriting { pane: shared, person: ben });
    next(&mut ana_phone.events, |event| match event {
        Event::Shared { sessions } => sessions
            .iter()
            .any(|session| {
                session.pane == shared && session.guests.iter().any(|g| g.writes && !g.you)
            })
            .then_some(()),
        _ => None,
    })
    .await;
    let prompt = Command::Prompt { pane: shared, text: "hi".into(), attachments: Vec::new() };
    let request = ana_phone.connection.send(prompt);
    let refused = next(&mut ana_phone.events, |event| match event {
        Event::Error { request: Some(id), message, .. } if id == request => Some(message),
        _ => None,
    })
    .await;
    assert_eq!(refused, "Ask to write first");
    let request = ana_phone.connection.send(Command::ClosePane { pane: shared });
    let refused = next(&mut ana_phone.events, |event| match event {
        Event::Error { request: Some(id), message, .. } if id == request => Some(message),
        _ => None,
    })
    .await;
    assert_eq!(refused, "Only the owner can do that");

    // Removed from one session, Ana keeps the other, and hears nothing
    // more of the first.
    owner.send(Command::RemoveGuest { pane: shared, person: ana });
    assert_eq!(unshared(&mut ana_phone.events, shared).await, Unshare::Removed);
    owner.send(Command::Pane { pane: shared, input: PaneInput::Paste("echo still here\n".into()) });
    owner.send(Command::SplitPane { pane: shared, axis: Axis::Horizontal, launch: None });
    let activity = next(&mut ana_phone.events, |event| match event {
        Event::Attention { pane, .. } | Event::Conversation { pane, .. } if pane == shared => {
            panic!("told of a session she left")
        }
        Event::Activity { activity } => Some(activity),
        _ => None,
    })
    .await;
    assert!(activity.panes.keys().all(|pane| *pane == other), "{activity:?}");
    let request = ana_phone.connection.send(Command::WatchConversations { panes: vec![shared] });
    assert_eq!(error_for(&mut ana_phone.events, request).await, ErrorCode::NotAllowed);

    // Ben leaves; closing the pane ends Ana's other session.
    ben_phone.connection.send(Command::Leave { pane: shared });
    assert_eq!(unshared(&mut ben_phone.events, shared).await, Unshare::Left);
    owner.send(Command::ClosePane { pane: other });
    assert_eq!(unshared(&mut ana_phone.events, other).await, Unshare::Ended);
    // In no session, they are forgotten.
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, _| w.people.is_empty())
        .await;
    started.client.connection.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_agent_sessions_are_shared_and_a_share_ends_with_its_agent() {
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let (workspace, view) = first_model(&mut started.client.events).await;
    let pane = view.focused_pane(&workspace).unwrap();
    let mut service = started.handle.connect(ClientOptions::SERVICE);

    // A plain shell is not shared.
    let request = service.connection.send(Command::Share { pane });
    assert_eq!(error_for(&mut service.events, request).await, ErrorCode::NoAgent);

    // An agent's session is; once its agent ends, so does the share: the
    // guest is told, and the invite is gone.
    start_agent(&mut started, dir.path(), pane).await;
    let invite = open_invite(&mut service, pane).await;
    let ana = joins(&mut service, invite, "Ana", None).await;
    let mut ana_phone = started.handle.connect(ClientOptions::device(Grant::Guest(ana)));
    next(&mut ana_phone.events, |event| match event {
        Event::Shared { sessions } if !sessions.is_empty() => Some(()),
        _ => None,
    })
    .await;
    open_invite(&mut service, pane).await;
    engine::testing::end_agent(&mut started.client, pane).await;
    assert_eq!(unshared(&mut ana_phone.events, pane).await, Unshare::Ended);
    next(&mut service.events, |event| match event {
        Event::Sharing { invites, .. } if invites.is_empty() => Some(()),
        _ => None,
    })
    .await;
    started.client.connection.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_share_restored_reaches_its_guests_only_once_its_agent_runs() {
    // As floon starts again: a shared pane, its guest writing, and no
    // agent running there yet.
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::default();
    let project = workspace.add_project(None, dir.path().to_owned());
    let tab = workspace.add_tab(project, None).unwrap();
    let pane = workspace.find_tab(tab).unwrap().1.first_pane().unwrap();
    let ana = workspace.add_person("Ana");
    workspace.add_guest(pane, ana).unwrap();
    workspace.give_writing(pane, ana).unwrap();
    let saved = Saved { workspace, view: View::default() };
    let mut started = engine::start(saved, None, dir.path());
    let mut guest = started.handle.connect(ClientOptions::device(Grant::Guest(ana)));

    // She is in it, waiting: what she types reaches no shell.
    next(&mut guest.events, |event| match event {
        Event::Shared { sessions } if sessions.first()?.waiting_for_agent => Some(()),
        _ => None,
    })
    .await;
    let typed = Command::Pane { pane, input: PaneInput::Paste("ls\n".into()) };
    let request = guest.connection.send(typed.clone());
    assert_eq!(error_for(&mut guest.events, request).await, ErrorCode::NoAgent);
    let request = guest.connection.send(Command::WatchConversations { panes: vec![pane] });
    assert_eq!(error_for(&mut guest.events, request).await, ErrorCode::NoAgent);

    // Its agent runs: she reaches it.
    start_agent(&mut started, dir.path(), pane).await;
    next(&mut guest.events, |event| match event {
        Event::Shared { sessions } if !sessions.first()?.waiting_for_agent => Some(()),
        _ => None,
    })
    .await;
    let prompt = Command::Prompt { pane, text: "hi".into(), attachments: Vec::new() };
    let request = guest.connection.send(prompt);
    taken(&mut guest.events, request).await;
    started.client.connection.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn tables_and_consoles_are_tabs_this_computer_alone_sees() {
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let (mut workspace, mut view) = first_model(&mut started.client.events).await;
    let local = &started.client.connection;
    local.send(Command::CreateProject { name: Some("shop".into()), root: dir.path().into() });
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, _| w.projects.len() == 1)
        .await;
    let project = workspace.projects[0].id;
    let first = workspace.projects[0].tabs[0].id;
    let sheet = model::Sheet {
        connection: "env".into(),
        database: "shop".into(),
        table: Some("users".into()),
    };

    // Opened, a table's tab is shown, last; opened again, the same.
    local.send(Command::OpenSheet { project, sheet: sheet.clone() });
    local.send(Command::OpenSheet { project, sheet: sheet.clone() });
    local.send(Command::CreateTab { project, launch: None, cwd: None });
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, _| {
        w.projects[0].tabs.len() == 3
    })
    .await;
    let tabs: Vec<_> = workspace.projects[0].tabs.iter().map(|tab| tab.id).collect();
    let (table, last) = (tabs[1], tabs[2]);
    assert_eq!(workspace.projects[0].tabs[1].sheet(), Some(&sheet));
    local.send(Command::OpenSheet { project, sheet: sheet.clone() });
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, v| {
        v.active_tab(w).is_some_and(|tab| tab.id == table)
    })
    .await;
    assert_eq!(workspace.projects[0].tabs.len(), 3);

    // A phone sees the terminals' tabs only, and cannot reach the table's.
    let mut phone = started.handle.connect(ClientOptions::device(Grant::Owner));
    let (mut phone_workspace, mut phone_view) = first_model(&mut phone.events).await;
    let seen = |w: &Workspace| w.projects[0].tabs.iter().map(|tab| tab.id).collect::<Vec<_>>();
    assert_eq!(seen(&phone_workspace), [first, last]);
    let overview = next(&mut phone.events, |event| match event {
        Event::Overview { overview } => Some(overview),
        _ => None,
    })
    .await;
    assert!(!overview.tabs.contains_key(&table), "{overview:?}");
    for command in [
        Command::OpenSheet { project, sheet },
        Command::CloseTab { tab: table },
        Command::Rename { target: model::Target::Tab(table), name: "x".into() },
        ViewCommand::SelectTab { tab: table }.into(),
    ] {
        let request = phone.connection.send(command);
        assert_eq!(error_for(&mut phone.events, request).await, ErrorCode::NotAllowed);
    }

    // The phone counts places among the tabs it sees.
    phone.connection.send(Command::MoveTab { tab: last, index: 0 });
    wait_for(&mut phone.events, &mut phone_workspace, &mut phone_view, |w, _| {
        seen(w) == [last, first]
    })
    .await;
    wait_for(&mut started.client.events, &mut workspace, &mut view, |w, _| {
        w.projects[0].tabs[0].id == last
    })
    .await;
    assert_eq!(seen(&workspace), [last, first, table]);
    started.client.connection.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn interfaces_manage_the_devices_that_another_part_serves_and_phones_do_not() {
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let devices = |event| match event {
        Event::Devices { devices } => Some(devices),
        _ => None,
    };
    // In a window that serves none, an interface is told so.
    assert!(!next(&mut started.client.events, devices).await.served);
    let pair = Command::Device(DeviceRequest::Pair);
    let request = started.client.connection.send(pair.clone());
    assert_eq!(error_for(&mut started.client.events, request).await, ErrorCode::NotAllowed);

    // Served, what an interface asks goes there, and how they are comes back.
    let mut server = started.handle.serve_devices();
    let mut phone = started.handle.connect(ClientOptions::device(Grant::Owner));
    started.client.connection.send(pair.clone());
    assert_eq!(server.next().await, Some(DeviceRequest::Pair));
    server.publish(Devices { served: true, ..Devices::default() });
    assert!(next(&mut started.client.events, devices).await.served);
    let mut later = started.handle.connect(ClientOptions::INTERFACE);
    assert!(next(&mut later.events, devices).await.served, "told on connecting too");

    // A phone manages no devices, and is told of none.
    let request = phone.connection.send(pair);
    let refused = timeout(Duration::from_secs(10), async {
        loop {
            match phone.events.recv().await.expect("engine running") {
                Event::Devices { .. } => panic!("a phone was told of the devices"),
                Event::Error { request: Some(of), code, .. } if of == request => return code,
                _ => {}
            }
        }
    });
    assert_eq!(refused.await.expect("an answer"), ErrorCode::NotAllowed);

    // Whether the user is there is said by interfaces alone.
    assert!(!started.handle.user_at_the_computer());
    let used = Command::WindowUse { change: WindowUse::Used };
    let request = phone.connection.send(used.clone());
    assert_eq!(error_for(&mut phone.events, request).await, ErrorCode::NotAllowed);
    assert!(!started.handle.user_at_the_computer());
    let used = later.connection.send(used);
    let after = later.connection.send(Command::Interrupt { pane: model::PaneId::new() });
    assert!(used < after);
    error_for(&mut later.events, after).await;
    assert!(started.handle.user_at_the_computer());
    started.client.connection.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_joined_reach_interfaces_and_not_phones() {
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let mut phone = started.handle.connect(ClientOptions::device(Grant::Owner));
    let (mut server, screens) = started.handle.serve_visits();
    let join = Command::Visit(VisitRequest::Join { link: "l".into(), name: "Ana".into() });
    let request = phone.connection.send(join.clone());
    assert_eq!(error_for(&mut phone.events, request).await, ErrorCode::NotAllowed);
    started.client.connection.send(join);
    assert!(matches!(server.next().await, Some(VisitRequest::Join { .. })));

    // Its screen shows to an interface, apart from floon's own terminals:
    // a phone is neither told of it nor finds it among those.
    server.publish(Visits { served: true, ..Visits::default() });
    let pane = model::PaneId::new();
    let screen = term::Screen::blank(term::GridSize::new(4, 2));
    screens.update(pane, &protocol::ScreenUpdate::between(None, &screen).unwrap());
    let changed = |event| matches!(event, Event::Screen { pane: of } if of == pane).then_some(());
    next(&mut started.client.events, changed).await;
    assert!(started.visited.screen(pane).is_some());
    assert!(started.screens.screen(pane).is_none());
    screens.forget([pane]);
    next(&mut started.client.events, changed).await;
    assert!(started.visited.screen(pane).is_none());
    let request = phone.connection.send(Command::Shutdown);
    loop {
        match timeout(Duration::from_secs(10), phone.events.recv()).await.unwrap().unwrap() {
            Event::Visits { .. } => panic!("a phone was told of the sessions joined"),
            Event::Screen { pane: of } if of == pane => panic!("a phone was told of a screen"),
            Event::Error { request: Some(of), .. } if of == request => break,
            _ => {}
        }
    }
    started.client.connection.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn interfaces_ask_about_the_disk_and_phones_do_not() {
    let dir = tempfile::tempdir().unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let mut phone = started.handle.connect(ClientOptions::device(Grant::Owner));
    let folder = DiskRequest::CheckFolder { folder: dir.path().to_owned() };
    let request = phone.connection.send(Command::Disk(folder.clone()));
    assert_eq!(error_for(&mut phone.events, request).await, ErrorCode::NotAllowed);
    let request = phone.connection.send(Command::Update(UpdateRequest::Check));
    assert_eq!(error_for(&mut phone.events, request).await, ErrorCode::NotAllowed);

    let client = &mut started.client;
    assert_eq!(ask(client, folder).await, DiskReply::Folder { root: dir.path().to_owned() });

    // An image is read only as a screenshot listed: once it is, in the
    // folder told, also when that is another later.
    let shots = dir.path().join("shots");
    std::fs::create_dir(&shots).unwrap();
    started.handle.watch_screenshots(Some(dir.path().join("before")));
    started.handle.watch_screenshots(Some(shots.clone()));
    let path = shots.join("one.png");
    let read = DiskRequest::ReadScreenshot { path: path.clone(), width: 8, height: 8 };
    // Answered once the folder is watched, as requests are taken in order.
    assert!(matches!(ask(client, read.clone()).await, DiskReply::Refused { .. }));
    std::fs::write(&path, PNG).unwrap();
    next(&mut client.events, |event| match event {
        Event::Screenshots { screenshots } => (screenshots[0].path == path).then_some(()),
        _ => None,
    })
    .await;
    assert!(matches!(ask(client, read).await, DiskReply::Picture { .. }));
    client.connection.send(Command::Shutdown);
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_to_a_table_are_held_for_every_interface_until_submitted() {
    let dir = tempfile::tempdir().unwrap();
    rusqlite::Connection::open(dir.path().join("shop.sqlite"))
        .unwrap()
        .execute_batch(
            "create table users (id integer primary key, name text not null);
             insert into users values (1, 'Ana'), (2, 'Ben');",
        )
        .unwrap();
    let env = "DB_CONNECTION=sqlite\nDB_DATABASE=shop.sqlite\n";
    std::fs::write(dir.path().join(".env"), env).unwrap();
    let mut started = engine::start(Saved::default(), None, dir.path());
    let client = &mut started.client;
    let (mut workspace, mut view) = first_model(&mut client.events).await;
    let project = workspace.projects[0].id;
    let writable =
        DatabaseRequest::SetWritable { project, connection: "env".into(), writable: true };
    assert_eq!(ask_database(client, writable).await, DatabaseReply::Done);
    let sheet = model::Sheet {
        connection: "env".into(),
        database: "shop".into(),
        table: Some("users".into()),
    };
    client.connection.send(Command::OpenSheet { project, sheet });
    wait_for(&mut client.events, &mut workspace, &mut view, |w, _| w.projects[0].tabs.len() == 2)
        .await;
    let tab = workspace.projects[0].tabs[1].id;

    let hold = |edit| DatabaseRequest::Hold { project, tab, edit };
    let rename = |id: &str, was: &str, name: &str| RowEdit::Set {
        row: RowId::Stored(vec![("id".into(), id.into())]),
        column: "name".into(),
        value: Value::Text(name.into()),
        was: Some(Value::Text(was.into())),
    };
    let reply = ask_database(client, hold(rename("1", "Ana", "Anna"))).await;
    let DatabaseReply::Held { edits } = reply else { panic!("{reply:?}") };
    assert_eq!(edits.rows(), 1);

    // One that connects later has them too, and tells of its own; a phone
    // is not told, and cannot ask.
    let mut other = started.handle.connect(ClientOptions::INTERFACE);
    assert_eq!(held(&mut other.events).await, edits);
    let reply = ask_database(&mut other, hold(rename("2", "Nobody", "Bea"))).await;
    let DatabaseReply::Held { edits } = reply else { panic!("{reply:?}") };
    assert_eq!(held(&mut client.events).await, edits);
    let mut phone = started.handle.connect(ClientOptions::device(Grant::Owner));
    let request = phone.connection.send(Command::Database(hold(RowEdit::Clear)));
    timeout(Duration::from_secs(10), async {
        loop {
            match phone.events.recv().await.expect("engine running") {
                Event::TableEdits { .. } => panic!("a phone was told"),
                Event::Error { request: Some(refused), code, .. } if refused == request => {
                    break assert_eq!(code, ErrorCode::NotAllowed);
                }
                _ => {}
            }
        }
    })
    .await
    .expect("refused");

    // The second row was read otherwise: none is made, both stay.
    let submit = DatabaseRequest::Submit { project, tab, confirmed: false, preview: false };
    let reply = ask_database(client, submit.clone()).await;
    let DatabaseReply::EditFailed { row, .. } = reply else { panic!("{reply:?}") };
    assert_eq!(row, Some(RowId::Stored(vec![("id".into(), "2".into())])));
    let reply = ask_database(client, hold(RowEdit::Undo)).await;
    let DatabaseReply::Held { edits } = reply else { panic!("{reply:?}") };
    assert_eq!(edits.rows(), 1);
    assert_eq!(held(&mut other.events).await, edits);

    // Made, they are let go, for the other too.
    let reply = ask_database(client, submit.clone()).await;
    assert!(matches!(&reply, DatabaseReply::Edited { statements, .. } if statements.len() == 1));
    assert!(held(&mut other.events).await.is_empty());
    let reply = ask_database(client, submit).await;
    assert_eq!(reply, DatabaseReply::Failed { message: "No changes to submit.".into() });
    client.connection.send(Command::Shutdown);
}

/// The changes to a table an interface is told of next.
async fn held(events: &mut UnboundedReceiver<Event>) -> Arc<Edits> {
    next(events, |event| match event {
        Event::TableEdits { edits, .. } => Some(edits),
        _ => None,
    })
    .await
}

/// The answer to what `client` asks of a database.
async fn ask_database(client: &mut engine::Client, request: DatabaseRequest) -> DatabaseReply {
    let asked = client.connection.send(Command::Database(request));
    next(&mut client.events, |event| match event {
        Event::Database { request, reply } if request == asked => Some(reply),
        _ => None,
    })
    .await
}

/// The answer to what `client` asks about the disk.
async fn ask(client: &mut engine::Client, request: DiskRequest) -> DiskReply {
    let asked = client.connection.send(Command::Disk(request));
    next(&mut client.events, |event| match event {
        Event::Disk { request, reply } if request == asked => Some(reply),
        _ => None,
    })
    .await
}

/// One pixel.
const PNG: &[u8] = b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x00\x01\x00\x00\x00\x01\x08\x02\x00\x00\x00\x90\x77\x53\xde\x00\x00\x00\x0c\x49\x44\x41\x54\x78\x9c\x63\xb8\x60\x60\x00\x00\x03\x04\x01\x31\x74\xbf\x75\x77\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";
