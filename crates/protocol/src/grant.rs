//! What a client in another process may do and is told: the owner's
//! devices everything a remote client may; a guest only the sessions
//! shared with them. Checked by the engine for every command and every
//! event, whatever the client asks.

use std::{collections::HashSet, sync::Arc};

use model::{PaneId, PersonId, Target, Workspace};
use serde::{Deserialize, Serialize};

use crate::{Command, Event, PaneInput};

/// Whose a client in another process is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grant {
    /// The person floon runs for.
    Owner,
    /// Someone sessions were shared with: sees those, writes to the one
    /// they write to.
    Guest(PersonId),
}

impl Grant {
    /// The guest, for a guest's client.
    #[must_use]
    pub fn guest(self) -> Option<PersonId> {
        match self {
            Self::Owner => None,
            Self::Guest(person) => Some(person),
        }
    }
}

impl Command {
    /// Whether a client in another process with `grant` may send it, as
    /// `workspace` stands.
    #[must_use]
    pub fn allowed_for(&self, grant: Grant, workspace: &Workspace) -> bool {
        if !self.allowed_remotely() {
            return false;
        }
        match grant {
            Grant::Owner => !self.from_guests(),
            Grant::Guest(person) => self.allowed_for_guest(person, workspace),
        }
    }

    /// What a client in another process with `grant` is told when it may
    /// not send it, as `workspace` stands; none when it may.
    #[must_use]
    pub fn refusal(&self, grant: Grant, workspace: &Workspace) -> Option<&'static str> {
        if self.allowed_for(grant, workspace) {
            return None;
        }
        let refusal = match grant {
            Grant::Owner => "Not allowed from another device",
            Grant::Guest(person) => match (self.written_to(), self.target()) {
                (Some(pane), _) if workspace.sees(person, pane) => "Ask to write first",
                (_, Some(Target::Pane(pane))) if workspace.sees(person, pane) => {
                    "Only the owner can do that"
                }
                _ => "Not shared with you",
            },
        };
        Some(refusal)
    }

    /// Whether only a guest sends it, about their own part.
    #[must_use]
    pub fn from_guests(&self) -> bool {
        matches!(self, Self::AskToWrite { .. } | Self::GiveBackWriting { .. } | Self::Leave { .. })
    }

    fn allowed_for_guest(&self, person: PersonId, workspace: &Workspace) -> bool {
        if let Some(pane) = self.written_to() {
            return workspace.writes(person, pane);
        }
        let sees = |pane: &PaneId| workspace.sees(person, *pane);
        match self {
            Self::WatchConversations { panes } => panes.iter().all(sees),
            Self::ReadEarlier { pane, .. }
            | Self::ReadImage { pane, .. }
            | Self::AskToWrite { pane }
            | Self::GiveBackWriting { pane }
            | Self::Leave { pane } => sees(pane),
            _ => false,
        }
    }

    /// The panes whose agent it reads from or writes to: a guest's passes
    /// only while an agent runs in them, so that a guest never reaches the
    /// owner's shell.
    #[must_use]
    pub fn reaches_agent(&self) -> Vec<PaneId> {
        match self {
            Self::WatchConversations { panes } => panes.clone(),
            Self::ReadEarlier { pane, .. } | Self::ReadImage { pane, .. } => vec![*pane],
            command => command.written_to().into_iter().collect(),
        }
    }

    /// The pane it writes to, as at the owner's keyboard: what a guest
    /// sends only as its writer.
    fn written_to(&self) -> Option<PaneId> {
        match self {
            Self::Prompt { pane, .. } | Self::Answer { pane, .. } | Self::Interrupt { pane } => {
                Some(*pane)
            }
            // Typing; the size and the scrolling stay the owner's.
            Self::Pane {
                pane,
                input: PaneInput::Key(_) | PaneInput::Paste(_) | PaneInput::Mouse(_),
            } => Some(*pane),
            _ => None,
        }
    }
}

impl Event {
    /// What a guest who sees `panes` is told of it, if anything: only
    /// what is about those panes, and the answers to their own requests,
    /// which were checked when asked. An image of a conversation is
    /// answered only while they still watch it, which they do only while
    /// they see its pane.
    #[must_use]
    pub fn for_guest(&self, panes: &HashSet<PaneId>) -> Option<Self> {
        let sees = |pane: &PaneId| panes.contains(pane);
        match self {
            Self::Shared { .. }
            | Self::Unshared { .. }
            | Self::Image { .. }
            | Self::Taken { .. }
            | Self::Error { request: Some(_), .. }
            | Self::ShutdownComplete => Some(self.clone()),
            Self::Activity { activity } => {
                Some(Self::Activity { activity: Arc::new(activity.only(panes)) })
            }
            Self::Screen { pane }
            | Self::Attention { pane, .. }
            | Self::Conversation { pane, .. }
            | Self::Earlier { pane, .. }
                if sees(pane) =>
            {
                Some(self.clone())
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use model::Axis;
    use screen::{KeyCode, KeyInput, Modifiers};

    use super::*;
    use crate::{Activity, ErrorCode, RequestId};

    struct Setup {
        workspace: Workspace,
        shared: PaneId,
        other: PaneId,
        ana: PersonId,
    }

    fn setup() -> Setup {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Some("app".into()), "/tmp/app".into());
        let shared = workspace.project(project).unwrap().tabs[0].panes()[0].id;
        let other = workspace.split_pane(shared, Axis::Vertical).unwrap();
        let ana = workspace.add_person("Ana");
        workspace.add_guest(shared, ana).unwrap();
        Setup { workspace, shared, other, ana }
    }

    fn prompt(pane: PaneId) -> Command {
        Command::Prompt { pane, text: "hi".into(), attachments: Vec::new() }
    }

    #[test]
    fn the_owner_may_everything_a_remote_client_may() {
        let Setup { workspace, shared, .. } = setup();
        assert!(prompt(shared).allowed_for(Grant::Owner, &workspace));
        assert!(Command::ClosePane { pane: shared }.allowed_for(Grant::Owner, &workspace));
        assert!(!Command::Shutdown.allowed_for(Grant::Owner, &workspace));
        assert!(!Command::AskToWrite { pane: shared }.allowed_for(Grant::Owner, &workspace));
    }

    /// Sync is set in floon's own interface only: no other device or
    /// guest sends any of it, a project's default neither.
    #[test]
    fn sync_comes_from_floons_own_interface_only() {
        let Setup { workspace, shared, ana, .. } = setup();
        let project = workspace.projects[0].id;
        let commands = [
            Command::SetProjectSync { project, mode: crate::SyncMode::Private },
            Command::SetSync { pane: shared, mode: crate::SyncMode::Private },
            Command::SyncNow { pane: shared },
            Command::ListSynced,
            Command::ContinueSynced { project, version: "v".into() },
        ];
        for command in commands {
            for grant in [Grant::Owner, Grant::Guest(ana)] {
                assert!(!command.allowed_for(grant, &workspace), "{command:?}");
            }
        }
    }

    #[test]
    fn what_floons_own_services_tell_the_engine_comes_from_no_other_process() {
        let Setup { workspace, ana, .. } = setup();
        let link = Command::InviteLink { invite: crate::InviteId(1), link: "x".into() };
        let join = Command::AskToJoin {
            invite: crate::InviteId(1),
            name: "Eve".into(),
            device: "Pixel".into(),
            platform: "android".into(),
            code: "123 456".into(),
            person: None,
        };
        for grant in [Grant::Owner, Grant::Guest(ana)] {
            assert!(!link.allowed_for(grant, &workspace));
            assert!(!join.allowed_for(grant, &workspace));
        }
        assert_eq!(link.refusal(Grant::Owner, &workspace), Some("Not allowed from another device"));
    }

    #[test]
    fn a_guest_is_told_why_a_command_is_refused() {
        let Setup { workspace, shared, other, ana } = setup();
        let guest = Grant::Guest(ana);
        let key = PaneInput::Key(KeyInput { code: KeyCode::Enter, modifiers: Modifiers::empty() });
        let resize = PaneInput::Resize(screen::GridSize::new(80, 24));
        assert_eq!(prompt(shared).refusal(guest, &workspace), Some("Ask to write first"));
        let typing = Command::Pane { pane: shared, input: key };
        assert_eq!(typing.refusal(guest, &workspace), Some("Ask to write first"));
        for command in [
            Command::ClosePane { pane: shared },
            Command::RemoveGuest { pane: shared, person: ana },
            Command::Share { pane: shared },
            Command::Pane { pane: shared, input: resize },
        ] {
            assert_eq!(command.refusal(guest, &workspace), Some("Only the owner can do that"));
        }
        assert_eq!(prompt(other).refusal(guest, &workspace), Some("Not shared with you"));
        assert_eq!(Command::Leave { pane: shared }.refusal(guest, &workspace), None);
    }

    #[test]
    fn a_guest_taken_out_or_no_longer_writing_is_refused_at_once() {
        let Setup { mut workspace, shared, other, ana } = setup();
        let ben = workspace.add_person("Ben");
        workspace.add_guest(shared, ben).unwrap();
        workspace.add_guest(other, ana).unwrap();
        workspace.give_writing(shared, ana).unwrap();
        let guest = Grant::Guest(ana);
        let key = PaneInput::Key(KeyInput { code: KeyCode::Enter, modifiers: Modifiers::empty() });
        let typing = Command::Pane { pane: shared, input: key };
        assert!(prompt(shared).allowed_for(guest, &workspace));

        // Writing given to another, then taken back: Ana reads only.
        workspace.give_writing(shared, ben).unwrap();
        assert!(!prompt(shared).allowed_for(guest, &workspace));
        assert!(!typing.allowed_for(guest, &workspace));
        workspace.give_writing(shared, ana).unwrap();
        workspace.take_writing(shared, None).unwrap();
        assert!(!prompt(shared).allowed_for(guest, &workspace));

        // Taken out of one session, she keeps the other.
        workspace.remove_guest(shared, ana).unwrap();
        let watch = |pane| Command::WatchConversations { panes: vec![pane] };
        assert!(!watch(shared).allowed_for(guest, &workspace));
        assert!(!Command::AskToWrite { pane: shared }.allowed_for(guest, &workspace));
        assert!(watch(other).allowed_for(guest, &workspace));
        assert_eq!(prompt(shared).refusal(guest, &workspace), Some("Not shared with you"));
    }

    #[test]
    fn a_guest_reads_their_session_and_writes_only_as_its_writer() {
        let Setup { mut workspace, shared, other, ana } = setup();
        let guest = Grant::Guest(ana);
        let watch = |panes: Vec<PaneId>| Command::WatchConversations { panes };
        assert!(watch(vec![shared]).allowed_for(guest, &workspace));
        assert!(!watch(vec![shared, other]).allowed_for(guest, &workspace));
        assert!(Command::AskToWrite { pane: shared }.allowed_for(guest, &workspace));
        assert!(!Command::AskToWrite { pane: other }.allowed_for(guest, &workspace));
        let key = PaneInput::Key(KeyInput { code: KeyCode::Enter, modifiers: Modifiers::empty() });
        let typing = Command::Pane { pane: shared, input: key };
        assert!(!prompt(shared).allowed_for(guest, &workspace));
        assert!(!typing.allowed_for(guest, &workspace));

        workspace.give_writing(shared, ana).unwrap();
        assert!(prompt(shared).allowed_for(guest, &workspace));
        assert!(typing.allowed_for(guest, &workspace));
        assert!(!prompt(other).allowed_for(guest, &workspace));
        let resize = PaneInput::Resize(screen::GridSize::new(80, 24));
        assert!(!Command::Pane { pane: shared, input: resize }.allowed_for(guest, &workspace));
        // Nothing else of the owner's, whatever it names.
        for command in [
            Command::ClosePane { pane: shared },
            Command::FindFiles { roots: vec!["/tmp/app".into()], query: "env".into() },
            Command::WatchFolders { folders: vec!["/tmp/app".into()] },
            Command::WatchSessions { watch: true },
            Command::ReadAttachment { file: "1-1/a.txt".into() },
            Command::Share { pane: shared },
            Command::GiveWriting { pane: shared, person: ana },
        ] {
            assert!(!command.allowed_for(guest, &workspace), "{command:?}");
        }
    }

    #[test]
    fn a_guest_is_told_only_of_their_panes() {
        let Setup { shared, other, .. } = setup();
        let panes = HashSet::from([shared]);
        assert!(Event::Screen { pane: shared }.for_guest(&panes).is_some());
        assert!(Event::Screen { pane: other }.for_guest(&panes).is_none());
        let mut activity = Activity::default();
        activity.panes.insert(shared, crate::PaneActivity::default());
        activity.panes.insert(other, crate::PaneActivity::default());
        activity.branches.insert(model::ProjectId::new(), "main".into());
        let told = Event::Activity { activity: activity.into() }.for_guest(&panes);
        let Some(Event::Activity { activity }) = told else { panic!("{told:?}") };
        assert_eq!(activity.panes.keys().collect::<Vec<_>>(), [&shared]);
        assert!(activity.branches.is_empty());
        let model =
            Event::Model { workspace: std::sync::Arc::default(), view: std::sync::Arc::default() };
        assert!(model.for_guest(&panes).is_none());
        let floon_error =
            Event::Error { request: None, code: ErrorCode::CannotSave, message: "/home".into() };
        assert!(floon_error.for_guest(&panes).is_none());
        let answer = Event::Taken { request: RequestId(1) };
        assert!(answer.for_guest(&panes).is_some());
    }

    #[test]
    fn a_guest_hears_nothing_of_the_agents_of_other_panes() {
        let Setup { shared, other, .. } = setup();
        let panes = HashSet::from([shared]);
        let attention = |pane| Event::Attention { pane, attention: crate::Attention::NeedsYou };
        let conversation = |pane| Event::Conversation { pane, update: None };
        let earlier = |pane| Event::Earlier {
            request: RequestId(1),
            pane,
            session: "s".into(),
            entries: Vec::new(),
            earlier: false,
        };
        let events: [fn(PaneId) -> Event; 3] = [attention, conversation, earlier];
        for told in events {
            assert!(told(shared).for_guest(&panes).is_some());
            assert!(told(other).for_guest(&panes).is_none());
        }
    }

    #[test]
    fn what_reaches_an_agent_is_what_a_guest_reads_or_writes() {
        let Setup { shared, other, .. } = setup();
        assert_eq!(prompt(shared).reaches_agent(), [shared]);
        let typed = Command::Pane { pane: shared, input: PaneInput::Paste("ls".into()) };
        assert_eq!(typed.reaches_agent(), [shared]);
        let watched = Command::WatchConversations { panes: vec![shared, other] };
        assert_eq!(watched.reaches_agent(), [shared, other]);
        // Their own part in it reaches no agent: it passes while waiting.
        assert_eq!(Command::Leave { pane: shared }.reaches_agent(), []);
        assert_eq!(Command::AskToWrite { pane: shared }.reaches_agent(), []);
    }
}
