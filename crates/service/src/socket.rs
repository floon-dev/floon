//! Interfaces in other processes of the same user on this computer: they
//! connect to a socket and speak [`protocol::wire`], one line of JSON for
//! each message.

use std::{
    io,
    path::{Path, PathBuf},
};

use engine::{OutgoingLine, WindowPlace, WireClient};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    net::{UnixListener, UnixStream},
    task::JoinSet,
};

use crate::Service;

/// Lets interfaces connect until dropped; the socket's file goes with it.
#[derive(Debug)]
pub struct Listener {
    path: PathBuf,
    accepting: tokio::task::JoinHandle<()>,
}

impl Listener {
    /// Waits until floon stopped and the interfaces connected were told.
    pub async fn ended(&mut self) {
        let _ = (&mut self.accepting).await;
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.accepting.abort();
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Lets interfaces of this user connect to `service` at `path`: a file of
/// the workspace claimed ([`Claim::socket`](crate::Claim::socket)), so one
/// left there is of a floon that ended. Called within a runtime.
pub fn listen(service: &Service, path: PathBuf) -> io::Result<Listener> {
    listen_for(service, path, Some(WindowPlace::default()))
}

/// [`listen`] for a service whose window is in its own process: what
/// connects may ask and change things, but not be the window. `path` is
/// [`Claim::socket_beside_window`](crate::Claim::socket_beside_window).
pub fn listen_beside_window(service: &Service, path: PathBuf) -> io::Result<Listener> {
    listen_for(service, path, None)
}

fn listen_for(
    service: &Service,
    path: PathBuf,
    window: Option<WindowPlace>,
) -> io::Result<Listener> {
    match std::fs::remove_file(&path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let listener = UnixListener::bind(&path)?;
    // Beside it, who connects is checked, also until this is done.
    #[cfg(unix)]
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    let (engine, interface) = (service.engine.clone(), &service.interface);
    let (screens, visited) = (interface.screens.clone(), interface.visited.clone());
    let new_client = move || {
        let (screens, visited) = (screens.clone(), visited.clone());
        WireClient::interface(engine.clone(), screens, visited, window.clone(), meta::VERSION)
    };
    let stopped = service.engine.clone();
    let accepting = tokio::spawn(accept(listener, path.clone(), new_client, stopped));
    Ok(Listener { path, accepting })
}

async fn accept(
    listener: UnixListener,
    path: PathBuf,
    new_client: impl Fn() -> WireClient,
    engine: engine::EngineHandle,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) if may_connect(&stream, &path) => {
                    connections.spawn(serve(stream, new_client()));
                }
                Ok(_) => tracing::warn!("another user's program may not connect"),
                Err(err) => {
                    // E.g. too many files open: not tried again at once.
                    tracing::warn!(%err, "could not take a connection");
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            },
            Some(_) = connections.join_next() => {}
            () = engine.stopped() => break,
        }
    }
    // Each ends once it said that floon stopped.
    while connections.join_next().await.is_some() {}
}

fn may_connect(stream: &UnixStream, path: &Path) -> bool {
    client::is_own(stream, path).unwrap_or_else(|err| {
        tracing::warn!(%err, "could not tell who connects");
        false
    })
}

/// Speaks with one interface until either side ends.
async fn serve(stream: UnixStream, mut client: WireClient) {
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    let mut line = OutgoingLine::default();
    loop {
        tokio::select! {
            read = lines.next_line() => match read {
                Ok(Some(message)) => client.receive(message.as_bytes()),
                Ok(None) | Err(_) => return,
            },
            sent = line.write_some(&mut write), if !line.is_sent() => {
                if sent.is_err() {
                    return;
                }
            }
            message = client.next(), if line.is_sent() => match message {
                Some(message) => line.put(&message),
                None => return,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{os::unix::fs::PermissionsExt, time::Duration};

    use client::{Client, ConnectError, Interface, Who, connect};
    use model::{Axis, PaneId, View, Workspace};
    use protocol::{Answer, Command, ErrorCode, Event, PaneInput, Topic, ViewCommand};

    use tokio::io::AsyncWriteExt;

    use super::*;

    const WINDOW: Who<'static> = Who { name: "test", version: "1", window: true };

    async fn window(path: &Path) -> Result<Interface, ConnectError> {
        connect(path, WINDOW).await.map(|connected| connected.interface)
    }

    /// A service of nothing but an engine, and the folder it works in.
    fn service() -> (Service, tempfile::TempDir) {
        let folder = tempfile::tempdir().unwrap();
        let engine::Started { handle, client, screens, visited } =
            engine::start(store::Saved::default(), None, folder.path());
        let interface = Interface { client, screens, visited, floon_stays: false };
        (Service { engine: handle, interface, remote: None, guest: None, plugins: None }, folder)
    }

    async fn next<T>(client: &mut Client, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if let Some(found) = pick(client.events.recv().await.expect("connected")) {
                    return found;
                }
            }
        })
        .await
        .expect("the expected event")
    }

    /// The next model in which `holds`.
    async fn model(
        client: &mut Client,
        holds: impl Fn(&Workspace, &View) -> bool,
    ) -> (std::sync::Arc<Workspace>, std::sync::Arc<View>) {
        next(client, |event| match event {
            Event::Model { workspace, view } if holds(&workspace, &view) => Some((workspace, view)),
            _ => None,
        })
        .await
    }

    /// Waits until the screen of `pane` has the line `text`.
    async fn see(interface: &mut Interface, pane: PaneId, text: &str) {
        let screens = interface.screens.clone();
        let shows = || {
            screens.screen(pane).is_some_and(|screen| {
                screen.rows().any(|row| {
                    row.iter().map(|cell| cell.symbol.as_str()).collect::<String>() == text
                })
            })
        };
        if !shows() {
            next(&mut interface.client, |_| shows().then_some(())).await;
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_interface_works_over_the_socket_and_goes_on_where_it_left() {
        let (service, folder) = service();
        let path = folder.path().join("floon.sock");
        // One left by a floon that ended is replaced.
        std::fs::write(&path, "").unwrap();
        let mut listener = listen(&service, path.clone()).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        // As without a window: only what connects.
        let Service { engine, interface, .. } = service;
        engine.tell_problem("started fresh".into());
        drop(interface);

        let mut one = window(&path).await.unwrap();
        // One window at a time; others may ask things meanwhile.
        let refused = window(&path).await.unwrap_err();
        let ConnectError::Refused(refused) = refused else { panic!("{refused:?}") };
        assert_eq!(refused.code, ErrorCode::WindowOpen);
        let asks = Who { window: false, ..WINDOW };
        let mut asking = connect(&path, asks).await.unwrap().interface;
        asking.client.connection.send(Command::Subscribe { events: vec![Topic::Workspace] });
        model(&mut asking.client, |_, _| true).await;
        let (workspace, view) = model(&mut one.client, |_, _| true).await;
        let first = view.focused_pane(&workspace).unwrap();
        next(&mut one.client, |event| match event {
            Event::Problem { message } => (message == "started fresh").then_some(()),
            _ => None,
        })
        .await;
        let split = Command::SplitPane { pane: first, axis: Axis::Vertical, launch: None };
        // Answered only once the pane made has the focus.
        let asked = one.client.connection.send(split);
        let mut focused = first;
        next(&mut one.client, |event| match event {
            Event::Model { workspace, view } => {
                focused = view.focused_pane(&workspace).unwrap();
                None
            }
            Event::Answer { request, answer } if request == asked => {
                assert!(matches!(answer, Answer::Opened(_)), "{answer:?}");
                Some(())
            }
            _ => None,
        })
        .await;
        assert_ne!(focused, first);
        let input = PaneInput::Paste("echo $((40+2))".into());
        one.client.connection.send(Command::Pane { pane: focused, input });
        one.client.connection.send(Command::Pane { pane: focused, input: enter() });
        see(&mut one, focused, "42").await;

        // Gone right after a change: the next goes on from there, and is
        // shown what runs.
        one.client.connection.send(ViewCommand::FocusPane { pane: first }.into());
        let input = PaneInput::Paste("sleep 0.3; echo $((50+5))".into());
        one.client.connection.send(Command::Pane { pane: first, input });
        one.client.connection.send(Command::Pane { pane: first, input: enter() });
        drop(one);
        // Printed while no one watches.
        tokio::time::sleep(Duration::from_secs(1)).await;
        let mut two = window(&path).await.unwrap();
        drop(asking);
        let (workspace, view) = model(&mut two.client, |_, _| true).await;
        assert_eq!(view.focused_pane(&workspace), Some(first));
        see(&mut two, first, "55").await;
        see(&mut two, focused, "42").await;

        // Told of the end, also what waits for it here.
        two.client.connection.send(Command::Shutdown);
        next(&mut two.client, |event| matches!(event, Event::ShutdownComplete).then_some(())).await;
        assert!(two.client.events.recv().await.is_none());
        tokio::time::timeout(Duration::from_secs(5), listener.ended()).await.unwrap();
        drop(listener);
        assert!(!path.exists());
    }

    fn enter() -> PaneInput {
        serde_json::from_str(r#"{"key":{"code":"enter","modifiers":[]}}"#).unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_interface_that_does_not_read_is_still_heard() {
        let (service, folder) = service();
        let path = folder.path().join("floon.sock");
        let _listener = listen(&service, path.clone()).unwrap();
        let (workspace, view) = {
            let mut one = window(&path).await.unwrap();
            model(&mut one.client, |_, _| true).await
        };
        let pane = view.focused_pane(&workspace).unwrap();
        let mut stream = UnixStream::connect(&path).await.unwrap();
        let hello = format!(
            r#"{{"jsonrpc":"2.0","id":0,"method":"initialize","params":{{"protocol":{},"client":{{"name":"slow","version":"1"}}}}}}"#,
            protocol::wire::PROTOCOL_VERSION
        );
        let ask = |id: i64, command: Command| {
            let id = Some(protocol::wire::Id::Number(id));
            serde_json::to_string(&protocol::wire::ClientMessage::Request { id, command }).unwrap()
        };
        let watch = Command::WatchScreens { panes: vec![pane] };
        let told = Command::Subscribe { events: vec![Topic::Workspace] };
        // Far more is told than the socket holds, and never read.
        let output = PaneInput::Paste("seq 100000".into());
        let mut said = vec![hello, ask(1, told), ask(2, watch)];
        said.push(ask(3, Command::Pane { pane, input: output }));
        said.push(ask(4, Command::Pane { pane, input: enter() }));
        let name = "x".repeat(2000);
        for id in 5..2000 {
            let target = model::Target::Pane(pane);
            said.push(ask(id, Command::Rename { target, name: format!("{name}{id}") }));
        }
        said.push(ask(2000, Command::Shutdown));
        let said = said.join("\n") + "\n";
        let mut engine = service.interface.client;
        tokio::time::timeout(Duration::from_secs(20), stream.write_all(said.as_bytes()))
            .await
            .expect("floon goes on reading")
            .unwrap();
        next(&mut engine, |event| matches!(event, Event::ShutdownComplete).then_some(())).await;
    }
}
