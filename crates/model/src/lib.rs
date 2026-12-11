//! The domain model.
//!
//! A [`Workspace`] contains projects; a project contains tabs; a tab arranges
//! its panes in a [`Layout`] tree. It is the document every user interface
//! shares. How one interface looks at it (focus, active tabs, folded
//! projects and folders, panels) is its own [`View`].
//!
//! Everything here is plain, serializable data with the operations that keep
//! it consistent. Running processes are not part of the model: the engine
//! starts one terminal per pane.

mod agent;
mod ids;
mod layout;
mod preview;
mod view;
mod workspace;

pub use agent::{AgentKind, SessionRef};
pub use ids::{PaneId, ProjectId, TabId};
pub use layout::{Axis, Branch, Layout, Split, SplitPath};
pub use preview::{Address, AddressError, Origin, Preview};
pub use view::{Panel, PanelKind, Side, Tool, View};
pub use workspace::{Error, Pane, Project, ProjectColor, Result, Tab, Target, Workspace};
