//! The device's end of the web apps' tunnel ([`preview::wire`]): each
//! connection to a web app is a stream in the session with the owner's
//! floon, which serves it as the browser's proxy. Each side sends a
//! stream's bytes only as far as the other granted, so neither holds more
//! than [`WINDOW`] of one.

use std::collections::HashMap;

use model::ProjectId;
use preview::wire::{MAX_DATA, Message, Op, WINDOW};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream},
    sync::{Semaphore, mpsc},
    task::AbortHandle,
};

use crate::Sender;

/// What the floon sends of a stream.
enum Inbound {
    Data(Vec<u8>),
    Credit(u32),
    End,
}

struct Stream {
    inbound: mpsc::UnboundedSender<Inbound>,
    task: AbortHandle,
}

/// The streams of one connection to a floon. Dropped, they end.
pub(crate) struct Tunnel {
    sender: Sender,
    streams: HashMap<u32, Stream>,
    next: u32,
}

impl Tunnel {
    pub(crate) fn new(sender: Sender) -> Self {
        Self { sender, streams: HashMap::new(), next: 0 }
    }

    /// Opens a stream to `project`'s web app, its requests proving
    /// themselves with `key`; returns the end to speak HTTP on.
    pub(crate) fn open(&mut self, project: ProjectId, key: &str) -> DuplexStream {
        self.streams.retain(|_, stream| !stream.task.is_finished());
        self.next = self.next.wrapping_add(1);
        let id = self.next;
        let (near, far) = tokio::io::duplex(WINDOW);
        let (inbound, inbound_rx) = mpsc::unbounded_channel();
        self.sender.tunnel(Message::write(Op::Open, id, format!("{project} {key}").as_bytes()));
        let task = tokio::spawn(carry(id, far, inbound_rx, self.sender.clone())).abort_handle();
        self.streams.insert(id, Stream { inbound, task });
        near
    }

    /// Takes a message of the tunnel from the floon.
    pub(crate) fn receive(&mut self, bytes: &[u8]) {
        let Some(message) = Message::read(bytes) else { return };
        let id = message.stream;
        let inbound = match message.op {
            Op::Data => Inbound::Data(message.payload.to_vec()),
            Op::Credit => {
                let Ok(more) = <[u8; 4]>::try_from(message.payload) else { return };
                Inbound::Credit(u32::from_be_bytes(more))
            }
            Op::End => Inbound::End,
            Op::Reset => {
                if let Some(stream) = self.streams.remove(&id) {
                    stream.task.abort();
                }
                return;
            }
            Op::Open => return,
        };
        if let Some(stream) = self.streams.get(&id) {
            let _ = stream.inbound.send(inbound);
        }
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        for stream in self.streams.values() {
            stream.task.abort();
        }
    }
}

/// Carries one stream: what the browser's side writes to the floon, as
/// far as it grants; what the floon sends to the browser's side, granting
/// more as it is handed on. Credit the floon grants after it ended its
/// side is not needed: it reads no more.
async fn carry(
    id: u32,
    far: DuplexStream,
    mut inbound: mpsc::UnboundedReceiver<Inbound>,
    sender: Sender,
) {
    let (mut from_browser, mut to_browser) = tokio::io::split(far);
    let credit = Semaphore::new(WINDOW);
    let floon_to_browser = async {
        while let Some(next) = inbound.recv().await {
            match next {
                Inbound::Data(bytes) => {
                    if to_browser.write_all(&bytes).await.is_err() {
                        break;
                    }
                    let read = u32::try_from(bytes.len()).unwrap_or(0);
                    sender.tunnel(Message::write(Op::Credit, id, &read.to_be_bytes()));
                }
                Inbound::Credit(more) => {
                    credit.add_permits(usize::try_from(more).unwrap_or(0).min(WINDOW));
                }
                Inbound::End => break,
            }
        }
        let _ = to_browser.shutdown().await;
    };
    let browser_to_floon = async {
        let mut buffer = vec![0; MAX_DATA];
        loop {
            let read = match from_browser.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(read) => read,
            };
            let Ok(permits) = credit.acquire_many(u32::try_from(read).unwrap_or(u32::MAX)).await
            else {
                break;
            };
            permits.forget();
            sender.tunnel(Message::write(Op::Data, id, &buffer[..read]));
        }
        sender.tunnel(Message::write(Op::End, id, &[]));
    };
    // Done once both sides are.
    tokio::join!(floon_to_browser, browser_to_floon);
}
