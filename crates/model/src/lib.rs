//! The domain model.
//!
//! A [`Workspace`] contains projects; a project contains tabs; a tab arranges
//! its panes in a [`Layout`] tree. It is the document every user interface
//! shares. How one interface looks at it (focus, active tabs, folded
//! projects and folders, panels) is its own [`View`].
//!
//! A pane may be shared with people ([`Share`]), who see that pane and no
//! other.
//!
//! Everything here is plain, serializable data with the operations that keep
//! it consistent. Running processes are not part of the model: the engine
//! starts one terminal per pane.

mod agent;
mod ids;
mod layout;
mod panels;
#[cfg(test)]
mod panels_tests;
mod plugin;
mod preview;
mod sharing;
mod sync;
mod view;
mod workspace;

pub use agent::{AgentKind, SessionRef};
pub use ids::{PaneId, PersonId, ProjectId, TabId};
pub use layout::{Axis, Branch, Layout, Split, SplitPath};
pub use panels::{Area, AreaHeight, Arrangement, Panel, PanelPlace, SidebarSide, Sidebars};
pub use plugin::{PluginId, PluginPage, PluginView};
pub use preview::{Address, AddressError, Origin, Preview};
pub use sharing::{NAME_CHARS, Person, Share};
pub use sync::SyncMode;
pub use view::{PluginUse, Side, View};
pub use workspace::{
    Body, Error, Pane, Project, ProjectColor, Result, Sheet, Tab, TabKind, Target, Workspace,
};
