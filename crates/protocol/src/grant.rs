//! What a client in another process may do and is told: the owner's
//! devices everything a remote client may; a guest only the sessions
//! shared with them. Checked by the engine for every command and every
//! event, whatever the client asks.

use std::collections::HashSet;

use model::{PaneId, PersonId, Workspace};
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

    /// Whether only a guest sends it, about their own part.
    #[must_use]
    pub fn from_guests(&self) -> bool {
        matches!(self, Self::AskToWrite { .. } | Self::GiveBackWriting { .. } | Self::Leave { .. })
    }

    fn allowed_for_guest(&self, person: PersonId, workspace: &Workspace) -> bool {
        let sees = |pane: &PaneId| workspace.sees(person, *pane);
        let writes = |pane: &PaneId| workspace.writes(person, *pane);
        match self {
            Self::WatchConversations { panes } => panes.iter().all(sees),
            Self::ReadEarlier { pane, .. }
            | Self::ReadImage { pane, .. }
            | Self::AskToWrite { pane }
            | Self::GiveBackWriting { pane }
            | Self::Leave { pane } => sees(pane),
            Self::Prompt { pane, .. } | Self::Answer { pane, .. } | Self::Interrupt { pane } => {
                writes(pane)
            }
            // Typing, as at the owner's keyboard; the size and the
            // scrolling stay the owner's.
            Self::Pane {
                pane,
                input: PaneInput::Key(_) | PaneInput::Paste(_) | PaneInput::Mouse(_),
            } => writes(pane),
            _ => false,
        }
    }
}

impl Event {
    /// What a guest who sees `panes` is told of it, if anything: only
    /// what is about those panes, and the answers to their own requests,
    /// which were checked when asked.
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
                Some(Self::Activity { activity: std::sync::Arc::new(activity.only(panes)) })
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
        let shared = workspace.project(project).unwrap().tabs[0].panes[0].id;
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
}
