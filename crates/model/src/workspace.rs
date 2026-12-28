//! Workspace, projects, tabs and panes with their consistency rules.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    Axis, Branch, Layout, Origin, PaneId, Person, PersonId, PluginPage, PluginView, Preview,
    ProjectId, SessionRef, Share, Split, SyncMode, TabId,
};

/// Whether `mode` is off: left out when saved.
#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes a reference")]
fn is_off(mode: &SyncMode) -> bool {
    !mode.is_on()
}

/// Errors of model operations.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("project {0} does not exist")]
    ProjectNotFound(ProjectId),
    #[error("tab {0} does not exist")]
    TabNotFound(TabId),
    #[error("pane {0} does not exist")]
    PaneNotFound(PaneId),
    #[error("there is no split at the given position")]
    SplitNotFound,
    #[error("project {0} has no web app")]
    NoPreview(ProjectId),
    #[error("person {0} does not exist")]
    PersonNotFound(PersonId),
    #[error("{0} is not in this session")]
    NotAGuest(PersonId),
    #[error(
        "{0} controls the computer or holds its data: allow it in floon, in the project's settings"
    )]
    AllowedInFloonOnly(Origin),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Something that can be renamed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Project(ProjectId),
    Tab(TabId),
    Pane(PaneId),
}

/// Accent colors for projects, in order around the color wheel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectColor {
    Red,
    Orange,
    Amber,
    Yellow,
    Lime,
    Green,
    Emerald,
    Teal,
    Cyan,
    Sky,
    Blue,
    Indigo,
    Violet,
    Purple,
    Fuchsia,
    Pink,
}

impl ProjectColor {
    pub const ALL: [Self; 16] = [
        Self::Red,
        Self::Orange,
        Self::Amber,
        Self::Yellow,
        Self::Lime,
        Self::Green,
        Self::Emerald,
        Self::Teal,
        Self::Cyan,
        Self::Sky,
        Self::Blue,
        Self::Indigo,
        Self::Violet,
        Self::Purple,
        Self::Fuchsia,
        Self::Pink,
    ];

    /// Colors given to new projects in turn: far apart, so neighbours differ.
    const DEFAULTS: [Self; 8] = [
        Self::Blue,
        Self::Orange,
        Self::Emerald,
        Self::Pink,
        Self::Cyan,
        Self::Yellow,
        Self::Violet,
        Self::Red,
    ];

    /// A deterministic default color, so new projects are distinguishable.
    #[must_use]
    pub fn nth(index: usize) -> Self {
        Self::DEFAULTS[index % Self::DEFAULTS.len()]
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Red => "Red",
            Self::Orange => "Orange",
            Self::Amber => "Amber",
            Self::Yellow => "Yellow",
            Self::Lime => "Lime",
            Self::Green => "Green",
            Self::Emerald => "Emerald",
            Self::Teal => "Teal",
            Self::Cyan => "Cyan",
            Self::Sky => "Sky",
            Self::Blue => "Blue",
            Self::Indigo => "Indigo",
            Self::Violet => "Violet",
            Self::Purple => "Purple",
            Self::Fuchsia => "Fuchsia",
            Self::Pink => "Pink",
        }
    }
}

/// One terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Pane {
    pub id: PaneId,
    /// Name given by the user; otherwise the UI shows the running program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Working directory to start in (kept up to date while running).
    pub cwd: PathBuf,
    /// The agent session that runs in the pane, where known: continued in
    /// it when floon starts again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionRef>,
    /// Who else works in it, if anyone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<Share>,
    /// Whether what runs in it wants all the room there is: the sidebars
    /// are folded while its tab shows, unless the user opens them there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wide: bool,
    /// Whether it is there for one program alone, which took the place of
    /// its shell: it closes with the program, and is gone when floon starts
    /// again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fleeting: bool,
}

/// A database's table, or its console, shown in a tab in place of
/// terminals. Databases are reached on this computer only: such tabs are
/// never sent to devices or guests.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Sheet {
    /// The database, by the id floon lists it with.
    pub connection: String,
    /// The database's name when the tab opened, to name a console's tab
    /// until the databases are listed.
    pub database: String,
    /// The table shown; none for the database's console.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
}

impl Sheet {
    /// What its tab is called: the table, else the database.
    #[must_use]
    pub fn label(&self) -> &str {
        self.table.as_deref().unwrap_or(&self.database)
    }

    /// Whether it shows the same as `other`: the same table, or the same
    /// database's console.
    #[must_use]
    pub fn same(&self, other: &Self) -> bool {
        self.connection == other.connection && self.table == other.table
    }
}

/// What a tab shows: its terminals, a database's table or console, or a
/// plugin's page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum Body {
    Terminals { layout: Layout, panes: Vec<Pane> },
    Sheet { sheet: Sheet },
    Page { page: PluginPage },
}

/// What a tab shows, by kind: not every client sees each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TabKind {
    Terminals,
    Sheet,
    Page,
}

/// A group of panes arranged in a layout, or what else a tab shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Tab {
    pub id: TabId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(flatten)]
    pub body: Body,
}

impl Tab {
    fn new(cwd: PathBuf) -> Self {
        let pane = Pane {
            id: PaneId::new(),
            name: None,
            cwd,
            session: None,
            share: None,
            wide: false,
            fleeting: false,
        };
        let body = Body::Terminals { layout: Layout::Pane(pane.id), panes: vec![pane] };
        Self { id: TabId::new(), name: None, body }
    }

    #[must_use]
    pub fn kind(&self) -> TabKind {
        match &self.body {
            Body::Terminals { .. } => TabKind::Terminals,
            Body::Sheet { .. } => TabKind::Sheet,
            Body::Page { .. } => TabKind::Page,
        }
    }

    /// Its terminals; none in a tab that shows something else.
    #[must_use]
    pub fn panes(&self) -> &[Pane] {
        match &self.body {
            Body::Terminals { panes, .. } => panes,
            Body::Sheet { .. } | Body::Page { .. } => &[],
        }
    }

    /// How its terminals are laid out; other tabs have none.
    #[must_use]
    pub fn layout(&self) -> Option<&Layout> {
        match &self.body {
            Body::Terminals { layout, .. } => Some(layout),
            Body::Sheet { .. } | Body::Page { .. } => None,
        }
    }

    /// The table or console it shows, if it is a sheet's tab.
    #[must_use]
    pub fn sheet(&self) -> Option<&Sheet> {
        match &self.body {
            Body::Sheet { sheet } => Some(sheet),
            Body::Terminals { .. } | Body::Page { .. } => None,
        }
    }

    /// The plugin's page it shows, if it is one's tab.
    #[must_use]
    pub fn page(&self) -> Option<&PluginPage> {
        match &self.body {
            Body::Page { page } => Some(page),
            Body::Terminals { .. } | Body::Sheet { .. } => None,
        }
    }

    #[must_use]
    pub fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.panes().iter().find(|pane| pane.id == id)
    }

    /// The pane laid out first; every tab of terminals has one.
    #[must_use]
    pub fn first_pane(&self) -> Option<PaneId> {
        self.layout().map(Layout::first_pane)
    }

    /// Whether something in it wants all the room there is.
    #[must_use]
    pub fn is_wide(&self) -> bool {
        self.panes().iter().any(|pane| pane.wide)
    }

    fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        match &mut self.body {
            Body::Terminals { panes, .. } => panes.iter_mut().find(|pane| pane.id == id),
            Body::Sheet { .. } | Body::Page { .. } => None,
        }
    }

    fn contains_pane(&self, id: PaneId) -> bool {
        self.layout().is_some_and(|layout| layout.contains(id))
    }
}

/// A project: a named directory with its tabs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub root: PathBuf,
    pub color: ProjectColor,
    pub tabs: Vec<Tab>,
    /// Whether the one shortcut that hides projects hides this one; see
    /// [`View::hides`](crate::View::hides).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hideable: bool,
    /// Its web app, for devices to open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<Preview>,
    /// How its agent sessions sync, unless one is set on its own.
    #[serde(default, skip_serializing_if = "is_off")]
    pub sync: SyncMode,
}

impl Project {
    #[must_use]
    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    /// The tab's number, as shown: the first is 1.
    #[must_use]
    pub fn tab_number(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id).map(|index| index + 1)
    }
}

/// The projects with their tabs and panes: the document the user arranged,
/// persisted between runs and the same for every user interface. How each
/// interface looks at it (focus, active tabs, panels) is its [`View`].
///
/// [`View`]: crate::View
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Workspace {
    pub projects: Vec<Project>,
    /// The people sessions were shared with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<Person>,
}

impl Workspace {
    // ---- queries -------------------------------------------------------

    #[must_use]
    pub fn project(&self, id: ProjectId) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    /// Project and tab containing a tab id.
    #[must_use]
    pub fn find_tab(&self, id: TabId) -> Option<(&Project, &Tab)> {
        self.projects.iter().find_map(|p| p.tab(id).map(|t| (p, t)))
    }

    /// Project, tab and pane for a pane id.
    #[must_use]
    pub fn find_pane(&self, id: PaneId) -> Option<(&Project, &Tab, &Pane)> {
        self.projects
            .iter()
            .flat_map(|p| p.tabs.iter().map(move |t| (p, t)))
            .find_map(|(p, t)| t.pane(id).map(|pane| (p, t, pane)))
    }

    /// Whether the project, tab or pane exists.
    #[must_use]
    pub fn contains(&self, target: Target) -> bool {
        match target {
            Target::Project(id) => self.project(id).is_some(),
            Target::Tab(id) => self.find_tab(id).is_some(),
            Target::Pane(id) => self.find_pane(id).is_some(),
        }
    }

    /// All panes of all projects.
    pub fn panes(&self) -> impl Iterator<Item = &Pane> {
        self.projects.iter().flat_map(|p| &p.tabs).flat_map(Tab::panes)
    }

    // ---- projects ------------------------------------------------------

    /// Adds a project with one tab and returns its id.
    pub fn add_project(&mut self, name: Option<String>, root: PathBuf) -> ProjectId {
        let name = name.unwrap_or_else(|| default_project_name(&root));
        let tab = Tab::new(root.clone());
        let project = Project {
            id: ProjectId::new(),
            name,
            color: ProjectColor::nth(self.projects.len()),
            root,
            tabs: vec![tab],
            hideable: false,
            preview: None,
            sync: SyncMode::Off,
        };
        let id = project.id;
        self.projects.push(project);
        id
    }

    pub fn remove_project(&mut self, id: ProjectId) -> Result<()> {
        let index = self.project_index(id)?;
        self.projects.remove(index);
        Ok(())
    }

    pub fn set_project_color(&mut self, id: ProjectId, color: ProjectColor) -> Result<()> {
        self.project_mut(id)?.color = color;
        Ok(())
    }

    /// Marks the project to be hidden, or not, by the shortcut that hides
    /// projects.
    pub fn set_project_hideable(&mut self, id: ProjectId, hideable: bool) -> Result<()> {
        self.project_mut(id)?.hideable = hideable;
        Ok(())
    }

    /// Makes the project's agent sessions sync, or not, unless one is set
    /// on its own.
    pub fn set_project_sync(&mut self, id: ProjectId, sync: SyncMode) -> Result<()> {
        self.project_mut(id)?.sync = sync;
        Ok(())
    }

    /// Sets the project's web app, for devices to open; `None` forgets it.
    pub fn set_project_preview(&mut self, id: ProjectId, preview: Option<Preview>) -> Result<()> {
        self.project_mut(id)?.preview = preview;
        Ok(())
    }

    /// Lets the pages of the project's web app reach `origin` too, as
    /// asked from a device: not a server that controls the computer,
    /// which only [`Self::set_project_preview`] allows.
    pub fn allow_preview_origin(&mut self, id: ProjectId, origin: Origin) -> Result<()> {
        if origin.controls_the_computer() {
            return Err(Error::AllowedInFloonOnly(origin));
        }
        let preview = self.project_mut(id)?.preview.as_mut().ok_or(Error::NoPreview(id))?;
        preview.allow(origin);
        Ok(())
    }

    /// Moves the project to the folder `root`, e.g. after the folder was
    /// renamed. New tabs start there; open terminals stay where they are.
    pub fn set_project_root(&mut self, id: ProjectId, root: PathBuf) -> Result<()> {
        self.project_mut(id)?.root = root;
        Ok(())
    }

    // ---- tabs ----------------------------------------------------------

    /// Adds a tab with one pane in `cwd`, or in the project root.
    pub fn add_tab(&mut self, project: ProjectId, cwd: Option<PathBuf>) -> Result<TabId> {
        let project = self.project_mut(project)?;
        let tab = Tab::new(cwd.unwrap_or_else(|| project.root.clone()));
        let id = tab.id;
        project.tabs.push(tab);
        Ok(id)
    }

    /// Adds a tab that shows `sheet`, last.
    pub fn add_sheet(&mut self, project: ProjectId, sheet: Sheet) -> Result<TabId> {
        self.add_body(project, Body::Sheet { sheet })
    }

    /// Adds a tab that shows a plugin's `page`, last.
    pub fn add_page(&mut self, project: ProjectId, page: PluginPage) -> Result<TabId> {
        self.add_body(project, Body::Page { page })
    }

    fn add_body(&mut self, project: ProjectId, body: Body) -> Result<TabId> {
        let project = self.project_mut(project)?;
        let tab = Tab { id: TabId::new(), name: None, body };
        let id = tab.id;
        project.tabs.push(tab);
        Ok(id)
    }

    /// The tab of `project` that shows the same as `sheet`, if one does.
    #[must_use]
    pub fn sheet_tab(&self, project: ProjectId, sheet: &Sheet) -> Option<TabId> {
        let project = self.project(project)?;
        project.tabs.iter().find(|tab| tab.sheet().is_some_and(|s| s.same(sheet))).map(|tab| tab.id)
    }

    /// The tab of `project` that shows the plugin's page `view`, if one does.
    #[must_use]
    pub fn page_tab(&self, project: ProjectId, view: &PluginView) -> Option<TabId> {
        let mut tabs = self.project(project)?.tabs.iter();
        tabs.find(|tab| tab.page().is_some_and(|page| page.view == *view)).map(|tab| tab.id)
    }

    /// Whether a client that `sees` tabs of some kinds sees all there are.
    #[must_use]
    pub fn is_seen_whole(&self, sees: impl Fn(TabKind) -> bool) -> bool {
        self.projects.iter().flat_map(|project| &project.tabs).all(|tab| sees(tab.kind()))
    }

    /// The workspace with the tabs alone that a client `sees`.
    #[must_use]
    pub fn as_seen(&self, sees: impl Fn(TabKind) -> bool) -> Self {
        let mut workspace = self.clone();
        for project in &mut workspace.projects {
            project.tabs.retain(|tab| sees(tab.kind()));
        }
        workspace
    }

    /// Where `index` among the tabs of `tab`'s project that a client
    /// `sees`, counted without `tab`, is among all of them.
    #[must_use]
    pub fn index_among_all(
        &self,
        tab: TabId,
        index: usize,
        sees: impl Fn(TabKind) -> bool,
    ) -> usize {
        let Some((project, _)) = self.find_tab(tab) else { return index };
        let others: Vec<&Tab> = project.tabs.iter().filter(|other| other.id != tab).collect();
        others
            .iter()
            .enumerate()
            .filter(|(_, other)| sees(other.kind()))
            .nth(index)
            .map_or(others.len(), |(at, _)| at)
    }

    /// Moves a tab to `index` among its project's tabs, counted without
    /// it; past the end, it goes last.
    pub fn move_tab(&mut self, id: TabId, index: usize) -> Result<()> {
        let project = self.project_of_tab_mut(id)?;
        let from =
            project.tabs.iter().position(|tab| tab.id == id).ok_or(Error::TabNotFound(id))?;
        let tab = project.tabs.remove(from);
        let index = index.min(project.tabs.len());
        project.tabs.insert(index, tab);
        Ok(())
    }

    /// Moves a project to `index` among the projects, counted without it;
    /// past the end, it goes last.
    pub fn move_project(&mut self, id: ProjectId, index: usize) -> Result<()> {
        let from = self
            .projects
            .iter()
            .position(|project| project.id == id)
            .ok_or(Error::ProjectNotFound(id))?;
        let project = self.projects.remove(from);
        let index = index.min(self.projects.len());
        self.projects.insert(index, project);
        Ok(())
    }

    pub fn remove_tab(&mut self, id: TabId) -> Result<()> {
        let project = self.project_of_tab_mut(id)?;
        let index =
            project.tabs.iter().position(|tab| tab.id == id).ok_or(Error::TabNotFound(id))?;
        project.tabs.remove(index);
        Ok(())
    }

    // ---- panes ---------------------------------------------------------

    /// Splits a pane; the new pane starts in the same directory.
    pub fn split_pane(&mut self, id: PaneId, axis: Axis) -> Result<PaneId> {
        let tab = self.tab_of_pane_mut(id)?;
        let cwd = tab.pane(id).map(|pane| pane.cwd.clone()).ok_or(Error::PaneNotFound(id))?;
        let new = Pane {
            id: PaneId::new(),
            name: None,
            cwd,
            session: None,
            share: None,
            wide: false,
            fleeting: false,
        };
        let new_id = new.id;
        if let Body::Terminals { layout, panes } = &mut tab.body {
            layout.split(id, axis, new.id);
            panes.push(new);
        }
        Ok(new_id)
    }

    /// Removes a pane. A tab without panes is removed as well.
    pub fn remove_pane(&mut self, id: PaneId) -> Result<()> {
        let tab = self.tab_of_pane_mut(id)?;
        let tab_id = tab.id;
        let Body::Terminals { layout, panes } = &mut tab.body else {
            return Err(Error::PaneNotFound(id));
        };
        let Some(rest) = layout.clone().without(id) else {
            return self.remove_tab(tab_id);
        };
        *layout = rest;
        panes.retain(|pane| pane.id != id);
        Ok(())
    }

    /// Whether `pane` is the only one of its tab, so closing it closes the
    /// tab.
    #[must_use]
    pub fn is_last_pane(&self, pane: PaneId) -> bool {
        self.find_pane(pane).is_some_and(|(_, tab, _)| tab.panes().len() == 1)
    }

    /// Gives what runs in a pane all the room there is.
    pub fn widen_pane(&mut self, id: PaneId) -> Result<()> {
        self.tab_of_pane_mut(id)?.pane_mut(id).ok_or(Error::PaneNotFound(id))?.wide = true;
        Ok(())
    }

    /// Notes that a pane is there for one program alone.
    pub fn make_fleeting(&mut self, id: PaneId) -> Result<()> {
        self.tab_of_pane_mut(id)?.pane_mut(id).ok_or(Error::PaneNotFound(id))?.fleeting = true;
        Ok(())
    }

    /// Removes the panes that were there for one program alone, as floon
    /// starts: it does not run any more, and only an empty shell with its
    /// name would be left.
    pub fn remove_fleeting(&mut self) {
        let gone: Vec<_> = self.panes().filter(|pane| pane.fleeting).map(|pane| pane.id).collect();
        for pane in gone {
            let _ = self.remove_pane(pane);
        }
    }

    /// Gives no pane more room than others, as floon starts: what wanted it
    /// does not run any more.
    pub fn narrow_panes(&mut self) {
        for tab in self.projects.iter_mut().flat_map(|project| &mut project.tabs) {
            if let Body::Terminals { panes, .. } = &mut tab.body {
                for pane in panes {
                    pane.wide = false;
                }
            }
        }
    }

    /// Updates the directory a pane is in; returns whether it changed.
    pub fn set_pane_cwd(&mut self, id: PaneId, cwd: &Path) -> Result<bool> {
        let pane = self.tab_of_pane_mut(id)?.pane_mut(id).ok_or(Error::PaneNotFound(id))?;
        if pane.cwd == cwd {
            return Ok(false);
        }
        cwd.clone_into(&mut pane.cwd);
        Ok(true)
    }

    /// Notes the agent session that runs in a pane, or that none does;
    /// returns whether it changed.
    pub fn set_pane_session(&mut self, id: PaneId, session: Option<SessionRef>) -> Result<bool> {
        let pane = self.tab_of_pane_mut(id)?.pane_mut(id).ok_or(Error::PaneNotFound(id))?;
        if pane.session == session {
            return Ok(false);
        }
        pane.session = session;
        Ok(true)
    }

    /// Sets the share of the split's first part; a share that is not a
    /// number is ignored.
    pub fn resize_split(&mut self, tab: TabId, path: &[Branch], ratio: f32) -> Result<()> {
        let Body::Terminals { layout, .. } = &mut self.tab_mut(tab)?.body else {
            return Err(Error::SplitNotFound);
        };
        let split = layout.split_at_mut(path).ok_or(Error::SplitNotFound)?;
        if let Some(ratio) = Split::valid_ratio(ratio) {
            split.ratio = ratio;
        }
        Ok(())
    }

    /// Restores the consistency rules in a workspace read from a file,
    /// which may have been edited or written by a faulty version: each tab
    /// shows exactly its panes, every pane is in one tab only, and tabs
    /// without panes are dropped.
    pub fn repair(&mut self) {
        let mut seen = std::collections::HashSet::new();
        for project in &mut self.projects {
            project.tabs.retain_mut(|tab| {
                let Body::Terminals { layout, panes } = &mut tab.body else { return true };
                // A pane listed twice, here or in an earlier tab, stays in
                // the first place only.
                panes.retain(|pane| seen.insert(pane.id));
                let listed: Vec<PaneId> = panes.iter().map(|pane| pane.id).collect();
                let Some(repaired) = layout.clone().repaired(&|id| listed.contains(&id)) else {
                    return false;
                };
                let shown = repaired.panes();
                panes.retain(|pane| shown.contains(&pane.id));
                *layout = repaired;
                true
            });
        }
    }

    // ---- shared --------------------------------------------------------

    /// Sets or (with an empty or blank name) clears a user-given name.
    /// Projects always keep a name.
    pub fn rename(&mut self, target: Target, name: &str) -> Result<()> {
        let name = name.trim();
        let custom = (!name.is_empty()).then(|| name.to_owned());
        match target {
            Target::Project(id) => {
                if let Some(name) = custom {
                    self.project_mut(id)?.name = name;
                }
            }
            Target::Tab(id) => self.tab_mut(id)?.name = custom,
            Target::Pane(id) => {
                self.tab_of_pane_mut(id)?.pane_mut(id).ok_or(Error::PaneNotFound(id))?.name =
                    custom;
            }
        }
        Ok(())
    }

    // ---- lookup helpers ------------------------------------------------

    fn project_index(&self, id: ProjectId) -> Result<usize> {
        self.projects.iter().position(|p| p.id == id).ok_or(Error::ProjectNotFound(id))
    }

    fn project_mut(&mut self, id: ProjectId) -> Result<&mut Project> {
        self.projects.iter_mut().find(|p| p.id == id).ok_or(Error::ProjectNotFound(id))
    }

    fn project_of_tab_mut(&mut self, id: TabId) -> Result<&mut Project> {
        self.projects.iter_mut().find(|p| p.tab(id).is_some()).ok_or(Error::TabNotFound(id))
    }

    fn tab_mut(&mut self, id: TabId) -> Result<&mut Tab> {
        self.projects
            .iter_mut()
            .flat_map(|p| &mut p.tabs)
            .find(|t| t.id == id)
            .ok_or(Error::TabNotFound(id))
    }

    pub(crate) fn pane_mut(&mut self, id: PaneId) -> Result<&mut Pane> {
        self.tab_of_pane_mut(id)?.pane_mut(id).ok_or(Error::PaneNotFound(id))
    }

    fn tab_of_pane_mut(&mut self, id: PaneId) -> Result<&mut Tab> {
        self.projects
            .iter_mut()
            .flat_map(|p| &mut p.tabs)
            .find(|t| t.contains_pane(id))
            .ok_or(Error::PaneNotFound(id))
    }
}

fn default_project_name(root: &Path) -> String {
    root.file_name()
        .map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AgentKind;
    use crate::PluginId;

    fn workspace() -> (Workspace, ProjectId) {
        let mut ws = Workspace::default();
        let project = ws.add_project(None, PathBuf::from("/tmp/demo"));
        (ws, project)
    }

    #[test]
    fn a_device_allows_a_web_apps_server_but_not_one_that_controls_the_computer() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, "/shop".into());
        let vite: Origin = "localhost:5173".parse().unwrap();
        assert_eq!(
            workspace.allow_preview_origin(project, vite.clone()),
            Err(Error::NoPreview(project))
        );
        let preview =
            Preview { address: "shop.localhost".parse().unwrap(), also: vec![], enabled: true };
        workspace.set_project_preview(project, Some(preview)).unwrap();
        workspace.allow_preview_origin(project, vite.clone()).unwrap();
        workspace.allow_preview_origin(project, vite.clone()).unwrap();
        let docker: Origin = "localhost:2375".parse().unwrap();
        assert_eq!(
            workspace.allow_preview_origin(project, docker.clone()),
            Err(Error::AllowedInFloonOnly(docker))
        );
        assert_eq!(workspace.project(project).unwrap().preview.as_ref().unwrap().also, [vite]);
    }

    #[test]
    fn repair_restores_the_rules() {
        let (mut ws, project) = workspace();
        let tab = ws.add_tab(project, None).unwrap();
        let pane = ws.find_tab(tab).unwrap().1.first_pane().unwrap();
        let other = ws.split_pane(pane, Axis::Horizontal).unwrap();
        let first_pane = ws.project(project).unwrap().tabs[0].panes()[0].clone();
        let broken = ws.tab_mut(tab).unwrap();
        let Body::Terminals { layout, panes } = &mut broken.body else { panic!("terminals") };
        // A pane listed but not laid out, one laid out but not listed, one
        // listed in another tab too and a share that is not a number.
        panes.push(Pane {
            id: PaneId::new(),
            name: None,
            cwd: "/x".into(),
            session: None,
            share: None,
            wide: false,
            fleeting: false,
        });
        panes.push(first_pane);
        panes.retain(|p| p.id != other);
        layout.split_at_mut(&[]).unwrap().ratio = f32::NAN;

        ws.repair();
        let (_, tab) = ws.find_tab(tab).unwrap();
        assert_eq!(tab.layout(), Some(&Layout::Pane(pane)));
        assert_eq!(tab.panes().iter().map(|p| p.id).collect::<Vec<_>>(), vec![pane]);
        assert_eq!(ws.project(project).unwrap().tabs[0].panes().len(), 1);
    }

    #[test]
    fn panes_remember_their_agents_session() {
        let (mut ws, project) = workspace();
        let pane = ws.project(project).unwrap().tabs[0].first_pane().unwrap();
        let session = SessionRef { agent: AgentKind::ClaudeCode, id: "abc".into() };
        assert!(ws.set_pane_session(pane, Some(session.clone())).unwrap());
        assert!(!ws.set_pane_session(pane, Some(session.clone())).unwrap());
        let saved = serde_json::to_string(&ws).unwrap();
        let loaded: Workspace = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded.find_pane(pane).unwrap().2.session, Some(session));
        assert!(ws.set_pane_session(pane, None).unwrap());
        // Saved before panes had sessions, or without one: none.
        let saved = serde_json::to_string(&ws).unwrap();
        assert!(!saved.contains("session"));
    }

    #[test]
    fn tabs_move_within_their_project() {
        let (mut ws, project) = workspace();
        let a = ws.project(project).unwrap().tabs[0].id;
        let b = ws.add_tab(project, None).unwrap();
        let c = ws.add_tab(project, None).unwrap();
        let order = |ws: &Workspace| -> Vec<TabId> {
            ws.project(project).unwrap().tabs.iter().map(|tab| tab.id).collect()
        };
        ws.move_tab(c, 0).unwrap();
        assert_eq!(order(&ws), [c, a, b]);
        ws.move_tab(c, 1).unwrap();
        assert_eq!(order(&ws), [a, c, b]);
        ws.move_tab(a, 99).unwrap();
        assert_eq!(order(&ws), [c, b, a]);
        assert!(ws.move_tab(TabId::new(), 0).is_err());
    }

    #[test]
    fn projects_move() {
        let (mut ws, a) = workspace();
        let b = ws.add_project(None, PathBuf::from("/tmp/b"));
        let c = ws.add_project(None, PathBuf::from("/tmp/c"));
        let order =
            |ws: &Workspace| -> Vec<ProjectId> { ws.projects.iter().map(|p| p.id).collect() };
        ws.move_project(c, 0).unwrap();
        assert_eq!(order(&ws), [c, a, b]);
        ws.move_project(c, 99).unwrap();
        assert_eq!(order(&ws), [a, b, c]);
        assert!(ws.move_project(ProjectId::new(), 0).is_err());
    }

    #[test]
    fn new_project_has_one_pane() {
        let (ws, project) = workspace();
        let project = ws.project(project).unwrap();
        assert_eq!(project.name, "demo");
        assert_eq!(project.tabs.len(), 1);
        assert_eq!(project.tabs[0].panes().len(), 1);
    }

    #[test]
    fn split_starts_in_the_same_directory() {
        let (mut ws, project) = workspace();
        let first = ws.project(project).unwrap().tabs[0].first_pane().unwrap();
        let second = ws.split_pane(first, Axis::Horizontal).unwrap();
        assert_eq!(ws.find_pane(second).unwrap().2.cwd, PathBuf::from("/tmp/demo"));
    }

    #[test]
    fn removing_last_pane_removes_tab() {
        let (mut ws, project) = workspace();
        let tab = ws.add_tab(project, None).unwrap();
        let pane = ws.find_tab(tab).unwrap().1.first_pane().unwrap();
        assert!(ws.is_last_pane(pane));
        ws.remove_pane(pane).unwrap();
        assert!(ws.project(project).unwrap().tab(tab).is_none());
    }

    #[test]
    fn rename_clears_custom_names_but_keeps_project_names() {
        let (mut ws, project) = workspace();
        let tab = ws.project(project).unwrap().tabs[0].id;
        ws.rename(Target::Tab(tab), "build").unwrap();
        assert_eq!(ws.find_tab(tab).unwrap().1.name.as_deref(), Some("build"));
        ws.rename(Target::Tab(tab), "  ").unwrap();
        assert_eq!(ws.find_tab(tab).unwrap().1.name, None);
        ws.rename(Target::Project(project), "").unwrap();
        assert_eq!(ws.project(project).unwrap().name, "demo");
    }

    #[test]
    fn resize_split_clamps_ratio() {
        let (mut ws, project) = workspace();
        let tab = ws.project(project).unwrap().tabs[0].id;
        let pane = ws.find_tab(tab).unwrap().1.first_pane().unwrap();
        ws.split_pane(pane, Axis::Vertical).unwrap();
        ws.resize_split(tab, &[], 2.0).unwrap();
        let Some(Layout::Split(split)) = ws.find_tab(tab).unwrap().1.layout() else {
            panic!("split")
        };
        assert!((split.ratio - Split::MAX_RATIO).abs() < f32::EPSILON);
        assert_eq!(ws.resize_split(tab, &[Branch::First], 0.3), Err(Error::SplitNotFound));
    }

    #[test]
    fn tables_and_consoles_are_tabs_that_others_do_not_see() {
        let (mut ws, project) = workspace();
        let first = ws.project(project).unwrap().tabs[0].id;
        let users = Sheet { connection: "env".into(), database: "shop".into(), table: None };
        let console = ws.add_sheet(project, users.clone()).unwrap();
        let last = ws.add_tab(project, None).unwrap();
        assert_eq!(ws.sheet_tab(project, &users), Some(console));
        let table = Sheet { table: Some("users".into()), ..users.clone() };
        assert_eq!(ws.sheet_tab(project, &table), None);

        // Kept as they are; a terminal's tab as it always was.
        ws.repair();
        let json = serde_json::to_value(&ws).unwrap();
        let tabs = &json["projects"][0]["tabs"];
        assert!(tabs[0]["layout"].is_object() && tabs[0]["panes"].is_array(), "{tabs}");
        assert_eq!(tabs[1]["sheet"]["connection"], "env");
        assert_eq!(serde_json::from_value::<Workspace>(json).unwrap(), ws);
        let shown = ws.find_tab(console).unwrap().1;
        assert_eq!((shown.panes().len(), shown.first_pane(), shown.layout()), (0, None, None));
        assert_eq!(shown.sheet().map(Sheet::label), Some("shop"));

        // Without them, the tabs counted as those who do not see them do.
        let page = PluginPage {
            view: PluginView { plugin: PluginId("tasks".into()), view: "board".into() },
            title: "Tasks".into(),
        };
        let board = ws.add_page(project, page.clone()).unwrap();
        assert_eq!(ws.page_tab(project, &page.view), Some(board));
        let json = serde_json::to_value(&ws).unwrap();
        assert_eq!(json["projects"][0]["tabs"][3]["page"]["plugin"], "tasks");
        assert_eq!(serde_json::from_value::<Workspace>(json).unwrap(), ws);
        let terminals = |kind| kind == TabKind::Terminals;
        let seen = ws.as_seen(terminals);
        let ids: Vec<TabId> = seen.projects[0].tabs.iter().map(|tab| tab.id).collect();
        assert_eq!(ids, [first, last]);
        assert!(!ws.is_seen_whole(terminals) && seen.is_seen_whole(terminals));
        assert_eq!(ws.index_among_all(last, 0, terminals), 0);
        assert_eq!(ws.index_among_all(first, 1, terminals), 3, "after the last one seen");
        assert_eq!(ws.index_among_all(first, 9, terminals), 3);
    }

    #[test]
    fn serializes_round_trip() {
        let (ws, _) = workspace();
        let json = serde_json::to_string(&ws).unwrap();
        assert_eq!(serde_json::from_str::<Workspace>(&json).unwrap(), ws);
    }
}
