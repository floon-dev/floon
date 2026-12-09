//! The conversations clients watch: read in the background from the
//! records agents keep of their sessions, each by its agent's
//! [`Transcript`], and sent to the clients that watch them as they go on.
//!
//! One reader follows each pane watched, whoever watches it; every
//! client watching it is told the same changes, and one that starts to
//! watch it the whole conversation known so far.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use model::PaneId;
use protocol::{Activity, AgentKind, Conversation, ConversationUpdate, Event};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::{
    ClientId, Engine,
    agents::{self, Transcript},
    background::{Done, Worker},
};

/// What a pane's conversation is now, by pane.
pub(crate) type Read = Vec<(PaneId, Option<Arc<Conversation>>)>;

/// Reads the conversations watched, and remembers what was told of each.
pub(crate) struct Conversations {
    reader: Worker<Readers, Read>,
    /// What each pane watched was told last; `None` for no conversation.
    told: HashMap<PaneId, Option<Arc<Conversation>>>,
}

impl Conversations {
    pub(crate) fn new() -> (Self, UnboundedReceiver<Done<Readers, Read>>) {
        let (reader, read) = Worker::new("read conversations", Readers::default());
        (Self { reader, told: HashMap::new() }, read)
    }
}

/// The session a pane's agent works on, as the engine observed it.
type Session = Option<(AgentKind, String)>;

/// Opens the transcript of an agent's session, where floon can read it.
type Open = fn(AgentKind, &str) -> Option<Box<dyn Transcript>>;

/// The readers of the panes watched; travels with the background job.
pub(crate) struct Readers {
    panes: HashMap<PaneId, Reader>,
    open: Open,
}

impl Default for Readers {
    fn default() -> Self {
        Self { panes: HashMap::new(), open: agents::transcript }
    }
}

/// Follows the session of one pane's agent.
struct Reader {
    session: Session,
    /// `None` where floon cannot read the session.
    transcript: Option<Box<dyn Transcript>>,
}

/// A pane to read: its agent's session, and whether to read all of it,
/// as for a pane nothing was told of yet.
type ToRead = (PaneId, Session, bool);

impl Readers {
    /// What changed in the conversations of `panes`; a pane whose agent
    /// moved to another session, or stopped, starts over, and so does one
    /// to be read whole.
    fn read(&mut self, panes: Vec<ToRead>) -> Read {
        self.panes.retain(|pane, _| panes.iter().any(|(watched, ..)| watched == pane));
        let mut read = Vec::new();
        for (pane, session, whole) in panes {
            let reader = self.panes.entry(pane).or_insert_with(|| Reader::new(None, self.open));
            if whole || reader.session != session || reader.transcript.is_none() {
                let fresh = Reader::new(session, self.open);
                if fresh.transcript.is_none() {
                    read.push((pane, None));
                }
                *reader = fresh;
            }
            if let Some(mut conversation) = reader.transcript.as_mut().and_then(|t| t.read()) {
                crate::attachments::name_files(&mut conversation);
                read.push((pane, Some(Arc::new(conversation))));
            }
        }
        read
    }
}

impl Reader {
    fn new(session: Session, open: Open) -> Self {
        let transcript = session.as_ref().and_then(|(agent, id)| open(*agent, id));
        Self { session, transcript }
    }
}

/// The session each pane's agent works on, and whether to read it whole:
/// nothing of it was `told` since it was last watched.
fn to_read(
    activity: &Activity,
    panes: &HashSet<PaneId>,
    told: &HashMap<PaneId, Option<Arc<Conversation>>>,
) -> Vec<ToRead> {
    panes
        .iter()
        .map(|&pane| {
            let agent = activity.pane(pane).and_then(|activity| activity.agent.as_ref());
            let session = agent.and_then(|agent| Some((agent.kind, agent.session.clone()?)));
            (pane, session, !told.contains_key(&pane))
        })
        .collect()
}

impl Engine {
    /// Takes the panes whose conversations `client` shows, and tells it
    /// what is known of those new to it.
    pub(crate) fn watch_conversations(&mut self, client: ClientId, panes: Vec<PaneId>) {
        let Some(new) = self.clients.watch_conversations(client, panes) else { return };
        for pane in new {
            if let Some(told) = self.conversations.told.get(&pane) {
                let update = told.as_deref().map(ConversationUpdate::full);
                self.clients.to(client, Event::Conversation { pane, update });
            }
        }
        self.read_conversations();
    }

    /// Reads the conversations watched in the background, unless a read
    /// runs.
    pub(crate) fn read_conversations(&mut self) {
        let watched = self.clients.conversations_watched();
        self.conversations.told.retain(|pane, _| watched.contains(pane));
        if watched.is_empty() && self.conversations.told.is_empty() {
            return;
        }
        let panes = to_read(&self.activity, &watched, &self.conversations.told);
        self.conversations.reader.start(move |readers| readers.read(panes));
    }

    /// Takes a finished read: tells the clients watching each pane what
    /// changed.
    pub(crate) fn on_conversations_read(&mut self, done: Done<Readers, Read>) {
        let Some(read) = self.conversations.reader.finish(done) else { return };
        let watched = self.clients.conversations_watched();
        for (pane, now) in read.into_iter().filter(|(pane, _)| watched.contains(pane)) {
            let before = self.conversations.told.insert(pane, now.clone());
            let Some(update) = change(before, now.as_deref()) else { continue };
            for client in self.clients.watching_conversation(pane) {
                self.clients.to(client, Event::Conversation { pane, update: update.clone() });
            }
        }
    }
}

/// What to tell of a pane's conversation that was `before` (`None` if
/// nothing was told yet) and is `now`; `None` when nothing changed.
#[expect(clippy::option_option, reason = "not told, told none, told one")]
fn change(
    before: Option<Option<Arc<Conversation>>>,
    now: Option<&Conversation>,
) -> Option<Option<ConversationUpdate>> {
    match (before, now) {
        (Some(None), None) => None,
        (_, None) => Some(None),
        (before, Some(now)) => {
            ConversationUpdate::between(before.flatten().as_deref(), now).map(Some)
        }
    }
}

#[cfg(test)]
mod tests {
    use protocol::{Content, Entry};

    use super::*;

    fn conversation(texts: &[&str]) -> Arc<Conversation> {
        let entries = texts
            .iter()
            .map(|text| Entry {
                id: (*text).to_owned(),
                at: None,
                content: Content::Reply { text: (*text).to_owned() },
            })
            .collect();
        let session = "s".to_owned();
        Arc::new(Conversation { agent: AgentKind::ClaudeCode, session, entries, earlier: false })
    }

    #[test]
    fn what_is_told_is_what_changed() {
        let one = conversation(&["a"]);
        let two = conversation(&["a", "b"]);
        // Nothing told yet: all of it, or that there is none.
        let first = change(None, Some(&one)).unwrap().unwrap();
        assert!(first.full);
        assert_eq!(change(None, None), Some(None));
        // Going on: only what is new.
        let next = change(Some(Some(Arc::clone(&one))), Some(&two)).unwrap().unwrap();
        assert!(!next.full);
        assert_eq!(next.entries.len(), 1);
        assert_eq!(change(Some(Some(Arc::clone(&two))), Some(&two)), None);
        // The agent stopped: told once.
        assert_eq!(change(Some(Some(two)), None), Some(None));
        assert_eq!(change(Some(None), None), None);
    }

    /// A transcript as agents' are: told only when it changed.
    struct Unchanging {
        told: bool,
    }

    impl Transcript for Unchanging {
        fn read(&mut self) -> Option<Conversation> {
            let first = !std::mem::replace(&mut self.told, true);
            first.then(|| Conversation::clone(&conversation(&["a"])))
        }
    }

    #[test]
    fn a_pane_watched_again_is_read_whole() {
        let mut readers = Readers {
            panes: HashMap::new(),
            open: |_, _| Some(Box::new(Unchanging { told: false })),
        };
        let pane = PaneId::new();
        let session = Some((AgentKind::ClaudeCode, "s".to_owned()));
        assert_eq!(readers.read(vec![(pane, session.clone(), true)]).len(), 1);
        // Nothing changed since.
        assert_eq!(readers.read(vec![(pane, session.clone(), false)]), Read::new());
        // Its watchers left, and one came back: it hears it all again.
        let read = readers.read(vec![(pane, session, true)]);
        assert_eq!(read, vec![(pane, Some(conversation(&["a"])))]);
    }

    #[test]
    fn panes_without_a_session_have_no_conversation() {
        let mut readers = Readers::default();
        let pane = PaneId::new();
        assert_eq!(readers.read(vec![(pane, None, true)]), vec![(pane, None)]);
        // A session no agent's record holds: none either.
        let unknown = Some((AgentKind::Aider, "x".to_owned()));
        assert_eq!(readers.read(vec![(pane, unknown, false)]), vec![(pane, None)]);

        // Panes not watched any more are forgotten.
        assert_eq!(readers.read(Vec::new()), Read::new());
        assert!(readers.panes.is_empty());
    }
}
