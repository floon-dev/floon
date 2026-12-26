//! Asking floon: every request goes through here.

use client::Connection;
use protocol::{Command, RequestId};

/// Sends the interface's requests, and knows whether floon moves the focus
/// for one.
#[derive(Debug)]
pub(super) struct Requests {
    connection: Connection,
    /// The last request that moves the focus, until it is answered.
    moving: Option<RequestId>,
}

impl Requests {
    pub fn new(connection: Connection) -> Self {
        Self { connection, moving: None }
    }

    /// Asks for `command`; its answer has the id returned.
    pub fn send(&mut self, command: Command) -> RequestId {
        let moves = command.moves_focus();
        let request = self.connection.send(command);
        if moves {
            self.moving = Some(request);
        }
        request
    }

    /// Has floon do `command`, without an answer.
    pub fn tell(&self, command: Command) {
        self.connection.tell(command);
    }

    pub fn answered(&mut self, request: RequestId) {
        self.moving.take_if(|moving| *moving == request);
    }

    /// Whether the user's input can be taken: not until floon did what
    /// moves the focus, so that what is typed next goes to the pane it is
    /// meant for.
    pub fn settled(&self) -> bool {
        self.moving.is_none()
    }
}
