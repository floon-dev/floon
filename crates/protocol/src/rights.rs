//! What a client may do. Every command needs one [`Right`]; a client has
//! some of them, and is whose it is: its [`Permit`]. The engine checks it
//! for every command, whatever the client asks.

use model::{PersonId, Target, Workspace};

use serde::{Deserialize, Serialize};

use crate::{Command, Event, Grant, Topic};

/// Something a client may do, or be told of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Right {
    /// Projects, tabs and splits: seeing, arranging and naming them.
    Workspace,
    /// Typing into terminals, their size and scrolling.
    Terminals,
    /// Agents: their conversations, prompts, answers, and saved sessions.
    Agents,
    /// Files and folders: listing, finding, creating, renaming, trashing.
    Files,
    /// What files and folders on the disk hold: whether one is text, the
    /// picture of a screenshot, whether a folder is there.
    Disk,
    /// Git, from the changes to pushing.
    Git,
    /// The screenshots taken lately.
    Screenshots,
    /// Sharing sessions, and the guests in them.
    Sharing,
    /// The projects' databases, and the tabs of their tables and consoles.
    Databases,
    /// Syncing agent sessions between the user's computers.
    Sync,
    /// The user's own devices: pairing, allowing, pausing and removing
    /// them.
    Devices,
    /// Joining others' sessions, and pairing with another computer.
    Visits,
    /// floon itself on this computer: stopping and updating it, and that
    /// the user is there.
    Host,
    /// Telling the engine what came through the relay: links of invites,
    /// and who asks to join.
    Relay,
}

impl Right {
    pub const ALL: [Self; 14] = [
        Self::Workspace,
        Self::Terminals,
        Self::Agents,
        Self::Files,
        Self::Disk,
        Self::Git,
        Self::Screenshots,
        Self::Sharing,
        Self::Databases,
        Self::Sync,
        Self::Devices,
        Self::Visits,
        Self::Host,
        Self::Relay,
    ];
}

/// A set of [`Right`]s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rights(u16);

impl Rights {
    /// What the owner's paired devices may.
    pub const DEVICE: Self = Self::of(&[
        Right::Workspace,
        Right::Terminals,
        Right::Agents,
        Right::Files,
        Right::Git,
        Right::Screenshots,
        Right::Sharing,
    ]);
    /// What a guest may at most, and only in the sessions shared with them.
    pub const GUEST: Self = Self::of(&[Right::Terminals, Right::Agents, Right::Sharing]);
    /// What floon's own interface may: everything.
    pub const INTERFACE: Self = Self::DEVICE.and(Self::of(&[
        Right::Disk,
        Right::Databases,
        Right::Sync,
        Right::Devices,
        Right::Visits,
        Right::Host,
        Right::Relay,
    ]));
    /// What the parts of floon may that serve devices and guests.
    pub const SERVICE: Self =
        Self::of(&[Right::Workspace, Right::Agents, Right::Sharing, Right::Relay]);

    /// Just these rights.
    #[must_use]
    pub const fn of(rights: &[Right]) -> Self {
        let mut bits = 0;
        let mut at = 0;
        while at < rights.len() {
            bits |= 1 << rights[at] as u16;
            at += 1;
        }
        Self(bits)
    }

    /// These rights and the `others`.
    #[must_use]
    pub const fn and(self, others: Self) -> Self {
        Self(self.0 | others.0)
    }

    /// Whether `right` is one of them.
    #[must_use]
    pub const fn has(self, right: Right) -> bool {
        self.0 & (1 << right as u16) != 0
    }
}

/// Whose a client is, and what it may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permit {
    pub grant: Grant,
    pub rights: Rights,
}

impl Permit {
    /// floon's own interface.
    pub const INTERFACE: Self = Self { grant: Grant::Owner, rights: Rights::INTERFACE };
    /// A part of floon that serves devices and guests.
    pub const SERVICE: Self = Self { grant: Grant::Owner, rights: Rights::SERVICE };

    /// A device: one of the owner's, or a guest's.
    #[must_use]
    pub const fn device(grant: Grant) -> Self {
        let rights = match grant {
            Grant::Owner => Rights::DEVICE,
            Grant::Guest(_) => Rights::GUEST,
        };
        Self { grant, rights }
    }

    /// The guest, for a guest's client.
    #[must_use]
    pub fn guest(self) -> Option<PersonId> {
        self.grant.guest()
    }

    /// Whether it has `right`.
    #[must_use]
    pub const fn has(self, right: Right) -> bool {
        self.rights.has(right)
    }

    /// The rights its client has, to tell it. A guest's hold in the
    /// sessions shared with them.
    #[must_use]
    pub fn rights(self) -> Vec<Right> {
        let of_guests = [Right::Terminals, Right::Agents, Right::Sharing];
        let has = |right: &Right| {
            self.has(*right) && (self.guest().is_none() || of_guests.contains(right))
        };
        Right::ALL.into_iter().filter(has).collect()
    }

    /// Whether its client may be told `event`. What of it a guest is told
    /// is for [`Event::for_guest`] to say.
    #[must_use]
    pub fn hears(self, event: &Event) -> bool {
        self.guest().is_some() || event.right().is_none_or(|right| self.has(right))
    }

    /// Whether its client may send `command`, as `workspace` stands.
    #[must_use]
    pub fn allows(self, command: &Command, workspace: &Workspace) -> bool {
        command.right().is_none_or(|right| self.has(right))
            && match self.grant {
                Grant::Owner => !command.from_guests(),
                Grant::Guest(person) => command.allowed_for_guest(person, workspace),
            }
    }

    /// What its client is told when it may not send `command`, as
    /// `workspace` stands; none when it may.
    #[must_use]
    pub fn refusal(self, command: &Command, workspace: &Workspace) -> Option<&'static str> {
        if self.allows(command, workspace) {
            return None;
        }
        Some(match self.grant {
            Grant::Owner => "Not allowed from another device",
            Grant::Guest(person) => match (command.written_to(), command.target()) {
                (Some(pane), _) if workspace.sees(person, pane) => "Ask to write first",
                (_, Some(Target::Pane(pane))) if workspace.sees(person, pane) => {
                    "Only the owner can do that"
                }
                _ => "Not shared with you",
            },
        })
    }
}

impl Event {
    /// The right a client of the owner's needs to be told; none for what
    /// everyone is.
    #[must_use]
    pub fn right(&self) -> Option<Right> {
        match self {
            Self::Screen { .. } => Some(Right::Terminals),
            Self::Conversation { .. } => Some(Right::Agents),
            Self::Folder { .. } | Self::FilesFound { .. } => Some(Right::Files),
            Self::GitStatus { .. } => Some(Right::Git),
            // Checked when it was asked for.
            Self::Answer { .. } => None,
            event => event.topic().and_then(Topic::right),
        }
    }
}

impl Command {
    /// The right it needs, if any. Every command is named, so that a new
    /// one is given its right with it.
    #[must_use]
    pub fn right(&self) -> Option<Right> {
        Some(match self {
            // Of the events asked for, a client is told those it has the
            // right to.
            Self::Subscribe { .. } => return None,
            Self::CreateProject { .. }
            | Self::RemoveProject { .. }
            | Self::SetProjectColor { .. }
            | Self::SetProjectHideable { .. }
            | Self::SetProjectPreview { .. }
            | Self::AllowPreviewOrigin { .. }
            | Self::SetProjectRoot { .. }
            | Self::MoveProject { .. }
            | Self::CreateTab { .. }
            | Self::CloseTab { .. }
            | Self::MoveTab { .. }
            | Self::SplitPane { .. }
            | Self::ClosePane { .. }
            | Self::ResizeSplit { .. }
            | Self::Rename { .. }
            | Self::View(_) => Right::Workspace,
            Self::Pane { .. } | Self::WatchScreens { .. } => Right::Terminals,
            Self::WatchConversations { .. }
            | Self::SetNotifications { .. }
            | Self::ReadEarlier { .. }
            | Self::ReadImage { .. }
            | Self::ReadAttachment { .. }
            | Self::Prompt { .. }
            | Self::Answer { .. }
            | Self::Interrupt { .. } => Right::Agents,
            Self::WatchFolders { .. } | Self::File(_) | Self::FindFiles { .. } => Right::Files,
            Self::Disk(_) => Right::Disk,
            Self::Git(_) => Right::Git,
            Self::DismissScreenshot { .. } | Self::ClearScreenshots => Right::Screenshots,
            Self::Share { .. }
            | Self::CancelInvite { .. }
            | Self::Allow { .. }
            | Self::Deny { .. }
            | Self::GiveWriting { .. }
            | Self::TakeWriting { .. }
            | Self::RemoveGuest { .. }
            | Self::StopSharing { .. }
            | Self::ShareWebApp { .. }
            | Self::AskToWrite { .. }
            | Self::GiveBackWriting { .. }
            | Self::Leave { .. } => Right::Sharing,
            Self::Database(_) | Self::OpenSheet { .. } => Right::Databases,
            Self::SetProjectSync { .. }
            | Self::SetSync { .. }
            | Self::SyncNow { .. }
            | Self::ListSynced
            | Self::ContinueSynced { .. } => Right::Sync,
            Self::Device(_) => Right::Devices,
            Self::Visit(_) => Right::Visits,
            Self::Shutdown | Self::Update(_) | Self::WindowUse { .. } => Right::Host,
            Self::InviteLink { .. } | Self::AskToJoin { .. } => Right::Relay,
        })
    }
}
