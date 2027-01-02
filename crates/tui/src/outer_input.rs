//! What the user does in the outer terminal: keys, the mouse, pastes and the
//! window's size, read on a thread of its own and taken by the event loop.
//!
//! crossterm's own stream waits with the means of its default reader, which
//! are told once that something came. What arrives together with something
//! else is then left unread until the next key: a click or key without any
//! effect (crossterm issues 1126 and 1173, found on a Mac). Its other reader,
//! the feature `use-dev-tty`, asks whether there is something to read, and
//! cannot miss it.

use std::{io, thread};

use crossterm::event::Event;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// The input in the order it came.
#[derive(Debug)]
pub struct OuterInput(UnboundedReceiver<io::Result<Event>>);

impl OuterInput {
    /// Reads the terminal from now on, as long as this process runs: there
    /// is one window in it.
    pub fn start() -> io::Result<Self> {
        let (sender, receiver) = unbounded_channel();
        thread::Builder::new().name("input".into()).spawn(move || read(&sender))?;
        Ok(Self(receiver))
    }

    /// The next, once it comes; `None` after the terminal could not be read.
    pub async fn next(&mut self) -> Option<io::Result<Event>> {
        self.0.recv().await
    }

    /// The next that is there already.
    pub fn waiting(&mut self) -> io::Result<Option<Event>> {
        self.0.try_recv().ok().transpose()
    }
}

/// Until the terminal cannot be read, or nobody takes it.
fn read(sender: &UnboundedSender<io::Result<Event>>) {
    loop {
        let event = crossterm::event::read();
        let failed = event.is_err();
        if sender.send(event).is_err() || failed {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_what_came_in_its_order_and_then_what_went_wrong() {
        let (sender, receiver) = unbounded_channel();
        let mut input = OuterInput(receiver);
        assert!(input.waiting().unwrap().is_none(), "nothing yet");
        sender.send(Ok(Event::FocusLost)).unwrap();
        sender.send(Ok(Event::FocusGained)).unwrap();
        sender.send(Err(io::Error::other("gone"))).unwrap();
        assert_eq!(input.waiting().unwrap(), Some(Event::FocusLost));
        assert_eq!(input.waiting().unwrap(), Some(Event::FocusGained));
        assert_eq!(input.waiting().unwrap_err().to_string(), "gone");
    }
}
