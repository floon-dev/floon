//! The remote side of sharing a session: the secret and link of each
//! invite the engine opens, and the joins waiting for the owner. What a
//! guest may see and do is the engine's; this part makes the invites
//! reachable through the relay and tells the service who joined.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use engine::{Client, ClientKind, EngineHandle, SessionsSent};
use model::{PersonId, Workspace};
use protocol::{AskId, Command, Event, Grant, InviteId, RequestId};
use relay::wire::{Key, Token};
use tokio::sync::watch;

use e2e::hello::DeviceHello;

use crate::invite::Invite;

/// What the service learns from sharing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    /// The engine opened an invite: it needs its secret and link
    /// ([`Sharer::open`]).
    Opened(InviteId),
    /// An invite to register at the relay, once more: a new one, or one
    /// used, which the relay forgets on use.
    Invite(Token),
    /// The owner answered the join of `device`: as `person`, or no.
    Answered { device: Key, person: Option<PersonId> },
    /// Who is in which session changed.
    People,
}

/// A join on its way to the owner.
#[derive(Debug, Clone, Copy)]
struct Join {
    device: Key,
}

/// floon's own client of the engine for sharing.
pub(crate) struct Sharer {
    client: Client,
    workspace: Arc<Workspace>,
    /// The workspace for guests' sessions, which are not told it: their
    /// web apps are checked against it.
    published: watch::Sender<Arc<Workspace>>,
    invites: HashMap<InviteId, Invite>,
    /// The invites whose links the engine was told: those registered at
    /// the relay, which lets guests through with them.
    told: HashSet<InviteId>,
    /// Joins sent to the engine, until it says what waits.
    sent: HashMap<RequestId, Join>,
    /// Joins waiting for the owner.
    asked: HashMap<AskId, Join>,
    /// What to tell the service next.
    changes: Vec<Change>,
}

impl Sharer {
    pub(crate) fn start(engine: &EngineHandle) -> Self {
        let client =
            engine.connect_with(ClientKind::Remote(Grant::Owner), SessionsSent::WhileWatched);
        Self {
            client,
            workspace: Arc::default(),
            published: watch::channel(Arc::default()).0,
            invites: HashMap::new(),
            told: HashSet::new(),
            sent: HashMap::new(),
            asked: HashMap::new(),
            changes: Vec::new(),
        }
    }

    /// The workspace as it is now, and as it changes.
    pub(crate) fn workspace(&self) -> watch::Receiver<Arc<Workspace>> {
        self.published.subscribe()
    }

    /// The people in at least one session.
    pub(crate) fn guests(&self) -> HashSet<PersonId> {
        let shares = self.workspace.panes().filter_map(|pane| pane.share.as_ref());
        shares.flat_map(|share| share.guests.iter().copied()).collect()
    }

    /// Whether `person` is in the pane of a notification.
    pub(crate) fn sees(&self, person: PersonId, pane: model::PaneId) -> bool {
        self.workspace.sees(person, pane)
    }

    /// Keeps the secret and link of an invite the engine opened, and
    /// tells the engine its link.
    pub(crate) fn open(&mut self, id: InviteId, invite: Invite) {
        self.changes.push(Change::Invite(invite.token()));
        self.invites.insert(id, invite);
    }

    /// Tells the engine the links of the invites the relay now knows,
    /// which it shows: a guest can use them at once.
    pub(crate) fn registered(&mut self) {
        for (id, invite) in &self.invites {
            if self.told.insert(*id) {
                let link = invite.link().to_owned();
                self.client.connection.send(Command::InviteLink { invite: *id, link });
            }
        }
    }

    /// The tokens of the open invites, to register again at the relay.
    pub(crate) fn tokens(&self) -> Vec<Token> {
        self.invites.values().map(Invite::token).collect()
    }

    /// Whether an invite is open: floon then stays at the relay.
    pub(crate) fn inviting(&self) -> bool {
        !self.invites.is_empty()
    }

    /// The open invite whose secret `try_secret` accepts, if any.
    pub(crate) fn invite_for<T>(
        &self,
        mut try_secret: impl FnMut(&[u8; 32]) -> Option<T>,
    ) -> Option<(InviteId, T)> {
        self.invites.iter().find_map(|(id, invite)| try_secret(invite.secret()).map(|t| (*id, t)))
    }

    /// Asks the owner to let `device` join through `invite`, as `hello`
    /// says, with the code both screens show. A device that joined before
    /// is the same person again.
    pub(crate) fn ask(
        &mut self,
        invite: InviteId,
        device: Key,
        known: Option<PersonId>,
        hello: DeviceHello,
        code: String,
    ) {
        let name = hello.person.clone().unwrap_or_else(|| hello.name.clone());
        let command = Command::AskToJoin {
            invite,
            name,
            device: hello.name,
            platform: hello.platform,
            code,
            person: known,
        };
        let request = self.client.connection.send(command);
        self.sent.insert(request, Join { device });
        // The relay used its token up.
        if let Some(invite) = self.invites.get(&invite) {
            self.changes.push(Change::Invite(invite.token()));
        }
    }

    /// Withdraws the join of `device`, which left before the owner
    /// answered.
    pub(crate) fn withdraw(&mut self, device: Key) {
        let asked = self.asked.iter().find(|(_, join)| join.device == device);
        if let Some((&ask, _)) = asked {
            self.asked.remove(&ask);
            self.client.connection.send(Command::Deny { ask });
        }
        self.sent.retain(|_, join| join.device != device);
    }

    /// The next change; none once the engine stopped.
    pub(crate) async fn next(&mut self) -> Option<Change> {
        loop {
            if !self.changes.is_empty() {
                return Some(self.changes.remove(0));
            }
            let event = self.client.events.recv().await?;
            self.event(event);
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Model { workspace, .. } => {
                let before = self.guests_by_pane();
                self.published.send_replace(Arc::clone(&workspace));
                self.workspace = workspace;
                if self.guests_by_pane() != before {
                    self.changes.push(Change::People);
                }
            }
            Event::Sharing { invites, .. } => {
                self.invites.retain(|id, _| invites.iter().any(|open| open.id == *id));
                self.told.retain(|id| self.invites.contains_key(id));
                // Every open invite is registered again: one kept open
                // longer stays at the relay as long.
                let tokens = self.tokens();
                self.changes.extend(tokens.into_iter().map(Change::Invite));
                let new = invites.iter().filter(|open| !self.invites.contains_key(&open.id));
                self.changes.extend(new.map(|open| Change::Opened(open.id)));
            }
            Event::Asked { request, ask } => {
                if let Some(join) = self.sent.remove(&request) {
                    self.asked.insert(ask, join);
                }
            }
            Event::Joined { ask, person } => {
                if let Some(join) = self.asked.remove(&ask) {
                    self.changes.push(Change::Answered { device: join.device, person });
                }
            }
            Event::Error { request: Some(request), message, .. } => {
                if let Some(join) = self.sent.remove(&request) {
                    tracing::info!(%message, "join refused");
                    self.changes.push(Change::Answered { device: join.device, person: None });
                }
            }
            _ => {}
        }
    }

    /// Who is in which pane, to tell when it changed.
    fn guests_by_pane(&self) -> Vec<(model::PaneId, model::Share)> {
        let panes = self.workspace.panes();
        panes.filter_map(|pane| pane.share.clone().map(|share| (pane.id, share))).collect()
    }
}
