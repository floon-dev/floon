//! The remote side of sharing a session: the secret and link of each
//! invite the engine opens, and the joins waiting for the owner. What a
//! guest may see and do is the engine's; this part makes the invites
//! reachable through the relay and tells the service who joined.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use e2e::hello::DeviceHello;
use engine::{Client, ClientOptions, EngineHandle};
use model::{PaneId, PersonId, Workspace};
use protocol::{Answer, AskId, Command, Event, InviteId, RequestId, Topic, Topics};
use relay::wire::{Key, Token};
use tokio::sync::watch;

use crate::invite::Invite;

/// What the service learns from sharing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    /// The engine opened an invite to `pane`, good until `until`: it
    /// needs its secret and link ([`Sharer::open`]).
    Opened { id: InviteId, pane: PaneId, until: Instant },
    /// An invite to register at the relay, once more: a new one, or one
    /// used, which the relay forgets on use.
    Invite(Token),
    /// The owner answered the join of `device` to `pane`: as `person`, or
    /// no.
    Answered { device: Key, pane: PaneId, person: Option<PersonId> },
}

/// An open invite, made reachable.
struct Open {
    invite: Invite,
    pane: PaneId,
}

/// A join on its way to the owner.
#[derive(Debug, Clone, Copy)]
struct Join {
    device: Key,
    pane: PaneId,
}

/// floon's own client of the engine for sharing.
pub(crate) struct Sharer {
    client: Client,
    workspace: Arc<Workspace>,
    /// The workspace for guests' sessions, which are not told it: their
    /// web apps are checked against it.
    published: watch::Sender<Arc<Workspace>>,
    invites: HashMap<InviteId, Open>,
    /// The invites whose links the engine was told: those registered at
    /// the relay, which lets guests through with them.
    told: HashSet<InviteId>,
    /// The invites sent to the relay, by each ping that follows them, in
    /// turn: registered once the relay answers it.
    confirming: VecDeque<Vec<InviteId>>,
    /// Joins sent to the engine, until it says what waits.
    sent: HashMap<RequestId, Join>,
    /// Joins sent whose devices left before the engine said what waits:
    /// denied once it does.
    withdrawn: HashSet<RequestId>,
    /// Joins waiting for the owner; also those withdrawn, whose answer
    /// may have crossed the denial.
    asked: HashMap<AskId, Join>,
    /// What to tell the service next.
    changes: Vec<Change>,
}

impl Sharer {
    pub(crate) fn start(engine: &EngineHandle) -> Self {
        let topics = Topics::of(&[Topic::Workspace, Topic::Sharing, Topic::Joined]);
        let client = engine.connect(ClientOptions::service(topics));
        Self {
            client,
            workspace: Arc::default(),
            published: watch::channel(Arc::default()).0,
            invites: HashMap::new(),
            told: HashSet::new(),
            confirming: VecDeque::new(),
            sent: HashMap::new(),
            withdrawn: HashSet::new(),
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

    /// The panes shared with `person`.
    pub(crate) fn panes_of(&self, person: PersonId) -> HashSet<PaneId> {
        self.workspace.shared_with(person).map(|(_, _, pane)| pane.id).collect()
    }

    /// Takes `person` out of `pane` again: let in after their device left.
    pub(crate) fn remove_guest(&self, pane: PaneId, person: PersonId) {
        self.client.connection.send(Command::RemoveGuest { pane, person });
    }

    /// Keeps the secret and link of an invite the engine opened to
    /// `pane`, to register at the relay and then tell the engine.
    pub(crate) fn open(&mut self, id: InviteId, pane: PaneId, invite: Invite) {
        self.changes.push(Change::Invite(invite.token()));
        self.invites.insert(id, Open { invite, pane });
    }

    /// Notes the invites just sent to the relay, which a ping follows; how
    /// many pings the relay is to answer then.
    pub(crate) fn sent(&mut self) -> usize {
        let sent = self.invites.keys().filter(|id| !self.told.contains(id)).copied().collect();
        self.confirming.push_back(sent);
        self.confirming.len()
    }

    /// Tells the engine the links of the invites sent before the ping the
    /// relay answered, which it shows: the relay knows them, so a guest can
    /// use them at once.
    pub(crate) fn registered(&mut self) {
        for id in self.confirming.pop_front().unwrap_or_default() {
            let Some(open) = self.invites.get(&id) else { continue };
            if self.told.insert(id) {
                let link = open.invite.link().to_owned();
                self.client.connection.send(Command::InviteLink { invite: id, link });
            }
        }
    }

    /// Forgets the pings sent, once the connection to the relay is lost:
    /// their answers do not come.
    pub(crate) fn unconfirmed(&mut self) {
        self.confirming.clear();
    }

    /// The tokens of the open invites, to register again at the relay.
    pub(crate) fn tokens(&self) -> Vec<Token> {
        self.invites.values().map(|open| open.invite.token()).collect()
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
        let mut invites = self.invites.iter();
        invites.find_map(|(id, open)| try_secret(open.invite.secret()).map(|t| (*id, t)))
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
        // Found by `invite_for` just before.
        let Some(pane) = self.invites.get(&invite).map(|open| open.pane) else { return };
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
        self.sent.insert(request, Join { device, pane });
    }

    /// Withdraws the join of `device`, which left before the owner
    /// answered: denied now, or once the engine says what waits.
    pub(crate) fn withdraw(&mut self, device: Key) {
        for (&ask, _) in self.asked.iter().filter(|(_, join)| join.device == device) {
            self.client.connection.send(Command::Deny { ask });
        }
        let sent = self.sent.iter().filter(|(_, join)| join.device == device);
        self.withdrawn.extend(sent.map(|(&request, _)| request));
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
                self.published.send_replace(Arc::clone(&workspace));
                self.workspace = workspace;
            }
            Event::Sharing { invites, .. } => {
                self.invites.retain(|id, _| invites.iter().any(|open| open.id == *id));
                self.told.retain(|id| self.invites.contains_key(id));
                for invite in invites.iter() {
                    let until = instant(invite.until);
                    if let Some(open) = self.invites.get_mut(&invite.id) {
                        open.invite.keep_until(until);
                    } else {
                        let (id, pane) = (invite.id, invite.pane);
                        self.changes.push(Change::Opened { id, pane, until });
                    }
                }
                // Every open invite is registered again: one kept open
                // longer stays at the relay as long.
                let tokens = self.tokens();
                self.changes.extend(tokens.into_iter().map(Change::Invite));
            }
            Event::Answer { request, answer: Answer::Asked(ask) } => {
                if let Some(join) = self.sent.remove(&request) {
                    if self.withdrawn.remove(&request) {
                        self.client.connection.send(Command::Deny { ask });
                    }
                    self.asked.insert(ask, join);
                }
            }
            Event::Joined { ask, person } => {
                if let Some(Join { device, pane }) = self.asked.remove(&ask) {
                    self.changes.push(Change::Answered { device, pane, person });
                }
            }
            Event::Answer { request, answer: Answer::Failed(failure) } => {
                self.withdrawn.remove(&request);
                if let Some(Join { device, pane }) = self.sent.remove(&request) {
                    tracing::info!(message = failure.message, "join refused");
                    self.changes.push(Change::Answered { device, pane, person: None });
                }
            }
            _ => {}
        }
    }
}

/// The instant of `until`, in seconds since 1970.
fn instant(until: u64) -> Instant {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    Instant::now() + Duration::from_secs(until.saturating_sub(now))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use protocol::INVITE_FOR;
    use store::Saved;
    use tokio::time::timeout;

    use super::*;
    use crate::invite::Purpose;

    const DEVICE: Key = Key([7; 32]);

    /// An engine with a pane shared, and floon's sharer with the invite
    /// made reachable.
    struct Shared {
        started: engine::Started,
        sharer: Sharer,
        pane: PaneId,
        invite: InviteId,
        _dir: tempfile::TempDir,
    }

    async fn shared() -> Shared {
        let dir = tempfile::tempdir().unwrap();
        let mut started = engine::start(Saved::default(), None, dir.path());
        let Some(Event::Model { workspace, view }) = started.client.events.recv().await else {
            panic!("no model first")
        };
        let pane = view.focused_pane(&workspace).unwrap();
        engine::testing::start_agent(&mut started.client, dir.path(), pane).await;
        let mut sharer = Sharer::start(&started.handle);
        started.client.connection.send(Command::Share { pane });
        let (invite, until) = change(&mut sharer, |change| match change {
            Change::Opened { id, until, .. } => Some((id, until)),
            _ => None,
        })
        .await;
        let made = Invite::new(Purpose::Join, "ws://relay", Key([1; 32]), until);
        sharer.open(invite, pane, made);
        Shared { started, sharer, pane, invite, _dir: dir }
    }

    /// The first change `pick` takes, skipping others.
    async fn change<T>(sharer: &mut Sharer, pick: impl Fn(Change) -> Option<T>) -> T {
        timeout(Duration::from_secs(10), async {
            loop {
                if let Some(found) = pick(sharer.next().await.expect("engine running")) {
                    return found;
                }
            }
        })
        .await
        .expect("the expected change")
    }

    fn hello() -> DeviceHello {
        DeviceHello {
            name: "Pixel".into(),
            platform: "android".into(),
            person: Some("Ana".into()),
            syncs: false,
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_invite_kept_open_longer_is_so_here_too() {
        let Shared { started, mut sharer, pane, invite, .. } = shared().await;
        let before = sharer.invites[&invite].invite.until();
        tokio::time::sleep(Duration::from_millis(1100)).await;
        started.client.connection.send(Command::Share { pane });
        let until = |sharer: &Sharer| sharer.invites[&invite].invite.until();
        timeout(Duration::from_secs(10), async {
            while until(&sharer) <= before {
                sharer.next().await.expect("engine running");
            }
        })
        .await
        .expect("kept open longer");
        assert!(until(&sharer) <= Instant::now() + INVITE_FOR);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_join_withdrawn_before_the_owner_was_asked_is_denied() {
        let Shared { mut sharer, pane, invite, .. } = shared().await;
        sharer.ask(invite, DEVICE, None, hello(), "123 456".into());
        sharer.withdraw(DEVICE);
        let answered = change(&mut sharer, |change| match change {
            Change::Answered { .. } => Some(change),
            _ => None,
        })
        .await;
        assert_eq!(answered, Change::Answered { device: DEVICE, pane, person: None });
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_join_allowed_as_its_device_left_is_told_to_take_them_out() {
        let Shared { mut started, mut sharer, pane, invite, .. } = shared().await;
        sharer.ask(invite, DEVICE, None, hello(), "123 456".into());
        let ask = timeout(Duration::from_secs(10), async {
            loop {
                if let Some(Event::Sharing { asks, .. }) = started.client.events.recv().await
                    && let Some(ask) = asks.first()
                {
                    return ask.id;
                }
            }
        })
        .await
        .expect("the ask");
        // The owner allows as the device leaves.
        started.client.connection.send(Command::Allow { ask });
        sharer.withdraw(DEVICE);
        let person = change(&mut sharer, |change| match change {
            Change::Answered { device, pane: asked, person } => {
                assert_eq!((device, asked), (DEVICE, pane));
                Some(person)
            }
            _ => None,
        })
        .await;
        let person = person.expect("let in before the denial");
        sharer.remove_guest(pane, person);
        timeout(Duration::from_secs(10), async {
            loop {
                if let Some(Event::Model { workspace, .. }) = started.client.events.recv().await
                    && workspace.people.is_empty()
                {
                    return;
                }
            }
        })
        .await
        .expect("no guest without a device");
    }
}
