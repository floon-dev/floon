//! Reaching a floon in another process on this computer, over its socket:
//! the messages of [`protocol::wire`], one line of JSON each.

use std::{io, path::Path, sync::Arc};

use protocol::{
    Command, Event, RequestId,
    wire::{ClientMessage, Hello, PROTOCOL_VERSION, Refusal, ServerMessage},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::mpsc::{self, UnboundedReceiver, UnboundedSender},
};

use crate::{Client, Connection, Interface, Screens, Transport};

/// Why floon could not be reached.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("the socket belongs to another user")]
    NotOwn,
    #[error("floon refused the connection: {0:?}")]
    Refused(Refusal),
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
    /// floon's version.
    pub floon: String,
    /// Its [`PROTOCOL_REVISION`](protocol::wire::PROTOCOL_REVISION).
    pub revision: u32,
}

/// Connects to the floon that listens at `path`.
pub async fn connect(path: &Path, who: Who<'_>) -> Result<Connected, ConnectError> {
    let stream = UnixStream::connect(path).await?;
    // Another user's program in its place would be told all that is typed.
    if !is_own(&stream, path)? {
        return Err(ConnectError::NotOwn);
    }
    let (read, mut write) = stream.into_split();
    let hello = ClientMessage::Hello(Hello {
        protocol: PROTOCOL_VERSION,
        client: who.name.to_owned(),
        version: who.version.to_owned(),
        sessions_on_request: !who.window,
        follow_view: who.window,
    });
    write.write_all(&line(&hello)?).await?;
    let mut lines = BufReader::new(read).lines();
    let answer = lines.next_line().await?.ok_or(ConnectError::NotFloon)?;
    let (floon, revision) = match serde_json::from_str(&answer) {
        Ok(ServerMessage::Welcome { floon, revision, .. }) => (floon, revision),
        Ok(ServerMessage::Refused { reason, .. }) => return Err(ConnectError::Refused(reason)),
        _ => return Err(ConnectError::NotFloon),
    };
    let (requests, sent) = mpsc::unbounded_channel();
    let (told, events) = mpsc::unbounded_channel();
    let (screens, visited) = (Arc::new(Screens::default()), Arc::new(Screens::default()));
    tokio::spawn(send(write, sent));
    tokio::spawn(receive(lines, told, Arc::clone(&screens), Arc::clone(&visited)));
    let client = Client { connection: Connection::new(ToSocket(requests)), events };
    let interface = Interface { client, screens, visited, floon_stays: true };
    Ok(Connected { interface, floon, revision })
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
struct ToSocket(UnboundedSender<ClientMessage>);

impl Transport for ToSocket {
    fn send(&self, id: RequestId, command: Command) {
        let _ = self.0.send(ClientMessage::Request { id, command });
    }
}

fn line(message: &ClientMessage) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    Ok(line)
}

async fn send(mut write: OwnedWriteHalf, mut messages: UnboundedReceiver<ClientMessage>) {
    while let Some(message) = messages.recv().await {
        let sent = match line(&message) {
            Ok(line) => write.write_all(&line).await,
            Err(err) => {
                tracing::warn!(%err, "request not sent");
                continue;
            }
        };
        if sent.is_err() {
            return;
        }
    }
}

/// Takes what floon tells until the connection ends: the events then do
/// too.
async fn receive(
    mut lines: Lines<BufReader<OwnedReadHalf>>,
    events: UnboundedSender<Event>,
    screens: Arc<Screens>,
    visited: Arc<Screens>,
) {
    while let Ok(Some(line)) = lines.next_line().await {
        let event = match serde_json::from_str(&line) {
            Ok(ServerMessage::Event(event)) => {
                if let Event::Model { workspace, .. } = &event {
                    screens.retain(|pane| workspace.find_pane(pane).is_some());
                }
                event
            }
            Ok(ServerMessage::Screen { pane, update }) => {
                screens.update(pane, &update);
                Event::Screen { pane }
            }
            Ok(ServerMessage::VisitedScreen { pane, update }) => {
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
