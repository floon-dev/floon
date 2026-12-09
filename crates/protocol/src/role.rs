//! What a client in another process may do, by the role of the person it
//! belongs to. floon keeps a role with every paired device; the engine
//! checks each command against it.

use serde::{Deserialize, Serialize};

use crate::Command;

/// A person's part in working with a floon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The person floon runs for: everything a client in another process
    /// may do.
    Owner,
    /// Works with the agents: reads, writes prompts, answers questions and
    /// stops turns; changes nothing else.
    Collaborator,
    /// Reads only.
    Watcher,
}

impl Role {
    /// Whether the person writes prompts to agents, and so brings files
    /// with them.
    #[must_use]
    pub fn writes_prompts(self) -> bool {
        !matches!(self, Self::Watcher)
    }
}

impl Command {
    /// Whether a client in another process, of a person with `role`, may
    /// send it.
    #[must_use]
    pub fn allowed_for(&self, role: Role) -> bool {
        if !self.allowed_remotely() {
            return false;
        }
        match role {
            Role::Owner => true,
            Role::Collaborator => {
                self.only_reads()
                    || matches!(
                        self,
                        Self::Prompt { .. } | Self::Answer { .. } | Self::Interrupt { .. }
                    )
            }
            Role::Watcher => self.only_reads(),
        }
    }

    /// Whether it changes nothing but the client's own view and what it
    /// is told.
    fn only_reads(&self) -> bool {
        matches!(
            self,
            Self::View(_)
                | Self::WatchFolders { .. }
                | Self::WatchConversations { .. }
                | Self::WatchSessions { .. }
                | Self::ReadEarlier { .. }
                | Self::ReadImage { .. }
                | Self::FindFiles { .. }
                | Self::ReadAttachment { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use model::PaneId;

    use super::*;

    #[test]
    fn roles_allow_what_they_say() {
        let pane = PaneId::new();
        let prompt = Command::Prompt { pane, text: "hi".into(), attachments: Vec::new() };
        let watch = Command::WatchConversations { panes: vec![pane] };
        let close = Command::ClosePane { pane };
        assert!(prompt.allowed_for(Role::Owner) && close.allowed_for(Role::Owner));
        assert!(prompt.allowed_for(Role::Collaborator) && !close.allowed_for(Role::Collaborator));
        assert!(watch.allowed_for(Role::Watcher) && !prompt.allowed_for(Role::Watcher));
        assert!(!Command::Shutdown.allowed_for(Role::Owner));
        for role in [Role::Owner, Role::Collaborator, Role::Watcher] {
            assert_eq!(role.writes_prompts(), prompt.allowed_for(role));
        }
    }
}
