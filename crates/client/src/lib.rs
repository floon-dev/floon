//! How an interface reaches floon: a [`Connection`] that takes its
//! commands, the events it is told, and the terminals' screens.
//!
//! An interface knows nothing else of floon: not the engine, nor whether
//! it runs in the same process. What carries the commands is a
//! [`Transport`]: in one process nothing is serialized, and a screen is
//! the terminal's own, shared; [`connect`] reaches a floon in another
//! process of the same user.

mod screens;
mod socket;

use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use model::PaneId;
use protocol::{Command, Event, RequestId};
use screen::Screen;
use tokio::sync::mpsc::UnboundedReceiver;

pub use screens::Screens;
pub use socket::{ConnectError, Connected, Who, connect, is_own};

/// Carries a client's requests to floon. Dropped, the client is
/// disconnected.
pub trait Transport: Send + Sync + fmt::Debug {
    /// Never waits. After floon stopped, requests are dropped.
    fn send(&self, request: Option<RequestId>, command: Command);
}

/// The latest screens of panes. An [`Event::Screen`] tells of a new one.
pub trait ScreenSource: Send + Sync {
    fn screen(&self, pane: PaneId) -> Option<Arc<Screen>>;
}

/// Sends a client's requests; disconnects it when dropped.
#[derive(Debug)]
pub struct Connection {
    transport: Box<dyn Transport>,
    next_request: AtomicU64,
}

impl Connection {
    #[must_use]
    pub fn new(transport: impl Transport + 'static) -> Self {
        Self { transport: Box::new(transport), next_request: AtomicU64::new(1) }
    }

    /// Asks for `command`: answered with one [`Event::Answer`] of the id
    /// returned. After floon stopped, requests are dropped.
    pub fn send(&self, command: Command) -> RequestId {
        let request = RequestId(self.next_request.fetch_add(1, Ordering::Relaxed));
        self.transport.send(Some(request), command);
        request
    }

    /// Has floon do `command` without an answer: for keys typed and the
    /// like, which come often and whose effect shows.
    pub fn tell(&self, command: Command) {
        self.transport.send(None, command);
    }
}

/// A connected client: where it sends requests, and its events. The first
/// is its [`Event::Model`].
#[derive(Debug)]
pub struct Client {
    pub connection: Connection,
    pub events: UnboundedReceiver<Event>,
}

/// All that a full interface gets of floon.
pub struct Interface {
    pub client: Client,
    /// The screens of floon's own terminals.
    pub screens: Arc<dyn ScreenSource>,
    /// Those of others' sessions joined, while watched.
    pub visited: Arc<dyn ScreenSource>,
    /// floon runs on once this interface left: quitting it only closes the
    /// window. Else it ends floon.
    pub floon_stays: bool,
}

impl fmt::Debug for Interface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Interface").field("client", &self.client).finish_non_exhaustive()
    }
}
