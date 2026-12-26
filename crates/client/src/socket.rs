//! Reaching a floon in another process on this computer, over its socket:
//! the messages of [`protocol::wire`], one line of JSON each.

use std::{
    io,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use protocol::{
    Answer, Command, ErrorCode, Event, Failure, RequestId, Topics,
    wire::{
        Calls, INITIALIZING, Initialize, Initialized, Notification, PROTOCOL_VERSION, Program, Told,
    },
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::mpsc::{self, UnboundedReceiver, UnboundedSender, WeakUnboundedSender},
};

use crate::{Client, Connection, Interface, Screens, Transport};

/// Why floon could not be reached.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("the socket belongs to another user")]
    NotOwn,
    #[error("floon refused the connection: {}", .0.message)]
    Refused(Failure),
    #[error("what answered is not floon")]
    NotFloon,
}

/// Who connects.
#[derive(Debug, Clone, Copy)]
pub struct Who<'a> {
    pub name: &'a str,
    pub version: &'a str,
    /// It is the window that shows the workspace: it is sent the screens,
    /// and there is one at a time. Else it asks something and goes.
    pub window: bool,
}

/// An interface connected, and to which floon.
#[derive(Debug)]
pub struct Connected {
    pub interface: Interface,
    /// Which floon, and what it lets the interface do.
    pub floon: Initialized,
}

/// Connects to the floon that listens at `path`. A window is told all it
/// shows; another subscribes to what it needs.
pub async fn connect(path: &Path, who: Who<'_>) -> Result<Connected, ConnectError> {
    let stream = UnixStream::connect(path).await?;
    // Another user's program in its place would be told all that is typed.
    if !is_own(&stream, path)? {
        return Err(ConnectError::NotOwn);
    }
    let (read, mut write) = stream.into_split();
    let mut calls = Calls::default();
    let who = Initialize {
        protocol: PROTOCOL_VERSION,
        client: Program { name: who.name.to_owned(), version: who.version.to_owned() },
        window: who.window,
    };
    let window = who.window;
    write.write_all(&line(calls.initialize(who).map_err(io::Error::from)?)).await?;
    let mut lines = BufReader::new(read).lines();
    let answer = lines.next_line().await?.ok_or(ConnectError::NotFloon)?;
    let floon = match calls.read(&answer) {
        Ok(Some(Told::Initialized(floon))) => floon,
        Ok(Some(Told::Answer { request: INITIALIZING, answer: Answer::Failed(failure) })) => {
            return Err(ConnectError::Refused(failure));
        }
        _ => return Err(ConnectError::NotFloon),
    };
    let (requests, sent) = mpsc::unbounded_channel();
    let (told, events) = mpsc::unbounded_channel();
    let (screens, visited) = (Arc::new(Screens::default()), Arc::new(Screens::default()));
    let calls = Arc::new(Mutex::new(calls));
    tokio::spawn(send(write, sent, Arc::clone(&calls), told.downgrade()));
    tokio::spawn(receive(lines, calls, told, Arc::clone(&screens), Arc::clone(&visited)));
    let connection = Connection::new(ToSocket(requests));
    if window {
        connection.tell(Command::Subscribe { events: Topics::INTERFACE.iter().collect() });
    }
    let client = Client { connection, events };
    let interface = Interface { client, screens, visited, floon_stays: true };
    Ok(Connected { interface, floon })
}

/// Whether the process at the other end runs as the user `path` belongs
/// to, whose folder no one else can write to.
pub fn is_own(stream: &UnixStream, path: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let folder = path.parent().unwrap_or(path);
    Ok(stream.peer_cred()?.uid() == std::fs::metadata(folder)?.uid())
}

/// Dropped, what was sent still goes out; then floon sees the end.
#[derive(Debug)]
struct ToSocket(UnboundedSender<(Option<RequestId>, Command)>);

impl Transport for ToSocket {
    fn send(&self, request: Option<RequestId>, command: Command) {
        let _ = self.0.send((request, command));
    }
}

fn line(mut message: Vec<u8>) -> Vec<u8> {
    message.push(b'\n');
    message
}

/// The requests of a connection, which both its halves keep.
type SharedCalls = Arc<Mutex<Calls>>;

fn lock(calls: &Mutex<Calls>) -> MutexGuard<'_, Calls> {
    calls.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn send(
    mut write: OwnedWriteHalf,
    mut requests: UnboundedReceiver<(Option<RequestId>, Command)>,
    calls: SharedCalls,
    events: WeakUnboundedSender<Event>,
) {
    while let Some((request, command)) = requests.recv().await {
        let message = lock(&calls).write(request, &command);
        match message {
            Ok(message) => {
                if write.write_all(&line(message)).await.is_err() {
                    return;
                }
            }
            // E.g. a path that is not UTF-8.
            Err(err) => {
                tracing::warn!(%err, "request not sent");
                if let (Some(request), Some(events)) = (request, events.upgrade()) {
                    let answer = Answer::failed(ErrorCode::InvalidParams, err.to_string());
                    let _ = events.send(Event::Answer { request, answer });
                }
            }
        }
    }
}

/// Takes what floon tells until the connection ends: the events then do
/// too.
async fn receive(
    mut lines: Lines<BufReader<OwnedReadHalf>>,
    calls: SharedCalls,
    events: UnboundedSender<Event>,
    screens: Arc<Screens>,
    visited: Arc<Screens>,
) {
    while let Ok(Some(line)) = lines.next_line().await {
        let told = lock(&calls).read(&line);
        let event = match told {
            Ok(Some(Told::Answer { request, answer })) => Event::Answer { request, answer },
            Ok(Some(Told::Notification(Notification::Event(event)))) => {
                if let Event::Model { workspace, .. } = &event {
                    screens.retain(|pane| workspace.find_pane(pane).is_some());
                }
                event
            }
            Ok(Some(Told::Notification(Notification::Screen { pane, update }))) => {
                screens.update(pane, &update);
                Event::Screen { pane }
            }
            Ok(Some(Told::Notification(Notification::VisitedScreen { pane, update }))) => {
                match update {
                    Some(update) => visited.update(pane, &update),
                    None => _ = visited.forget(pane),
                }
                Event::Screen { pane }
            }
            Ok(_) => continue,
            Err(err) => {
                tracing::warn!(%err, "message not understood");
                continue;
            }
        };
        if events.send(event).is_err() {
            return;
        }
    }
}
