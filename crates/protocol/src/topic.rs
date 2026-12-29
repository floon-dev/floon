//! What a client may subscribe to: the events floon tells without being
//! asked for something in particular.

use serde::{Deserialize, Serialize};

use crate::{Event, Right};

macro_rules! topics {
    ($($(#[$doc:meta])* $topic:ident = $name:literal: $right:expr,)*) => {
        /// An event a client subscribes to, by its method's name.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
        #[repr(u8)]
        pub enum Topic {
            $($(#[$doc])* #[serde(rename = $name)] $topic,)*
        }

        impl Topic {
            /// All of them, in the order a client that subscribes is told
            /// how things are.
            pub const ALL: &'static [Self] = &[$(Self::$topic,)*];

            /// The method of its event.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $(Self::$topic => $name,)* }
            }

            /// The right a client of the owner's needs to be told; none
            /// for what everyone is.
            #[must_use]
            pub const fn right(self) -> Option<Right> {
                match self { $(Self::$topic => $right,)* }
            }
        }
    };
}

topics! {
    /// The workspace and the client's view of it.
    Workspace = "workspace.changed": Some(Right::WorkspaceRead),
    /// What runs in the panes.
    Activity = "workspace.activity": Some(Right::WorkspaceRead),
    /// Each pane's status and label, worked out.
    Overview = "workspace.overview": Some(Right::WorkspaceRead),
    /// The terminals the user looks at.
    Focus = "workspace.focus": Some(Right::WorkspaceRead),
    /// An agent asks for the user.
    Attention = "agent.attention": Some(Right::AgentsRead),
    /// The saved agent sessions: a long list, sent whenever an agent works.
    Sessions = "agent.sessions": Some(Right::AgentsRead),
    /// Which repository runs which git operation.
    GitBusy = "git.busy": Some(Right::GitRead),
    /// Open invites, what waits for the owner, and who is connected.
    Sharing = "sharing.changed": Some(Right::Sharing),
    /// The owner answered who asked to join.
    Joined = "sharing.joined": Some(Right::Sharing),
    /// To a guest: the sessions shared with them. Told to every guest,
    /// subscribed or not.
    Shared = "sharing.shared": Some(Right::Sharing),
    /// To a guest: they are no longer in a session. Told to every guest,
    /// subscribed or not.
    Unshared = "sharing.unshared": Some(Right::Sharing),
    /// What syncs, and the versions to continue.
    Sync = "sync.changed": Some(Right::Sync),
    /// The user's devices.
    Devices = "device.changed": Some(Right::Devices),
    /// Others' floons the user joined.
    Visits = "visit.changed": Some(Right::Visits),
    /// How looking for a new version goes.
    Updates = "update.changed": Some(Right::Host),
    /// The user's plugins.
    Plugins = "plugin.changed": Some(Right::Plugins),
    /// A plugin tells the user something.
    PluginNotice = "plugin.notice": Some(Right::Plugins),
    /// The changes to a table not submitted yet.
    TableEdits = "database.edits": Some(Right::Databases),
    /// The screenshots taken lately.
    Screenshots = "screenshot.changed": Some(Right::Screenshots),
    /// Something floon did on its own failed.
    Failed = "floon.failed": None,
    /// Something went wrong as floon started.
    Problem = "floon.problem": Some(Right::Host),
}

/// A set of [`Topic`]s.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Topics(u32);

impl Topics {
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self::of(Topic::ALL);
    /// What floon's own interface shows: it works out an overview itself,
    /// and where the focus is, it is the one to say.
    pub const INTERFACE: Self = Self::ALL
        .without(Topic::Overview)
        .without(Topic::Focus)
        .without(Topic::Shared)
        .without(Topic::Unshared);

    /// What every guest is told, subscribed or not: what is shared with
    /// them, and that it no longer is, which may be so before they ask.
    pub const GUEST: Self = Self::of(&[Topic::Shared, Topic::Unshared]);

    /// Just these.
    #[must_use]
    pub const fn of(topics: &[Topic]) -> Self {
        let mut bits = 0;
        let mut at = 0;
        while at < topics.len() {
            bits |= 1 << topics[at] as u32;
            at += 1;
        }
        Self(bits)
    }

    /// These without `topic`.
    #[must_use]
    pub const fn without(self, topic: Topic) -> Self {
        Self(self.0 & !(1 << topic as u32))
    }

    /// These and `others`.
    #[must_use]
    pub const fn and(self, others: Self) -> Self {
        Self(self.0 | others.0)
    }

    #[must_use]
    pub const fn has(self, topic: Topic) -> bool {
        self.0 & (1 << topic as u32) != 0
    }

    pub fn iter(self) -> impl Iterator<Item = Topic> {
        Topic::ALL.iter().copied().filter(move |topic| self.has(*topic))
    }
}

impl Event {
    /// What a client subscribes to for being told it; none for what comes
    /// as it asked for more than that, such as a folder it watches.
    #[must_use]
    pub fn topic(&self) -> Option<Topic> {
        Some(match self {
            Self::Model { .. } => Topic::Workspace,
            Self::Activity { .. } => Topic::Activity,
            Self::Overview { .. } => Topic::Overview,
            Self::Focus { .. } => Topic::Focus,
            Self::Attention { .. } => Topic::Attention,
            Self::Sessions { .. } => Topic::Sessions,
            Self::GitBusy { .. } => Topic::GitBusy,
            Self::Sharing { .. } => Topic::Sharing,
            Self::Joined { .. } => Topic::Joined,
            Self::Shared { .. } => Topic::Shared,
            Self::Unshared { .. } => Topic::Unshared,
            Self::Sync { .. } => Topic::Sync,
            Self::Devices { .. } => Topic::Devices,
            Self::Visits { .. } => Topic::Visits,
            Self::Updates { .. } => Topic::Updates,
            Self::Plugins { .. } => Topic::Plugins,
            Self::PluginNotice { .. } => Topic::PluginNotice,
            Self::TableEdits { .. } => Topic::TableEdits,
            Self::Screenshots { .. } => Topic::Screenshots,
            Self::Failed { .. } => Topic::Failed,
            Self::Problem { .. } => Topic::Problem,
            Self::Answer { .. }
            | Self::Screen { .. }
            | Self::Folder { .. }
            | Self::GitStatus { .. }
            | Self::FilesFound { .. }
            | Self::Conversation { .. }
            | Self::PluginView { .. }
            | Self::ShutdownComplete => return None,
        })
    }
}
