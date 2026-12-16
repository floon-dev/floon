//! The conversations clients watch: read in the background from the
//! records agents keep of their sessions, each by its agent's
//! [`Transcript`], and sent to the clients that watch them as they go on.
//!
//! One reader follows each pane watched, whoever watches it; every
//! client watching it is told the same changes, and one that starts to
//! watch it the whole conversation known so far. A client that wants
//! more of it than it was told asks for its earlier entries, a page at a
//! time, and for the images its tools returned, one at a time: the same
//! reader reads them, after following the conversation.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use model::PaneId;
use protocol::{
    Activity, AgentKind, AgentState, Conversation, ConversationUpdate, ErrorCode, Event,
};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::{
    ClientId, Engine,
    agents::{self, Image, Page, Transcript},
    background::{Done, Worker},
    clients::Route,
    waiting::Waiting,
};

/// What a pane's conversation is now, by pane.
pub(crate) type Read = Vec<(PaneId, Option<Arc<Conversation>>)>;

/// What one job of the reader found: the conversations followed, and
/// what clients asked for, or why it could not be read.
pub(crate) struct Reading {
    read: Read,
    answers: Vec<(Asked, Result<Found, &'static str>)>,
}

/// A client's request for more of a conversation than it was told.
pub(crate) struct Asked {
    route: Route,
    pane: PaneId,
    session: String,
    wants: Wants,
}

/// What of a conversation a client asks for.
pub(crate) enum Wants {
    /// The entries before the entry of this id.
    Earlier(String),
    /// An image a tool call returned: the call's id, and which image.
    Image(String, usize),
}

/// What was read for a client.
pub(crate) enum Found {
    Earlier(Page),
    Image(Image),
}

/// Reads the conversations watched, and remembers what was told of each.
pub(crate) struct Conversations {
    reader: Worker<Readers, Reading>,
    /// What each pane watched was told last; `None` for no conversation.
    told: HashMap<PaneId, Option<Arc<Conversation>>>,
    /// Requests for earlier entries the reader has yet to take.
    asked: Vec<Asked>,
    /// Those it reads now.
    reading: Vec<Route>,
    /// The prompts sent that the agents have not taken yet.
    waiting: Waiting,
}

impl Conversations {
    pub(crate) fn new() -> (Self, UnboundedReceiver<Done<Readers, Reading>>) {
        let (reader, read) = Worker::new("read conversations", Readers::default());
        let conversations = Self {
            reader,
            told: HashMap::new(),
            asked: Vec::new(),
            reading: Vec::new(),
            waiting: Waiting::default(),
        };
        (conversations, read)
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
                crate::attachments::name_files(&mut conversation.entries);
                read.push((pane, Some(Arc::new(conversation))));
            }
        }
        read
    }

    /// The entries before `before` in the conversation of `pane`, which
    /// must be followed and on `session` still.
    fn earlier(&mut self, pane: PaneId, session: &str, before: &str) -> Result<Page, &'static str> {
        let reader = self.panes.get_mut(&pane).ok_or("That conversation is not shown")?;
        if reader.session.as_ref().is_none_or(|(_, id)| id != session) {
            return Err("The agent works on another session now");
        }
        let transcript = reader.transcript.as_mut().ok_or("That conversation cannot be read")?;
        let mut found =
            transcript.earlier(before).ok_or("That entry is no longer in the conversation")?;
        crate::attachments::name_files(&mut found.entries);
        Ok(found)
    }

    /// Image `index` of what the tool call `tool` returned in the
    /// conversation of `pane`, which must be followed and on `session`.
    fn image(
        &mut self,
        pane: PaneId,
        session: &str,
        tool: &str,
        index: usize,
    ) -> Result<Image, &'static str> {
        let reader = self.panes.get_mut(&pane).ok_or("That conversation is not shown")?;
        if reader.session.as_ref().is_none_or(|(_, id)| id != session) {
            return Err("The agent works on another session now");
        }
        let transcript = reader.transcript.as_mut().ok_or("That conversation cannot be read")?;
        transcript.image(tool, index).ok_or("That image is no longer at hand")
    }

    /// What `asked` asks for.
    fn answer(&mut self, asked: &Asked) -> Result<Found, &'static str> {
        match &asked.wants {
            Wants::Earlier(before) => {
                self.earlier(asked.pane, &asked.session, before).map(Found::Earlier)
            }
            Wants::Image(tool, index) => {
                self.image(asked.pane, &asked.session, tool, *index).map(Found::Image)
            }
        }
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

    /// Reads what `wants` names of `pane`'s conversation for the client
    /// of `route`, which must watch it: its entries before one, or an
    /// image a tool returned.
    pub(crate) fn read_more(&mut self, route: Route, pane: PaneId, session: String, wants: Wants) {
        if !self.clients.watching_conversation(pane).contains(&route.client) {
            let message = "That conversation is not shown".to_owned();
            self.answer_error(route, ErrorCode::NotFound, message);
            return;
        }
        self.conversations.asked.push(Asked { route, pane, session, wants });
        self.read_conversations();
    }

    /// Reads the conversations watched in the background, and the earlier
    /// entries asked for, unless a read runs.
    pub(crate) fn read_conversations(&mut self) {
        if self.conversations.reader.busy() {
            return;
        }
        let watched = self.clients.conversations_watched();
        self.conversations.told.retain(|pane, _| watched.contains(pane));
        let asked = std::mem::take(&mut self.conversations.asked);
        if watched.is_empty() && self.conversations.told.is_empty() && asked.is_empty() {
            return;
        }
        let panes = to_read(&self.activity, &watched, &self.conversations.told);
        self.conversations.reading = asked.iter().map(|asked| asked.route).collect();
        self.conversations.reader.start(move |readers| {
            let read = readers.read(panes);
            let answers = asked
                .into_iter()
                .map(|asked| {
                    let found = readers.answer(&asked);
                    (asked, found)
                })
                .collect();
            Reading { read, answers }
        });
    }

    /// Takes a finished read: tells the clients watching each pane what
    /// changed, and those that asked for earlier entries what they are.
    pub(crate) fn on_conversations_read(&mut self, done: Done<Readers, Reading>) {
        let reading = std::mem::take(&mut self.conversations.reading);
        let Some(Reading { read, answers }) = self.conversations.reader.finish(done) else {
            // It panicked: those who asked are told, rather than wait.
            for route in reading {
                let message = "The conversation could not be read".to_owned();
                self.answer_error(route, ErrorCode::NotFound, message);
            }
            return;
        };
        for (Asked { route, pane, session, .. }, answer) in answers {
            let request = route.request;
            // Only to a client that still watches it: a guest taken out of
            // the session no longer does.
            let answer = answer.and_then(|found| {
                let watching = self.clients.watching_conversation(pane).contains(&route.client);
                if watching { Ok(found) } else { Err("That conversation is not shown") }
            });
            match answer {
                Ok(Found::Earlier(Page { entries, earlier })) => {
                    let event = Event::Earlier { request, pane, session, entries, earlier };
                    self.clients.to(route.client, event);
                }
                Ok(Found::Image(Image { media_type, data })) => {
                    self.clients.to(route.client, Event::Image { request, media_type, data });
                }
                Err(message) => self.answer_error(route, ErrorCode::NotFound, message.to_owned()),
            }
        }
        // Asked for while it read.
        if !self.conversations.asked.is_empty() {
            self.read_conversations();
        }
        let watched = self.clients.conversations_watched();
        for (pane, now) in read.into_iter().filter(|(pane, _)| watched.contains(pane)) {
            self.tell_conversation(pane, now);
        }
    }

    /// `text` was sent to the agent in `pane`: it waits there till the
    /// agent records it, and those watching see it at once.
    pub(crate) fn prompt_sent(&mut self, pane: PaneId, text: &str) {
        let told = self.conversations.told.get(&pane).cloned().flatten();
        let last = told.as_ref().and_then(|told| told.entries.last()).map(|last| last.id.clone());
        let millis =
            SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis());
        let millis = u64::try_from(millis).unwrap_or(u64::MAX);
        self.conversations.waiting.sent(pane, text, last, millis);
        if told.is_some() {
            self.tell_conversation(pane, told);
        }
    }

    /// Lets go of the prompts the agents at rest did not take, telling
    /// those watching.
    pub(crate) fn settle_waiting(&mut self) {
        for pane in self.conversations.waiting.panes() {
            if let Some(Some(told)) = self.conversations.told.get(&pane).cloned() {
                self.tell_conversation(pane, Some(told));
            } else {
                // Not watched: no one to tell.
                let agent = self.agent_state(pane);
                self.conversations.waiting.settle(pane, None, agent, Instant::now());
            }
        }
    }

    /// Tells the clients watching `pane` its conversation as it is `now`,
    /// with the prompts that wait there.
    fn tell_conversation(&mut self, pane: PaneId, now: Option<Arc<Conversation>>) {
        let agent = self.agent_state(pane);
        let waiting =
            self.conversations.waiting.settle(pane, now.as_deref(), agent, Instant::now());
        let now = now.map(|now| {
            if now.waiting == waiting {
                now
            } else {
                Arc::new(Conversation { waiting, ..Conversation::clone(&now) })
            }
        });
        let before = self.conversations.told.insert(pane, now.clone());
        let Some(update) = change(before, now.as_deref()) else { return };
        for client in self.clients.watching_conversation(pane) {
            self.clients.to(client, Event::Conversation { pane, update: update.clone() });
        }
    }

    /// How the agent in `pane` is doing; `None` without one.
    fn agent_state(&self, pane: PaneId) -> Option<AgentState> {
        let agent = self.activity.pane(pane).and_then(|activity| activity.agent.as_ref());
        agent.map(|agent| agent.state)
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
        let waiting = Vec::new();
        Arc::new(Conversation {
            agent: AgentKind::ClaudeCode,
            session,
            entries,
            earlier: false,
            waiting,
        })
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

        fn earlier(&mut self, before: &str) -> Option<Page> {
            let entries = conversation(&["before"]).entries.clone();
            (before == "a").then_some(Page { entries, earlier: false })
        }

        fn image(&mut self, tool: &str, index: usize) -> Option<Image> {
            let image = Image { media_type: "image/png".into(), data: "aW1n".into() };
            (tool == "call" && index == 0).then_some(image)
        }
    }

    #[test]
    fn earlier_entries_are_read_of_the_session_followed() {
        let mut readers = Readers {
            panes: HashMap::new(),
            open: |_, _| Some(Box::new(Unchanging { told: false })),
        };
        let pane = PaneId::new();
        assert!(readers.earlier(pane, "s", "a").is_err(), "not followed");
        readers.read(vec![(pane, Some((AgentKind::ClaudeCode, "s".to_owned())), true)]);
        let found = readers.earlier(pane, "s", "a").unwrap();
        assert_eq!(found.entries[0].id, "before");
        assert!(readers.earlier(pane, "other", "a").is_err(), "another session");
        assert!(readers.earlier(pane, "s", "gone").is_err(), "an entry not there");
    }

    #[test]
    fn images_are_read_of_the_session_followed() {
        let mut readers = Readers {
            panes: HashMap::new(),
            open: |_, _| Some(Box::new(Unchanging { told: false })),
        };
        let pane = PaneId::new();
        assert!(readers.image(pane, "s", "call", 0).is_err(), "not followed");
        readers.read(vec![(pane, Some((AgentKind::ClaudeCode, "s".to_owned())), true)]);
        assert_eq!(readers.image(pane, "s", "call", 0).unwrap().data, "aW1n");
        assert!(readers.image(pane, "other", "call", 0).is_err(), "another session");
        assert!(readers.image(pane, "s", "call", 1).is_err(), "an image not there");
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
        let unknown = Some((AgentKind::Codex, "x".to_owned()));
        assert_eq!(readers.read(vec![(pane, unknown, false)]), vec![(pane, None)]);

        // Panes not watched any more are forgotten.
        assert_eq!(readers.read(Vec::new()), Read::new());
        assert!(readers.panes.is_empty());
    }
}
