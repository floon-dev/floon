//! The connections of a device's browser to a project's web app, carried
//! in the device's session next to the protocol's messages. Each is a
//! stream of bytes, which floon serves as the browser's proxy
//! ([`preview::serve`]).
//!
//! A message of the tunnel starts with a zero byte, which no JSON message
//! does, then what it does, the stream's number (4 bytes, big-endian), and
//! what it carries:
//!
//! | Op | From | Carries |
//! |---|---|---|
//! | 1 open | device | the project's id, a space, and the browser's key ([`preview::Key`]): a connection of the browser showing its web app |
//! | 2 data | both | bytes of the stream, at most [`MAX_DATA`] |
//! | 3 credit | both | how many more bytes (4 bytes, big-endian) the sender takes |
//! | 4 end | both | the sender sends no more |
//! | 5 reset | both | the stream ends at once, both ways |
//!
//! Each side may send [`WINDOW`] bytes of a stream at first, and as much
//! more as the other grants with credit, once it handed on what it got. On
//! floon's side, all of a device's streams together wait to go to the relay
//! with at most [`QUEUED`] bytes: the protocol's messages, to this device
//! and to others, never wait behind more of a web app than that. A device
//! numbers its streams; floon refuses more than [`MAX_STREAMS`] at once.

use std::{
    collections::HashMap,
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use model::{Origin, ProjectId, Workspace};
use preview::Gate;
use protocol::Role;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch},
    task::{AbortHandle, JoinSet},
};
use tokio_tungstenite::tungstenite::Bytes;

/// The first byte of a tunnel's message.
pub(crate) const MARK: u8 = 0;

/// The most bytes one data message carries: one Noise message holds it.
pub const MAX_DATA: usize = 32 * 1024;

// With its 6 bytes before, a byte that says whether more parts follow, and
// the tag of 16, a data message fits one Noise message.
const _: () = assert!(6 + MAX_DATA + 1 + 16 <= 65_535);

/// What each side may send of a stream before it is granted more.
pub const WINDOW: usize = 256 * 1024;

/// The most streams a device has open at once.
pub const MAX_STREAMS: usize = 64;

/// What floon queues at most of all of a device's streams, until the
/// relay connection sends it: a few data messages, so that the protocol's
/// messages wait little behind a web app, and the relay connection always
/// has the next at hand.
pub const QUEUED: usize = 4 * MAX_DATA;

/// What a message of the tunnel without data counts for against
/// [`QUEUED`]: little, but enough that credit for a large upload cannot
/// fill the relay connection's queue either.
const SMALL: u32 = 2 * 1024;

/// A message of the tunnel on its way to the device, holding its share of
/// [`QUEUED`] until the relay connection sent it.
#[derive(Debug)]
pub(crate) struct Outgoing {
    pub(crate) message: Vec<u8>,
    pub(crate) held: Option<OwnedSemaphorePermit>,
}

/// What a tunnel's message does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Op {
    Open = 1,
    Data = 2,
    Credit = 3,
    End = 4,
    Reset = 5,
}

impl Op {
    fn of(byte: u8) -> Option<Self> {
        Some(match byte {
            1 => Self::Open,
            2 => Self::Data,
            3 => Self::Credit,
            4 => Self::End,
            5 => Self::Reset,
            _ => return None,
        })
    }
}

/// A tunnel's message, its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Message<'a> {
    pub(crate) op: Op,
    pub(crate) stream: u32,
    pub(crate) payload: &'a [u8],
}

impl<'a> Message<'a> {
    /// Reads a message that starts with [`MARK`].
    pub(crate) fn read(bytes: &'a [u8]) -> Option<Self> {
        let [MARK, op, a, b, c, d, payload @ ..] = bytes else { return None };
        Some(Self { op: Op::of(*op)?, stream: u32::from_be_bytes([*a, *b, *c, *d]), payload })
    }

    pub(crate) fn write(op: Op, stream: u32, payload: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(6 + payload.len());
        bytes.extend_from_slice(&[MARK, op as u8]);
        bytes.extend_from_slice(&stream.to_be_bytes());
        bytes.extend_from_slice(payload);
        bytes
    }
}

/// A device's streams, within its session.
#[derive(Debug)]
pub(crate) struct Tunnel {
    streams: HashMap<u32, Stream>,
    tasks: JoinSet<()>,
    /// What the streams send, for the session to seal.
    out: mpsc::UnboundedSender<Outgoing>,
    /// What the streams may still queue together ([`QUEUED`]).
    queued: Arc<Semaphore>,
    workspace: watch::Receiver<Arc<Workspace>>,
    role: Role,
    refused: mpsc::UnboundedSender<(ProjectId, Origin)>,
}

#[derive(Debug)]
struct Stream {
    inbound: mpsc::UnboundedSender<Inbound>,
    /// What floon may still send of the stream.
    credit: Arc<Semaphore>,
    /// What the device sent that floon has not handed on yet.
    unread: Arc<AtomicUsize>,
    task: AbortHandle,
}

#[derive(Debug)]
enum Inbound {
    Data(Bytes),
    End,
}

impl Tunnel {
    /// The tunnel of a device of a person with `role`, whose session sees
    /// `workspace`; it reports the origins pages reached for but may not
    /// to `refused`, and sends its messages to `out`.
    pub(crate) fn new(
        workspace: watch::Receiver<Arc<Workspace>>,
        role: Role,
        refused: mpsc::UnboundedSender<(ProjectId, Origin)>,
        out: mpsc::UnboundedSender<Outgoing>,
    ) -> Self {
        let queued = Arc::new(Semaphore::new(QUEUED));
        Self {
            streams: HashMap::new(),
            tasks: JoinSet::new(),
            out,
            queued,
            workspace,
            role,
            refused,
        }
    }

    /// Takes a message of the device's, which starts with [`MARK`].
    pub(crate) fn receive(&mut self, bytes: &[u8]) {
        let Some(message) = Message::read(bytes) else {
            return tracing::debug!("tunnel message not understood");
        };
        let id = message.stream;
        if message.op == Op::Open {
            return self.open(id, message.payload);
        }
        let Some(stream) = self.streams.get(&id) else { return };
        match message.op {
            Op::Open => {}
            Op::Data => {
                let unread = stream.unread.fetch_add(message.payload.len(), Ordering::Relaxed);
                // More than it was granted: the device does not keep to the window.
                if unread + message.payload.len() > WINDOW
                    || stream
                        .inbound
                        .send(Inbound::Data(Bytes::copy_from_slice(message.payload)))
                        .is_err()
                {
                    self.reset(id);
                }
            }
            Op::Credit => {
                if let Ok(more) = <[u8; 4]>::try_from(message.payload) {
                    let more = usize::try_from(u32::from_be_bytes(more)).unwrap_or(usize::MAX);
                    // A semaphore holds at most so many; more is never needed.
                    let room = Semaphore::MAX_PERMITS - stream.credit.available_permits();
                    stream.credit.add_permits(more.min(room));
                }
            }
            Op::End => {
                let _ = stream.inbound.send(Inbound::End);
            }
            Op::Reset => {
                if let Some(stream) = self.streams.remove(&id) {
                    stream.task.abort();
                }
            }
        }
    }

    fn open(&mut self, id: u32, payload: &[u8]) {
        while self.tasks.try_join_next().is_some() {}
        self.streams.retain(|_, stream| !stream.task.is_finished());
        let opened = std::str::from_utf8(payload)
            .ok()
            .and_then(|text| text.split_once(' '))
            .and_then(|(project, key)| Some((project.parse().ok()?, preview::Key::new(key)?)));
        let (Some((project, key)), false, true) =
            (opened, self.streams.contains_key(&id), self.streams.len() < MAX_STREAMS)
        else {
            return self.send(Op::Reset, id, &[]);
        };
        let gate = Gate::new(self.workspace.clone(), project, self.role, self.refused.clone());
        let (inbound, inbound_rx) = mpsc::unbounded_channel();
        let credit = Arc::new(Semaphore::new(WINDOW));
        let unread = Arc::new(AtomicUsize::new(0));
        let carry = Carry {
            id,
            gate,
            key,
            inbound: inbound_rx,
            credit: Arc::clone(&credit),
            unread: Arc::clone(&unread),
            out: Out { sender: self.out.clone(), queued: Arc::clone(&self.queued) },
        };
        let task = self.tasks.spawn(carry.run());
        self.streams.insert(id, Stream { inbound, credit, unread, task });
    }

    /// Ends a stream at once, and tells the device.
    fn reset(&mut self, id: u32) {
        if let Some(stream) = self.streams.remove(&id) {
            stream.task.abort();
        }
        self.send(Op::Reset, id, &[]);
    }

    /// Sends a message without data at once: a reset, which ends what
    /// waits rather than adds to it.
    fn send(&self, op: Op, id: u32, payload: &[u8]) {
        let held = Arc::clone(&self.queued).try_acquire_many_owned(SMALL).ok();
        let _ = self.out.send(Outgoing { message: Message::write(op, id, payload), held });
    }
}

/// Where a stream's messages go, each once its share of [`QUEUED`] is
/// free.
struct Out {
    sender: mpsc::UnboundedSender<Outgoing>,
    queued: Arc<Semaphore>,
}

impl Out {
    async fn send(&self, op: Op, id: u32, payload: &[u8]) {
        let share = u32::try_from(payload.len()).unwrap_or(u32::MAX).max(SMALL);
        let Ok(held) = Arc::clone(&self.queued).acquire_many_owned(share).await else { return };
        let message = Message::write(op, id, payload);
        let _ = self.sender.send(Outgoing { message, held: Some(held) });
    }
}

/// One stream, carried between the device and the proxy.
struct Carry {
    id: u32,
    gate: Gate,
    key: preview::Key,
    inbound: mpsc::UnboundedReceiver<Inbound>,
    credit: Arc<Semaphore>,
    unread: Arc<AtomicUsize>,
    out: Out,
}

impl Carry {
    async fn run(self) {
        let Self { id, gate, key, mut inbound, credit, unread, out } = self;
        let (browser, proxy) = tokio::io::duplex(WINDOW);
        let (mut from_proxy, mut to_proxy) = tokio::io::split(browser);

        // What the device sends goes to the proxy; as it does, the device
        // may send more.
        let device_to_proxy = async {
            while let Some(Inbound::Data(bytes)) = inbound.recv().await {
                if to_proxy.write_all(&bytes).await.is_err() {
                    break;
                }
                unread.fetch_sub(bytes.len(), Ordering::Relaxed);
                out.send(Op::Credit, id, &u32::try_from(bytes.len()).unwrap_or(0).to_be_bytes())
                    .await;
            }
            let _ = to_proxy.shutdown().await;
        };
        // What the proxy answers goes to the device, as far as it grants.
        let proxy_to_device = async {
            let mut buffer = vec![0; MAX_DATA];
            loop {
                let read = match from_proxy.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => read,
                };
                let Ok(permits) =
                    credit.acquire_many(u32::try_from(read).unwrap_or(u32::MAX)).await
                else {
                    break;
                };
                permits.forget();
                out.send(Op::Data, id, &buffer[..read]).await;
            }
            out.send(Op::End, id, &[]).await;
        };
        let served = async { tokio::join!(preview::serve(proxy, gate, key), proxy_to_device) };

        // The stream is over once the proxy is done and said all; what the
        // device still sends then goes nowhere.
        let (mut served, mut device_to_proxy) = (pin!(served), pin!(device_to_proxy));
        tokio::select! {
            _ = &mut served => {}
            () = &mut device_to_proxy => {
                served.await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_read_as_written() {
        let bytes = Message::write(Op::Data, 0x0102_0304, b"hi");
        assert_eq!(bytes, [0, 2, 1, 2, 3, 4, b'h', b'i']);
        let message = Message::read(&bytes).unwrap();
        assert_eq!(message, Message { op: Op::Data, stream: 0x0102_0304, payload: b"hi" });
        assert!(Message::read(&[0, 9, 0, 0, 0, 1]).is_none());
        assert!(Message::read(&[0, 1, 0]).is_none());
        assert!(Message::read(b"{\"hello\":{}}").is_none());
    }

    #[tokio::test]
    async fn a_devices_streams_queue_little_together() {
        let (sender, mut sent) = mpsc::unbounded_channel();
        let out = Out { sender, queued: Arc::new(Semaphore::new(QUEUED)) };
        let data = vec![0; MAX_DATA];
        for _ in 0..QUEUED / MAX_DATA {
            out.send(Op::Data, 1, &data).await;
        }
        // Full: the next waits until the relay connection sent one.
        let next = out.send(Op::Data, 2, &data);
        let mut next = std::pin::pin!(next);
        let waited = tokio::time::timeout(std::time::Duration::from_millis(50), &mut next).await;
        assert!(waited.is_err());
        drop(sent.recv().await);
        next.await;
        assert_eq!(Message::read(&sent.recv().await.unwrap().message).unwrap().stream, 1);
    }
}
