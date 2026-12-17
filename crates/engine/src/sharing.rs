//! Sharing sessions: the invites, what waits for the owner, and telling
//! each client its part. Who is in which session is in the workspace, with
//! each pane; the owner's clients learn it from there, a guest only from
//! [`Event::Shared`], with what is about their sessions alone.

use std::{
    collections::HashSet,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use model::{PaneId, PersonId, Project, Share, Workspace};
use protocol::{
    Activity, Ask, AskId, AskKind, Command, ErrorCode, Event, INVITE_FOR, Invite, InviteId,
    MOST_INVITES, Presence, SharedGuest, SharedSession, SharedWebApp, Snapshot, Unshare,
};

use crate::{
    ClientId, Engine,
    clients::{Outbox, Route},
};

/// The invites and what waits for the owner: kept while floon runs.
#[derive(Debug, Default)]
pub(crate) struct Sharing {
    invites: Vec<Invite>,
    asks: Vec<Ask>,
    next: u64,
    /// Guests taken out of a pane or who left it, to tell them why it is
    /// gone; otherwise it ended.
    out: Vec<Out>,
    /// What the owner's clients were told last.
    told: Option<Told>,
}

/// A guest out of a pane, and why.
#[derive(Debug)]
struct Out {
    person: PersonId,
    pane: PaneId,
    why: Unshare,
}

/// What the owner's clients are told of sharing.
type Told = (Arc<Vec<Invite>>, Arc<Vec<Ask>>, Arc<Presence>);

impl Sharing {
    fn next(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Drops what no longer applies to `workspace`: invites and asks of
    /// panes gone, and asks to write of who left or writes already.
    fn settle(&mut self, workspace: &Workspace, now: u64) {
        let exists = |pane: PaneId| workspace.find_pane(pane).is_some();
        self.invites.retain(|invite| invite.until > now && exists(invite.pane));
        self.asks.retain(|ask| match ask.kind {
            AskKind::Join { .. } => exists(ask.pane),
            AskKind::Write { person } => {
                workspace.sees(person, ask.pane) && !workspace.writes(person, ask.pane)
            }
        });
    }
}

/// Now, in seconds since 1970.
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

impl Engine {
    /// Carries out a command about sharing.
    pub(crate) fn share_command(&mut self, route: Route, command: Command) {
        let guest = self.clients.get(route.client).and_then(|viewer| viewer.kind.guest());
        match (command, guest) {
            (Command::AskToWrite { pane }, Some(person)) => {
                let asked = self
                    .sharing
                    .asks
                    .iter()
                    .any(|ask| ask.pane == pane && ask.kind == AskKind::Write { person });
                if !asked && !self.workspace.writes(person, pane) {
                    let id = AskId(self.sharing.next());
                    self.sharing.asks.push(Ask { id, pane, kind: AskKind::Write { person } });
                }
            }
            (Command::GiveBackWriting { pane }, Some(person)) => {
                self.edit(route, |workspace| workspace.take_writing(pane, Some(person)));
            }
            (Command::Leave { pane }, Some(person)) => {
                self.sharing.out.push(Out { person, pane, why: Unshare::Left });
                self.edit(route, |workspace| workspace.remove_guest(pane, person));
            }
            (_, Some(_))
            | (
                Command::AskToWrite { .. }
                | Command::GiveBackWriting { .. }
                | Command::Leave { .. },
                None,
            ) => {
                let message = "Not allowed here".to_owned();
                return self.answer_error(route, ErrorCode::NotAllowed, message);
            }
            (Command::Share { pane }, None) => self.invite(route, pane),
            (Command::CancelInvite { invite }, None) => {
                self.sharing.invites.retain(|open| open.id != invite);
            }
            (Command::InviteLink { invite, link }, None) => {
                if let Some(open) = self.sharing.invites.iter_mut().find(|open| open.id == invite) {
                    open.link = Some(link);
                }
            }
            (Command::AskToJoin { invite, name, device, platform, code, person }, None) => {
                let Some(pane) = self.invite_pane(invite) else {
                    let message = "The invite expired".to_owned();
                    return self.answer_error(route, ErrorCode::NotFound, message);
                };
                let id = AskId(self.sharing.next());
                let kind = AskKind::Join { name, device, platform, code, person };
                self.sharing.asks.push(Ask { id, pane, kind });
                self.clients.to(route.client, Event::Asked { request: route.request, ask: id });
            }
            (Command::Allow { ask }, None) => self.answer_ask(route, ask, true),
            (Command::Deny { ask }, None) => self.answer_ask(route, ask, false),
            (Command::GiveWriting { pane, person }, None) => {
                self.edit(route, |workspace| workspace.give_writing(pane, person));
            }
            (Command::TakeWriting { pane }, None) => {
                self.edit(route, |workspace| workspace.take_writing(pane, None));
            }
            (Command::RemoveGuest { pane, person }, None) => {
                self.sharing.out.push(Out { person, pane, why: Unshare::Removed });
                self.edit(route, |workspace| workspace.remove_guest(pane, person));
            }
            (Command::ShareWebApp { pane, shared }, None) => {
                self.edit(route, |workspace| workspace.share_web_app(pane, shared));
            }
            (Command::StopSharing { pane }, None) => {
                self.sharing.invites.retain(|invite| invite.pane != pane);
                self.edit(route, |workspace| workspace.stop_sharing(pane));
            }
            (command, None) => {
                tracing::warn!(?command, "not a sharing command");
                return;
            }
        }
        self.publish_sharing();
    }

    /// Opens an invite to `pane`, or keeps the open one longer.
    fn invite(&mut self, route: Route, pane: PaneId) {
        if self.workspace.find_pane(pane).is_none() {
            let message = "That session is closed".to_owned();
            return self.answer_error(route, ErrorCode::NotFound, message);
        }
        if !runs_agent(&self.activity, pane) {
            let message = "Only agent sessions can be shared".to_owned();
            return self.answer_error(route, ErrorCode::NoAgent, message);
        }
        let until = now() + INVITE_FOR.as_secs();
        if let Some(open) = self.sharing.invites.iter_mut().find(|open| open.pane == pane) {
            open.until = until;
        } else if self.sharing.invites.len() >= MOST_INVITES {
            let message = format!("At most {MOST_INVITES} sessions can be joined at once");
            self.answer_error(route, ErrorCode::NotAllowed, message);
        } else {
            let id = InviteId(self.sharing.next());
            self.sharing.invites.push(Invite { id, pane, until, link: None });
        }
    }

    /// The pane an open invite is for.
    fn invite_pane(&self, invite: InviteId) -> Option<PaneId> {
        let open = self.sharing.invites.iter().find(|open| open.id == invite);
        open.filter(|open| open.until > now()).map(|open| open.pane)
    }

    /// Lets in, or not, what waits.
    fn answer_ask(&mut self, route: Route, id: AskId, allow: bool) {
        let Some(index) = self.sharing.asks.iter().position(|ask| ask.id == id) else {
            let message = "Already answered".to_owned();
            return self.answer_error(route, ErrorCode::NotFound, message);
        };
        let Ask { pane, kind, .. } = self.sharing.asks.remove(index);
        match (kind, allow) {
            (AskKind::Join { name, person, .. }, true) => {
                let mut workspace = (*self.workspace).clone();
                let person = person
                    .filter(|person| workspace.person(*person).is_some())
                    .unwrap_or_else(|| workspace.add_person(&name));
                match workspace.add_guest(pane, person) {
                    Ok(()) => {
                        self.replace_workspace(workspace);
                        self.tell_owners(&Event::Joined { ask: id, person: Some(person) });
                    }
                    Err(err) => {
                        self.tell_owners(&Event::Joined { ask: id, person: None });
                        self.answer_error(route, (&err).into(), err.to_string());
                    }
                }
            }
            (AskKind::Join { .. }, false) => {
                self.tell_owners(&Event::Joined { ask: id, person: None });
            }
            (AskKind::Write { person }, true) => {
                self.edit(route, |workspace| workspace.give_writing(pane, person));
            }
            (AskKind::Write { .. }, false) => {}
        }
    }

    /// Changes the workspace as `change` does, or tells `route` why not.
    fn edit(&mut self, route: Route, change: impl FnOnce(&mut Workspace) -> model::Result<()>) {
        let mut workspace = (*self.workspace).clone();
        match change(&mut workspace) {
            Ok(()) => self.replace_workspace(workspace),
            Err(err) => self.answer_error(route, (&err).into(), err.to_string()),
        }
    }

    /// Tells a client that just connected what the owner's clients were
    /// told of sharing last: it hears only of changes from now on.
    pub(crate) fn tell_sharing(&self, client: ClientId) {
        let Some((invites, asks, presence)) = self.sharing.told.clone() else { return };
        if self.clients.owners().any(|owner| owner == client) {
            self.clients.to(client, Event::Sharing { invites, asks, presence });
        }
    }

    fn tell_owners(&self, event: &Event) {
        for client in self.clients.owners() {
            self.clients.to(client, event.clone());
        }
    }

    /// Ends the sharing of each pane whose agent ended since `before`:
    /// what is left there is a shell, and no one is let into it.
    fn end_shares_of_ended_agents(&mut self, before: &Activity) {
        let ended: Vec<PaneId> = before
            .panes
            .keys()
            .copied()
            .filter(|pane| runs_agent(before, *pane) && !runs_agent(&self.activity, *pane))
            .collect();
        if ended.is_empty() {
            return;
        }
        self.sharing.invites.retain(|invite| !ended.contains(&invite.pane));
        self.sharing.asks.retain(|ask| !ended.contains(&ask.pane));
        let mut workspace = (*self.workspace).clone();
        let mut changed = false;
        for pane in ended {
            if workspace.find_pane(pane).is_some_and(|(_, _, pane)| pane.share.is_some()) {
                changed |= workspace.stop_sharing(pane).is_ok();
            }
        }
        if changed {
            self.replace_workspace(workspace);
        }
    }

    /// Follows the agents that came and went since `before`: a share
    /// whose agent ended ends, and guests reach a shared pane only while
    /// an agent runs there.
    pub(crate) fn sharing_follows_agents(&mut self, before: &Activity) {
        self.end_shares_of_ended_agents(before);
        self.publish_sharing();
    }

    /// Drops invites that expired.
    pub(crate) fn expire_invites(&mut self) {
        let now = now();
        if self.sharing.invites.iter().any(|invite| invite.until <= now) {
            self.publish_sharing();
        }
    }

    /// Tells each client what changed of sharing: the owner's clients the
    /// invites, asks and who is connected; each guest their sessions, and
    /// which they are no longer in, and why.
    pub(crate) fn publish_sharing(&mut self) {
        self.sharing.settle(&self.workspace, now());
        let mut online: Vec<PersonId> =
            self.clients.iter().filter_map(|(_, viewer)| viewer.kind.guest()).collect();
        online.sort_unstable();
        online.dedup();
        let told = (
            Arc::new(self.sharing.invites.clone()),
            Arc::new(self.sharing.asks.clone()),
            Arc::new(Presence { online: online.clone() }),
        );
        if self.sharing.told.as_ref() != Some(&told) {
            let (invites, asks, presence) = told.clone();
            self.tell_owners(&Event::Sharing { invites, asks, presence });
            self.sharing.told = Some(told);
        }
        self.publish_shared(&online);
    }

    /// Tells each guest the sessions shared with them, where it changed.
    fn publish_shared(&mut self, online: &[PersonId]) {
        let snapshot = Snapshot {
            workspace: &self.workspace,
            view: &self.saved_view,
            activity: &self.activity,
            sessions: &self.agent_sessions,
        };
        let outbox = self.clients.outbox().clone();
        let activity = &self.activity;
        let out = std::mem::take(&mut self.sharing.out);
        for (client, viewer) in self.clients.iter_mut() {
            let Some(person) = viewer.kind.guest() else { continue };
            let sessions = Arc::new(shared(&snapshot, person, online, &self.sharing.asks));
            if viewer.shared.as_ref() == Some(&sessions) {
                continue;
            }
            let before = panes_of(viewer.shared.as_deref());
            let panes = panes_of(Some(&sessions));
            // Why a session is gone comes first: a guest left with none is
            // disconnected once told.
            tell_gone(&outbox, client, person, before.difference(&panes), &out);
            // Of the rest, only what an agent runs in reaches them.
            let seen_before = reached(viewer.shared.as_deref());
            let seen = reached(Some(&sessions));
            viewer.conversations.retain(|pane| seen.contains(pane));
            let new = !seen.is_subset(&seen_before);
            outbox.let_see(client, seen);
            tell_shared(&outbox, client, &sessions, new.then_some(activity));
            viewer.shared = Some(sessions);
        }
    }
}

/// Whether an agent runs in `pane`: only that is shared, and reaches
/// guests.
pub(crate) fn runs_agent(activity: &Activity, pane: PaneId) -> bool {
    activity.pane(pane).is_some_and(|pane| pane.agent.is_some())
}

/// The panes of `sessions` an agent runs in: what of them reaches a guest.
fn reached(sessions: Option<&Vec<SharedSession>>) -> HashSet<PaneId> {
    let live = sessions.into_iter().flatten().filter(|session| !session.waiting_for_agent);
    live.map(|session| session.pane).collect()
}

/// The panes of `sessions`.
fn panes_of(sessions: Option<&Vec<SharedSession>>) -> HashSet<PaneId> {
    sessions.into_iter().flatten().map(|session| session.pane).collect()
}

/// Tells `client`, a device of `person`, that they are no longer in the
/// panes `gone`, and why: as `out` says, or the session ended.
fn tell_gone<'a>(
    outbox: &Outbox,
    client: ClientId,
    person: PersonId,
    gone: impl Iterator<Item = &'a PaneId>,
    out: &[Out],
) {
    for &pane in gone {
        let why = out.iter().find(|out| out.person == person && out.pane == pane);
        let why = why.map_or(Unshare::Ended, |out| out.why);
        outbox.to(client, Event::Unshared { pane, why });
    }
}

/// Tells `client`, a guest's, the sessions shared with them; with what
/// their agents are doing, `activity`, where one is new to them, who was
/// told nothing of it before.
fn tell_shared(
    outbox: &Outbox,
    client: ClientId,
    sessions: &Arc<Vec<SharedSession>>,
    activity: Option<&Arc<protocol::Activity>>,
) {
    outbox.to(client, Event::Shared { sessions: Arc::clone(sessions) });
    if let Some(activity) = activity {
        outbox.to(client, Event::Activity { activity: Arc::clone(activity) });
    }
}

/// The sessions shared with `person`, as they see them.
fn shared(
    snapshot: &Snapshot<'_>,
    person: PersonId,
    online: &[PersonId],
    asks: &[Ask],
) -> Vec<SharedSession> {
    let workspace = snapshot.workspace;
    workspace
        .shared_with(person)
        .map(|(project, _, pane)| {
            let share = pane.share.clone().unwrap_or_default();
            let guests = share
                .guests
                .iter()
                .filter_map(|guest| workspace.person(*guest))
                .map(|guest| SharedGuest {
                    person: guest.id,
                    name: guest.name.clone(),
                    writes: share.writes(guest.id),
                    online: online.contains(&guest.id),
                    you: guest.id == person,
                })
                .collect();
            SharedSession {
                pane: pane.id,
                label: snapshot.pane_label(pane.id),
                status: snapshot.pane_status(pane.id),
                project: project.name.clone(),
                color: project.color,
                guests,
                writes: share.writes(person),
                asked: asks
                    .iter()
                    .any(|ask| ask.pane == pane.id && ask.kind == AskKind::Write { person }),
                waiting_for_agent: !runs_agent(snapshot.activity, pane.id),
                web_app: shared_web_app(project, &share),
            }
        })
        .collect()
}

/// `project`'s web app, if `share` comes with it ([`Project::web_app_shared`]).
fn shared_web_app(project: &Project, share: &Share) -> Option<SharedWebApp> {
    let preview = project.web_app_shared(share)?;
    Some(SharedWebApp {
        project: project.id,
        address: preview.address.to_string(),
        also: preview.also.iter().map(ToString::to_string).collect(),
    })
}
