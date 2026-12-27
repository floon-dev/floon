//! How one user interface looks at the workspace: which project and tabs
//! are active, which pane has the focus, which projects and folders are
//! folded, and where the panels are and what they show.
//!
//! Kept apart from the [`Workspace`], which is the document everyone shares:
//! two windows on the same workspace each have their own view, and syncing
//! or sharing a workspace never moves anyone's focus.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    Error, PaneId, PluginId, PluginView, Project, ProjectId, Result, Tab, TabId, Workspace,
};

/// Screen edge a panel is docked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// The sidebars beside the main area. Each shows one of its tabs at a time,
/// see [`PanelTab`].
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PanelKind {
    /// The left one, named after what it has unless the user moves it.
    #[serde(rename = "projects")]
    Left,
    /// The right one, named after the tools it has at first.
    #[serde(rename = "tools", alias = "details")]
    Right,
}

impl PanelKind {
    pub const ALL: [Self; 2] = [Self::Left, Self::Right];

    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// A tool for the active tab, such as its files.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    /// The folders of the active tab's terminals.
    #[default]
    Files,
    /// What changed in their repositories.
    Git,
    /// The project's databases.
    Database,
    /// A plugin's panel: [`View::plugin_panel`].
    Plugin,
}

/// Something a sidebar can have a tab for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PanelTab {
    /// Projects and their terminals. It always has a tab.
    Projects,
    /// The folders of the active tab's terminals.
    Files,
    /// What changed in their repositories.
    Git,
    /// The project's databases.
    Database,
    /// A plugin's panel.
    Plugin(PluginView),
}

impl PanelTab {
    /// floon's own, in the order they have at first.
    pub const OWN: [Self; 4] = [Self::Projects, Self::Files, Self::Git, Self::Database];

    /// The tool it is of; none for the projects.
    #[must_use]
    pub fn tool(&self) -> Option<Tool> {
        match self {
            Self::Projects => None,
            Self::Files => Some(Tool::Files),
            Self::Git => Some(Tool::Git),
            Self::Database => Some(Tool::Database),
            Self::Plugin(_) => Some(Tool::Plugin),
        }
    }

    /// Where it goes among tabs in the order they have at first: plugins'
    /// come behind floon's own.
    fn rank(&self) -> usize {
        Self::OWN.iter().position(|own| own == self).unwrap_or(Self::OWN.len())
    }
}

/// The tabs of a sidebar.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SidebarTabs {
    /// Those the user keeps, in order.
    kept: Vec<PanelTab>,
    /// Something opened that has no tab: it has one behind the others until
    /// something else is opened, one of floon's own only while it shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    opened: Option<PanelTab>,
    /// The one that shows; the first where it is not there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shown: Option<PanelTab>,
}

impl SidebarTabs {
    fn new(kept: &[PanelTab]) -> Self {
        Self { kept: kept.to_vec(), ..Self::default() }
    }

    /// All, in order.
    fn iter(&self) -> impl Iterator<Item = &PanelTab> {
        self.kept.iter().chain(&self.opened)
    }

    fn shown(&self) -> Option<&PanelTab> {
        self.iter().find(|tab| Some(*tab) == self.shown.as_ref()).or_else(|| self.iter().next())
    }

    /// Shows `tab`, for which it has a tab from now on.
    fn show(&mut self, tab: PanelTab) {
        if !self.kept.contains(&tab) {
            self.opened = Some(tab.clone());
        } else if !matches!(self.opened, Some(PanelTab::Plugin(_))) {
            self.opened = None;
        }
        self.shown = Some(tab);
    }

    /// Keeps `tab` at `index`; what shows stays.
    fn keep(&mut self, index: usize, tab: PanelTab) {
        let shown = self.shown().cloned();
        self.shown = shown;
        self.kept.insert(index.min(self.kept.len()), tab);
    }

    /// Takes `tab` away. Where it showed, its neighbour does.
    fn remove(&mut self, tab: &PanelTab) {
        let Some(at) = self.iter().position(|known| known == tab) else { return };
        let showed = self.shown() == Some(tab);
        self.kept.retain(|known| known != tab);
        self.opened.take_if(|opened| opened == tab);
        if showed {
            let last = self.iter().count().saturating_sub(1);
            let next = self.iter().nth(at.min(last)).cloned();
            self.shown = next;
        }
    }
}

/// Something of a plugin the user opened or ran.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginUse {
    /// A panel or a page.
    View(PluginView),
    Command {
        plugin: PluginId,
        /// Its id within the plugin.
        command: String,
    },
}

/// How many of the plugins' things used last are remembered.
const RECENT_USES: usize = 8;

/// A docked panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Panel {
    pub kind: PanelKind,
    pub side: Side,
    /// Width (left/right) or height (top/bottom) in cells.
    pub size: u16,
    pub visible: bool,
}

impl Panel {
    pub const MIN_SIZE: u16 = 16;
    pub const MAX_SIZE: u16 = 80;
}

/// One user interface's view of a [`Workspace`].
///
/// It refers to the workspace by id only, so it never contradicts it:
/// whatever it names that no longer exists is ignored, and a tab without a
/// chosen pane focuses its first one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct View {
    #[serde(default)]
    active_project: Option<ProjectId>,
    /// The tab shown of each project.
    #[serde(default)]
    active_tabs: BTreeMap<ProjectId, TabId>,
    /// The tabs of each project in the order they were last shown, the
    /// latest last: closing the shown tab goes back to the one before,
    /// like in editors.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    recent_tabs: BTreeMap<ProjectId, Vec<TabId>>,
    /// The pane with the focus in each tab.
    #[serde(default)]
    focused: BTreeMap<TabId, PaneId>,
    /// The panes of each tab in the order they last had the focus, the
    /// latest last: closing the focused pane gives it back to the one
    /// before.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    recent_panes: BTreeMap<TabId, Vec<PaneId>>,
    /// Projects whose tabs are hidden in the projects panel.
    #[serde(default)]
    collapsed: BTreeSet<ProjectId>,
    #[serde(default = "default_panels")]
    panels: Vec<Panel>,
    /// The tool shown last, for interfaces that show one at a time.
    #[serde(default)]
    tool: Tool,
    /// The plugin's panel shown last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plugin_panel: Option<PluginView>,
    /// The tabs of the left sidebar.
    #[serde(default = "default_left")]
    left: SidebarTabs,
    /// The tabs of the right sidebar.
    #[serde(default = "default_right")]
    right: SidebarTabs,
    /// What the user used of plugins, the latest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    plugin_uses: Vec<PluginUse>,
    /// Folders of the file browser unfolded or folded by the user; others
    /// are as by default.
    #[serde(default)]
    folders: BTreeMap<PathBuf, bool>,
    /// Whether the projects marked [`Project::hideable`] are hidden.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    hiding: bool,
    /// Whether the git panel lists changed files in their folders.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    changes_by_folder: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            active_project: None,
            active_tabs: BTreeMap::new(),
            recent_tabs: BTreeMap::new(),
            focused: BTreeMap::new(),
            recent_panes: BTreeMap::new(),
            collapsed: BTreeSet::new(),
            panels: default_panels(),
            tool: Tool::default(),
            plugin_panel: None,
            left: default_left(),
            right: default_right(),
            plugin_uses: Vec::new(),
            folders: BTreeMap::new(),
            hiding: false,
            changes_by_folder: false,
        }
    }
}

fn default_left() -> SidebarTabs {
    SidebarTabs::new(&PanelTab::OWN[..1])
}

fn default_right() -> SidebarTabs {
    SidebarTabs::new(&PanelTab::OWN[1..])
}

fn default_panels() -> Vec<Panel> {
    vec![
        Panel { kind: PanelKind::Left, side: Side::Left, size: 28, visible: true },
        Panel { kind: PanelKind::Right, side: Side::Right, size: 32, visible: true },
    ]
}

impl View {
    // ---- queries -------------------------------------------------------

    /// The project shown, else the first one; while it is hidden, the
    /// first one not hidden. Hiding does not forget it: shown again, it is
    /// the one shown.
    #[must_use]
    pub fn active_project<'a>(&self, workspace: &'a Workspace) -> Option<&'a Project> {
        self.active_project
            .and_then(|id| workspace.project(id))
            .filter(|project| self.shows(workspace, project))
            .or_else(|| workspace.projects.iter().find(|project| self.shows(workspace, project)))
    }

    /// Whether the user asked to hide the projects marked
    /// [`Project::hideable`], whether or not any are.
    #[must_use]
    pub fn is_hiding(&self) -> bool {
        self.hiding
    }

    /// Whether the projects marked [`Project::hideable`] are hidden: as
    /// asked, and only while a project stays, so the workspace never looks
    /// empty while it is not.
    #[must_use]
    pub fn hides(&self, workspace: &Workspace) -> bool {
        self.hiding && workspace.projects.iter().any(|project| !project.hideable)
    }

    /// Whether `project` is shown, rather than hidden. Hidden projects keep
    /// running; what they do only shows once they show again.
    #[must_use]
    pub fn shows(&self, workspace: &Workspace, project: &Project) -> bool {
        !(project.hideable && self.hides(workspace))
    }

    /// The projects shown, in their order.
    pub fn visible_projects<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> impl Iterator<Item = &'a Project> + 'a {
        workspace.projects.iter().filter(|project| self.shows(workspace, project))
    }

    /// How many projects are hidden.
    #[must_use]
    pub fn hidden_count(&self, workspace: &Workspace) -> usize {
        workspace.projects.iter().filter(|project| !self.shows(workspace, project)).count()
    }

    /// Whether `project` is the one shown.
    #[must_use]
    pub fn is_active_project(&self, workspace: &Workspace, project: ProjectId) -> bool {
        self.active_project(workspace).is_some_and(|p| p.id == project)
    }

    /// The tab shown of `project`, else its first one.
    #[must_use]
    pub fn active_tab_of<'a>(&self, project: &'a Project) -> Option<&'a Tab> {
        self.active_tabs
            .get(&project.id)
            .and_then(|id| project.tab(*id))
            .or_else(|| project.tabs.first())
    }

    /// The tab shown of the active project.
    #[must_use]
    pub fn active_tab<'a>(&self, workspace: &'a Workspace) -> Option<&'a Tab> {
        self.active_tab_of(self.active_project(workspace)?)
    }

    /// Whether `tab` is the one shown of its project.
    #[must_use]
    pub fn is_active_tab(&self, project: &Project, tab: TabId) -> bool {
        self.active_tab_of(project).is_some_and(|t| t.id == tab)
    }

    /// The tabs of the project shown, the one shown first, then the others
    /// from the one shown last to the one shown longest ago; tabs never
    /// shown come last, in their order.
    #[must_use]
    pub fn tabs_by_recency(&self, workspace: &Workspace) -> Vec<TabId> {
        let Some(project) = self.active_project(workspace) else { return Vec::new() };
        let mut tabs: Vec<TabId> =
            self.active_tab_of(project).map(|tab| tab.id).into_iter().collect();
        let recent = self.recent_tabs.get(&project.id).into_iter().flatten().rev().copied();
        let all = project.tabs.iter().map(|tab| tab.id);
        for id in recent.chain(all) {
            if project.tab(id).is_some() && !tabs.contains(&id) {
                tabs.push(id);
            }
        }
        tabs
    }

    /// The pane with the focus in `tab`, else its first one; none in a
    /// tab without terminals.
    #[must_use]
    pub fn focused_in(&self, tab: &Tab) -> Option<PaneId> {
        self.focused
            .get(&tab.id)
            .copied()
            .filter(|pane| tab.pane(*pane).is_some())
            .or_else(|| tab.first_pane())
    }

    /// The pane that receives keyboard input.
    #[must_use]
    pub fn focused_pane(&self, workspace: &Workspace) -> Option<PaneId> {
        self.active_tab(workspace).and_then(|tab| self.focused_in(tab))
    }

    /// Whether the tabs of `project` are listed.
    #[must_use]
    pub fn is_expanded(&self, project: ProjectId) -> bool {
        !self.collapsed.contains(&project)
    }

    #[must_use]
    pub fn panels(&self) -> &[Panel] {
        &self.panels
    }

    #[must_use]
    pub fn panel(&self, kind: PanelKind) -> Option<&Panel> {
        self.panels.iter().find(|panel| panel.kind == kind)
    }

    /// The tool shown last.
    #[must_use]
    pub fn tool(&self) -> Tool {
        self.tool
    }

    /// The plugin's panel shown last.
    #[must_use]
    pub fn plugin_panel(&self) -> Option<&PluginView> {
        self.plugin_panel.as_ref()
    }

    fn sidebar(&self, panel: PanelKind) -> &SidebarTabs {
        match panel {
            PanelKind::Left => &self.left,
            PanelKind::Right => &self.right,
        }
    }

    fn sidebar_mut(&mut self, panel: PanelKind) -> &mut SidebarTabs {
        match panel {
            PanelKind::Left => &mut self.left,
            PanelKind::Right => &mut self.right,
        }
    }

    /// The tabs of a sidebar, in order: those the user keeps, and behind
    /// them what was opened without one. A sidebar without any is not
    /// there.
    pub fn tabs_in(&self, panel: PanelKind) -> impl Iterator<Item = &PanelTab> {
        self.sidebar(panel).iter()
    }

    /// The tab a sidebar shows, also while it is hidden itself.
    #[must_use]
    pub fn shown_in(&self, panel: PanelKind) -> Option<&PanelTab> {
        self.sidebar(panel).shown()
    }

    /// The sidebar that has a tab for `tab`.
    #[must_use]
    pub fn sidebar_of(&self, tab: &PanelTab) -> Option<PanelKind> {
        PanelKind::ALL.into_iter().find(|panel| self.tabs_in(*panel).any(|known| known == tab))
    }

    /// Whether the user keeps a tab for `tab`.
    #[must_use]
    pub fn keeps(&self, tab: &PanelTab) -> bool {
        PanelKind::ALL.into_iter().any(|panel| self.sidebar(panel).kept.contains(tab))
    }

    /// The sidebar `tab` shows in, or would once opened.
    #[must_use]
    pub fn opens_in(&self, tab: &PanelTab) -> PanelKind {
        if let Some(panel) = self.sidebar_of(tab) {
            return panel;
        }
        if self.right.iter().next().is_some() { PanelKind::Right } else { PanelKind::Left }
    }

    /// What the user used of plugins, the latest first.
    #[must_use]
    pub fn plugin_uses(&self) -> &[PluginUse] {
        &self.plugin_uses
    }

    /// Whether the file browser shows what `folder` contains; `default`
    /// tells whether it does until the user unfolds or folds it.
    #[must_use]
    pub fn is_folder_expanded(&self, folder: &Path, default: bool) -> bool {
        self.folders.get(folder).copied().unwrap_or(default)
    }

    // ---- changes -------------------------------------------------------

    /// Shows `tab` in the sidebar that has it, and that sidebar.
    pub fn show_tab(&mut self, tab: PanelTab) {
        let panel = self.opens_in(&tab);
        self.update_panel(panel, Some(true), None);
        if let Some(tool) = tab.tool() {
            self.tool = tool;
        }
        if let PanelTab::Plugin(view) = &tab {
            self.plugin_panel = Some(view.clone());
        }
        self.sidebar_mut(panel).show(tab);
    }

    /// Keeps a tab for `tab`, or has none any more. A new one goes to where
    /// it is at first: floon's own before those of plugins. The projects
    /// keep theirs.
    pub fn keep_tab(&mut self, tab: PanelTab, kept: bool) {
        if !kept {
            if tab != PanelTab::Projects {
                self.forget_tab(&tab);
            }
            return;
        }
        if self.keeps(&tab) {
            return;
        }
        let panel = self.opens_in(&tab);
        let tabs = self.sidebar_mut(panel);
        tabs.opened.take_if(|opened| *opened == tab);
        let at = tabs.kept.iter().take_while(|known| known.rank() <= tab.rank()).count();
        tabs.keep(at, tab);
    }

    fn forget_tab(&mut self, tab: &PanelTab) {
        for panel in PanelKind::ALL {
            self.sidebar_mut(panel).remove(tab);
        }
        if let PanelTab::Plugin(view) = tab {
            self.plugin_panel.take_if(|shown| shown == view);
        }
    }

    /// Moves `tab` to `index` among the others of a sidebar, and keeps it. It
    /// shows there when it comes from elsewhere or showed before.
    pub fn move_tab(&mut self, tab: PanelTab, to: PanelKind, index: usize) {
        let stays = self.sidebar_of(&tab) == Some(to);
        let shows = !stays || self.shown_in(to) == Some(&tab);
        for panel in PanelKind::ALL {
            self.sidebar_mut(panel).remove(&tab);
        }
        let tabs = self.sidebar_mut(to);
        tabs.keep(index, tab.clone());
        if shows {
            tabs.show(tab);
        }
        if !stays {
            self.update_panel(to, Some(true), None);
        }
    }

    /// Remembers what the user used of a plugin.
    pub fn use_plugin(&mut self, used: PluginUse) {
        self.plugin_uses.retain(|known| *known != used);
        self.plugin_uses.insert(0, used);
        self.plugin_uses.truncate(RECENT_USES);
    }

    pub fn set_folder_expanded(&mut self, folder: PathBuf, expanded: bool) {
        self.folders.insert(folder, expanded);
    }

    /// Folds every folder of the file browser back to how it starts.
    pub fn reset_folders(&mut self) {
        self.folders.clear();
    }

    /// Hides the projects marked [`Project::hideable`], or shows them.
    pub fn set_hiding(&mut self, hiding: bool) {
        self.hiding = hiding;
    }

    /// Whether the git panel lists changed files in their folders.
    #[must_use]
    pub fn changes_by_folder(&self) -> bool {
        self.changes_by_folder
    }

    pub fn set_changes_by_folder(&mut self, by_folder: bool) {
        self.changes_by_folder = by_folder;
    }

    /// Shows `project`, and with it the hidden projects if it is one.
    pub fn select_project(&mut self, workspace: &Workspace, id: ProjectId) -> Result<()> {
        let project = workspace.project(id).ok_or(Error::ProjectNotFound(id))?;
        self.unhide(workspace, project);
        self.active_project = Some(id);
        Ok(())
    }

    /// Shows the hidden projects if `project` is one: what is selected
    /// is never hidden.
    fn unhide(&mut self, workspace: &Workspace, project: &Project) {
        if !self.shows(workspace, project) {
            self.hiding = false;
        }
    }

    /// Shows a tab, and its project.
    pub fn select_tab(&mut self, workspace: &Workspace, id: TabId) -> Result<()> {
        let (project, _) = workspace.find_tab(id).ok_or(Error::TabNotFound(id))?;
        self.unhide(workspace, project);
        self.active_project = Some(project.id);
        self.active_tabs.insert(project.id, id);
        let recent = self.recent_tabs.entry(project.id).or_default();
        recent.retain(|tab| *tab != id);
        recent.push(id);
        Ok(())
    }

    /// Shows a tab, and its project, without counting it as shown: while
    /// the user looks through the tabs for the one to switch to.
    pub fn preview_tab(&mut self, workspace: &Workspace, id: TabId) -> Result<()> {
        let (project, _) = workspace.find_tab(id).ok_or(Error::TabNotFound(id))?;
        self.unhide(workspace, project);
        self.active_project = Some(project.id);
        self.active_tabs.insert(project.id, id);
        Ok(())
    }

    /// Shows a new tab: selects it and unfolds its project.
    pub fn reveal_tab(&mut self, workspace: &Workspace, id: TabId) -> Result<()> {
        self.select_tab(workspace, id)?;
        if let Some(project) = self.active_project {
            self.collapsed.remove(&project);
        }
        Ok(())
    }

    /// Focuses a pane and shows its tab and project.
    pub fn focus_pane(&mut self, workspace: &Workspace, id: PaneId) -> Result<()> {
        let tab = self.focus_within_tab(workspace, id)?;
        self.select_tab(workspace, tab)
    }

    /// Focuses a pane and shows it wherever it was hidden: its tab, its
    /// project, and its project's tabs in the projects panel. For jumping
    /// to a pane from elsewhere, e.g. an agent that asks the user.
    pub fn reveal_pane(&mut self, workspace: &Workspace, id: PaneId) -> Result<()> {
        let tab = self.focus_within_tab(workspace, id)?;
        self.reveal_tab(workspace, tab)
    }

    /// Makes a pane the focused one of its tab, without showing the tab;
    /// returns the tab.
    pub fn focus_within_tab(&mut self, workspace: &Workspace, id: PaneId) -> Result<TabId> {
        let (_, tab, _) = workspace.find_pane(id).ok_or(Error::PaneNotFound(id))?;
        self.focused.insert(tab.id, id);
        let recent = self.recent_panes.entry(tab.id).or_default();
        recent.retain(|pane| *pane != id);
        recent.push(id);
        Ok(tab.id)
    }

    pub fn set_expanded(
        &mut self,
        workspace: &Workspace,
        project: ProjectId,
        expanded: bool,
    ) -> Result<()> {
        workspace.project(project).ok_or(Error::ProjectNotFound(project))?;
        if expanded {
            self.collapsed.remove(&project);
        } else {
            self.collapsed.insert(project);
        }
        Ok(())
    }

    pub fn set_all_expanded(&mut self, workspace: &Workspace, expanded: bool) {
        self.collapsed.clear();
        if !expanded {
            self.collapsed.extend(workspace.projects.iter().map(|project| project.id));
        }
    }

    /// Shows, hides or resizes a panel.
    pub fn update_panel(&mut self, kind: PanelKind, visible: Option<bool>, size: Option<u16>) {
        if let Some(panel) = self.panels.iter_mut().find(|panel| panel.kind == kind) {
            if let Some(visible) = visible {
                panel.visible = visible;
            }
            if let Some(size) = size {
                panel.size = size.clamp(Panel::MIN_SIZE, Panel::MAX_SIZE);
            }
        }
    }

    /// Follows a change of the workspace from `before` to `after`: where a
    /// shown tab went away, the one shown before it shows again, else its
    /// neighbour (the next one, else the one before); where a shown
    /// project went away, the one before it, else the next; where a
    /// focused pane went away, the one focused before it. What no longer
    /// exists is forgotten. Whatever
    /// made the change, the view needs no other care.
    pub fn follow(&mut self, before: &Workspace, after: &Workspace) {
        if let Some(shown) = self.active_project
            && after.project(shown).is_none()
        {
            let old: Vec<_> = before.projects.iter().map(|project| project.id).collect();
            self.active_project =
                neighbour(&old, shown, Prefer::Before, |id| after.project(id).is_some());
        }
        for project in &after.projects {
            let Some(shown) = self.active_tabs.get(&project.id).copied() else { continue };
            if project.tab(shown).is_some() {
                continue;
            }
            let old: Vec<_> = before
                .project(project.id)
                .map(|old| old.tabs.iter().map(|tab| tab.id).collect())
                .unwrap_or_default();
            let previous = self.recent_tabs.get(&project.id).and_then(|recent| {
                recent.iter().rev().copied().find(|tab| project.tab(*tab).is_some())
            });
            let next = previous
                .or_else(|| neighbour(&old, shown, Prefer::After, |id| project.tab(id).is_some()));
            match next {
                Some(tab) => self.active_tabs.insert(project.id, tab),
                None => self.active_tabs.remove(&project.id),
            };
        }
        for tab in after.projects.iter().flat_map(|project| &project.tabs) {
            let Some(focused) = self.focused.get(&tab.id).copied() else { continue };
            if tab.pane(focused).is_some() {
                continue;
            }
            let previous = self.recent_panes.get(&tab.id).and_then(|recent| {
                recent.iter().rev().copied().find(|pane| tab.pane(*pane).is_some())
            });
            if let Some(pane) = previous {
                self.focused.insert(tab.id, pane);
            }
        }
        self.prune(after);
    }

    /// Forgets what no longer exists in `workspace`, and restores the
    /// panels a hand-edited file lost.
    pub fn prune(&mut self, workspace: &Workspace) {
        self.repair_tabs();
        if self.active_project.is_some_and(|id| workspace.project(id).is_none()) {
            self.active_project = workspace.projects.first().map(|project| project.id);
        }
        self.active_tabs.retain(|project, tab| {
            workspace.project(*project).is_some_and(|project| project.tab(*tab).is_some())
        });
        self.recent_tabs.retain(|project, tabs| {
            let Some(project) = workspace.project(*project) else { return false };
            tabs.retain(|tab| project.tab(*tab).is_some());
            !tabs.is_empty()
        });
        self.focused.retain(|tab, pane| {
            workspace.find_tab(*tab).is_some_and(|(_, tab)| tab.pane(*pane).is_some())
        });
        self.recent_panes.retain(|tab, panes| {
            let Some((_, tab)) = workspace.find_tab(*tab) else { return false };
            panes.retain(|pane| tab.pane(*pane).is_some());
            !panes.is_empty()
        });
        self.collapsed.retain(|project| workspace.project(*project).is_some());
        // Folders are remembered while a project or a terminal is in them.
        let places: Vec<&Path> = workspace
            .projects
            .iter()
            .map(|project| project.root.as_path())
            .chain(workspace.panes().map(|pane| pane.cwd.as_path()))
            .collect();
        self.folders.retain(|folder, _| places.iter().any(|place| folder.starts_with(place)));
        for panel in default_panels() {
            if self.panel(panel.kind).is_none() {
                self.panels.push(panel);
            }
        }
    }
}

impl View {
    /// Has each tab once and the projects always, whatever the file said.
    /// Where an older floon saved it, the tool shown then shows again.
    fn repair_tabs(&mut self) {
        let mut known: Vec<PanelTab> = Vec::new();
        for panel in PanelKind::ALL {
            let mut first = |tab: &PanelTab| {
                let new = !known.contains(tab);
                known.extend(new.then(|| tab.clone()));
                new
            };
            let tabs = self.sidebar_mut(panel);
            tabs.kept.retain(&mut first);
            tabs.opened.take_if(|tab| !first(tab));
        }
        if !self.keeps(&PanelTab::Projects) {
            self.forget_tab(&PanelTab::Projects);
            self.left.kept.insert(0, PanelTab::Projects);
        }
        if self.right.shown.is_none() && self.right == default_right() {
            let shown = match (self.tool, &self.plugin_panel) {
                (Tool::Files, _) | (Tool::Plugin, None) => return,
                (Tool::Git, _) => PanelTab::Git,
                (Tool::Database, _) => PanelTab::Database,
                (Tool::Plugin, Some(view)) => PanelTab::Plugin(view.clone()),
            };
            self.right.show(shown);
        }
    }
}

/// Which neighbour takes the place of an item that went away.
#[derive(Clone, Copy)]
enum Prefer {
    Before,
    After,
}

/// The closest item to `gone` in `order` that `exists`, on the preferred
/// side first.
fn neighbour<T: Copy + PartialEq>(
    order: &[T],
    gone: T,
    prefer: Prefer,
    exists: impl Fn(T) -> bool,
) -> Option<T> {
    let index = order.iter().position(|item| *item == gone)?;
    let before = order[..index].iter().rev().copied().find(|item| exists(*item));
    let after = order[index + 1..].iter().copied().find(|item| exists(*item));
    match prefer {
        Prefer::Before => before.or(after),
        Prefer::After => after.or(before),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::Axis;

    fn setup() -> (Workspace, View, ProjectId) {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, PathBuf::from("/tmp/demo"));
        let mut view = View::default();
        view.select_project(&workspace, project).unwrap();
        (workspace, view, project)
    }

    fn plugin(id: &str) -> PanelTab {
        PanelTab::Plugin(PluginView { plugin: PluginId(id.into()), view: "p".into() })
    }

    fn tabs(view: &View, panel: PanelKind) -> Vec<PanelTab> {
        view.tabs_in(panel).cloned().collect()
    }

    #[test]
    fn the_user_chooses_which_tabs_there_are() {
        use PanelTab::{Database, Files, Git, Projects};
        let mut view = View::default();
        view.keep_tab(plugin("ci"), true);
        view.keep_tab(plugin("tests"), true);
        view.keep_tab(Git, false);
        view.keep_tab(Database, false);
        assert_eq!(tabs(&view, PanelKind::Right), [Files, plugin("ci"), plugin("tests")]);
        // floon's own go back to their place.
        view.keep_tab(Git, true);
        assert_eq!(tabs(&view, PanelKind::Right), [Files, Git, plugin("ci"), plugin("tests")]);
        // What shows goes with its tab, and its neighbour comes.
        view.show_tab(plugin("ci"));
        view.keep_tab(plugin("ci"), false);
        assert_eq!(view.shown_in(PanelKind::Right), Some(&plugin("tests")));
        // The projects stay; the other sidebar may lose all it has.
        for tab in [Projects, Files, Git, plugin("tests")] {
            view.keep_tab(tab, false);
        }
        assert_eq!(tabs(&view, PanelKind::Left), [Projects]);
        assert_eq!(view.shown_in(PanelKind::Right), None);
        // What is opened then goes to where there are tabs.
        view.show_tab(Git);
        assert_eq!(view.sidebar_of(&Git), Some(PanelKind::Left));
    }

    #[test]
    fn what_is_opened_without_a_tab_has_one_for_a_while() {
        use PanelTab::{Database, Files, Git};
        let mut view = View::default();
        view.keep_tab(Database, false);
        view.show_tab(Database);
        assert_eq!(tabs(&view, PanelKind::Right), [Files, Git, Database]);
        view.show_tab(Git);
        assert_eq!(tabs(&view, PanelKind::Right), [Files, Git], "only while it shows");
        view.show_tab(plugin("ci"));
        view.show_tab(Git);
        assert_eq!(tabs(&view, PanelKind::Right), [Files, Git, plugin("ci")]);
        view.show_tab(plugin("tests"));
        assert_eq!(tabs(&view, PanelKind::Right), [Files, Git, plugin("tests")]);
        view.keep_tab(plugin("tests"), false);
        assert_eq!((view.plugin_panel(), view.shown_in(PanelKind::Right)), (None, Some(&Git)));
        // Kept, it stays where it is.
        view.show_tab(plugin("ci"));
        view.keep_tab(plugin("ci"), true);
        view.show_tab(plugin("tests"));
        assert_eq!(tabs(&view, PanelKind::Right), [Files, Git, plugin("ci"), plugin("tests")]);
    }

    #[test]
    fn tabs_move_within_a_sidebar_and_to_the_other() {
        use PanelTab::{Database, Files, Git, Projects};
        let mut view = View::default();
        view.move_tab(Database, PanelKind::Right, 0);
        assert_eq!(tabs(&view, PanelKind::Right), [Database, Files, Git]);
        assert_eq!(view.shown_in(PanelKind::Right), Some(&Files), "another order shows the same");
        // To the other side, which shows it, even if it was hidden.
        view.update_panel(PanelKind::Left, Some(false), None);
        view.move_tab(Files, PanelKind::Left, 9);
        assert_eq!(tabs(&view, PanelKind::Left), [Projects, Files]);
        assert_eq!(view.shown_in(PanelKind::Left), Some(&Files));
        assert_eq!(view.shown_in(PanelKind::Right), Some(&Git), "its neighbour takes its place");
        assert!(view.panel(PanelKind::Left).unwrap().visible);
        // Both show something of their own.
        view.show_tab(Database);
        assert_eq!(view.shown_in(PanelKind::Left), Some(&Files));
        // The projects too, until nothing is left on their side.
        view.move_tab(Files, PanelKind::Right, 1);
        view.move_tab(Projects, PanelKind::Right, 0);
        assert_eq!(tabs(&view, PanelKind::Right), [Projects, Database, Files, Git]);
        assert_eq!(view.shown_in(PanelKind::Left), None);
        // What had no tab has one where it is moved to.
        view.show_tab(plugin("ci"));
        view.move_tab(plugin("ci"), PanelKind::Left, 0);
        assert!(view.keeps(&plugin("ci")));
        assert_eq!(tabs(&view, PanelKind::Left), [plugin("ci")]);
    }

    #[test]
    fn a_view_an_older_floon_saved_shows_what_it_showed() {
        let load = |text: &str| {
            let mut view: View = serde_json::from_str(text).unwrap();
            view.prune(&Workspace::default());
            view
        };
        let view = load(r#"{"tool": "git"}"#);
        assert_eq!(tabs(&view, PanelKind::Left), PanelTab::OWN[..1]);
        assert_eq!(tabs(&view, PanelKind::Right), PanelTab::OWN[1..]);
        assert_eq!(view.shown_in(PanelKind::Right), Some(&PanelTab::Git));
        let view = load(r#"{"tool": "plugin", "plugin_panel": {"plugin": "ci", "view": "p"}}"#);
        assert_eq!(view.shown_in(PanelKind::Right), Some(&plugin("ci")));
    }

    #[test]
    fn a_file_that_makes_no_sense_is_repaired() {
        let text = r#"{"left": {"kept": ["git", "git"]}, "right": {"kept": ["git", "files"]}}"#;
        let mut view: View = serde_json::from_str(text).unwrap();
        view.prune(&Workspace::default());
        assert_eq!(tabs(&view, PanelKind::Left), [PanelTab::Projects, PanelTab::Git]);
        assert_eq!(tabs(&view, PanelKind::Right), [PanelTab::Files]);
    }

    #[test]
    fn what_was_used_last_comes_first() {
        let used = |id: usize| PluginUse::Command {
            plugin: PluginId("a".into()),
            command: id.to_string(),
        };
        let mut view = View::default();
        (0..12).chain([9]).for_each(|id| view.use_plugin(used(id)));
        assert_eq!(view.plugin_uses()[..3], [used(9), used(11), used(10)]);
        assert_eq!(view.plugin_uses().len(), RECENT_USES);
    }

    #[test]
    fn falls_back_to_what_exists() {
        let (workspace, mut view, project) = setup();
        let tab = &workspace.project(project).unwrap().tabs[0];
        assert_eq!(view.active_tab(&workspace).map(|t| t.id), Some(tab.id));
        assert_eq!(view.focused_pane(&workspace), Some(tab.panes()[0].id));
        // A focus on a pane that is gone falls back to the tab's first one.
        view.focused.insert(tab.id, PaneId::new());
        assert_eq!(view.focused_in(tab), Some(tab.panes()[0].id));
    }

    #[test]
    fn closing_the_shown_tab_shows_its_neighbour() {
        let (mut workspace, mut view, project) = setup();
        let first = workspace.project(project).unwrap().tabs[0].id;
        let second = workspace.add_tab(project, None).unwrap();
        let third = workspace.add_tab(project, None).unwrap();
        view.select_tab(&workspace, second).unwrap();
        let before = workspace.clone();
        workspace.remove_tab(second).unwrap();
        view.follow(&before, &workspace);
        assert_eq!(view.active_tab(&workspace).map(|t| t.id), Some(third));
        let before = workspace.clone();
        workspace.remove_tab(third).unwrap();
        view.follow(&before, &workspace);
        assert_eq!(view.active_tab(&workspace).map(|t| t.id), Some(first));
    }

    #[test]
    fn closing_the_shown_tab_goes_back_to_the_one_shown_before() {
        let (mut workspace, mut view, project) = setup();
        let first = workspace.project(project).unwrap().tabs[0].id;
        let second = workspace.add_tab(project, None).unwrap();
        let opened = workspace.add_tab(project, None).unwrap();
        view.select_tab(&workspace, second).unwrap();
        view.select_tab(&workspace, first).unwrap();
        view.select_tab(&workspace, opened).unwrap();
        let before = workspace.clone();
        workspace.remove_tab(opened).unwrap();
        view.follow(&before, &workspace);
        assert_eq!(view.active_tab(&workspace).map(|t| t.id), Some(first));
    }

    #[test]
    fn the_shown_projects_tabs_are_ordered_by_when_they_were_shown() {
        let (mut workspace, mut view, project) = setup();
        let first = workspace.project(project).unwrap().tabs[0].id;
        let second = workspace.add_tab(project, None).unwrap();
        let third = workspace.add_tab(project, None).unwrap();
        let other = workspace.add_project(None, PathBuf::from("/tmp/other"));
        let elsewhere = workspace.project(other).unwrap().tabs[0].id;
        let never = workspace.add_tab(project, None).unwrap();
        view.select_tab(&workspace, third).unwrap();
        view.select_tab(&workspace, elsewhere).unwrap();
        view.select_tab(&workspace, second).unwrap();
        // Other projects' tabs are left out.
        assert_eq!(view.tabs_by_recency(&workspace), [second, third, first, never]);
        // Looking through the tabs does not reorder them; choosing does.
        view.preview_tab(&workspace, first).unwrap();
        assert_eq!(view.tabs_by_recency(&workspace), [first, second, third, never]);
        view.select_tab(&workspace, first).unwrap();
        assert_eq!(view.tabs_by_recency(&workspace), [first, second, third, never]);
        view.select_project(&workspace, other).unwrap();
        assert_eq!(view.tabs_by_recency(&workspace), [elsewhere]);
        view.select_project(&workspace, project).unwrap();
        let before = workspace.clone();
        workspace.remove_tab(second).unwrap();
        view.follow(&before, &workspace);
        assert_eq!(view.tabs_by_recency(&workspace), [first, third, never]);
    }

    #[test]
    fn removing_the_shown_project_shows_the_one_before() {
        let (mut workspace, mut view, first) = setup();
        let second = workspace.add_project(None, PathBuf::from("/tmp/second"));
        let third = workspace.add_project(None, PathBuf::from("/tmp/third"));
        view.select_project(&workspace, second).unwrap();
        let before = workspace.clone();
        workspace.remove_project(second).unwrap();
        view.follow(&before, &workspace);
        assert!(view.is_active_project(&workspace, first));
        view.select_project(&workspace, first).unwrap();
        let before = workspace.clone();
        workspace.remove_project(first).unwrap();
        view.follow(&before, &workspace);
        assert!(view.is_active_project(&workspace, third));
    }

    #[test]
    fn revealing_a_pane_unfolds_its_project_and_focusing_does_not() {
        let (workspace, mut view, project) = setup();
        let pane = workspace.project(project).unwrap().tabs[0].panes()[0].id;
        view.set_expanded(&workspace, project, false).unwrap();
        view.focus_pane(&workspace, pane).unwrap();
        assert!(!view.is_expanded(project));
        view.reveal_pane(&workspace, pane).unwrap();
        assert!(view.is_expanded(project));
    }

    #[test]
    fn focus_selects_the_tab_and_project() {
        let (mut workspace, mut view, _) = setup();
        let other = workspace.add_project(None, PathBuf::from("/tmp/other"));
        let pane = workspace.project(other).unwrap().tabs[0].panes()[0].id;
        let split = workspace.split_pane(pane, Axis::Horizontal).unwrap();
        view.focus_pane(&workspace, split).unwrap();
        assert!(view.is_active_project(&workspace, other));
        assert_eq!(view.focused_pane(&workspace), Some(split));
    }

    #[test]
    fn closing_the_focused_pane_focuses_the_one_focused_before() {
        let (mut workspace, mut view, project) = setup();
        let a = workspace.project(project).unwrap().tabs[0].panes()[0].id;
        let b = workspace.split_pane(a, Axis::Horizontal).unwrap();
        let c = workspace.split_pane(b, Axis::Vertical).unwrap();
        for pane in [a, c, b] {
            view.focus_pane(&workspace, pane).unwrap();
        }
        for (closed, next) in [(b, c), (c, a)] {
            let before = workspace.clone();
            workspace.remove_pane(closed).unwrap();
            view.follow(&before, &workspace);
            assert_eq!(view.focused_pane(&workspace), Some(next));
        }
    }

    #[test]
    fn reveal_unfolds_and_prune_forgets() {
        let (mut workspace, mut view, project) = setup();
        view.set_all_expanded(&workspace, false);
        assert!(!view.is_expanded(project));
        let tab = workspace.add_tab(project, None).unwrap();
        view.reveal_tab(&workspace, tab).unwrap();
        assert!(view.is_expanded(project));

        view.set_expanded(&workspace, project, false).unwrap();
        let before = workspace.clone();
        workspace.remove_project(project).unwrap();
        view.follow(&before, &workspace);
        assert_eq!(view, View { panels: default_panels(), ..View::default() });
    }

    #[test]
    fn folders_are_remembered_while_something_is_in_them() {
        let (workspace, mut view, _) = setup();
        let inside = PathBuf::from("/tmp/demo/src");
        let outside = PathBuf::from("/elsewhere");
        view.set_folder_expanded(inside.clone(), true);
        view.set_folder_expanded(outside.clone(), true);
        view.prune(&workspace);
        assert!(view.is_folder_expanded(&inside, false));
        assert!(!view.is_folder_expanded(&outside, false));
        // The old name of the tools panel still reads.
        let old: Panel = serde_json::from_str(
            r#"{"kind": "details", "side": "right", "size": 30, "visible": false}"#,
        )
        .unwrap();
        assert_eq!(old.kind, PanelKind::Right);
    }

    #[test]
    fn hiding_hides_the_marked_projects_and_remembers_the_shown_one() {
        let (mut workspace, mut view, work) = setup();
        let personal = workspace.add_project(None, PathBuf::from("/tmp/personal"));
        let other = workspace.add_project(None, PathBuf::from("/tmp/other"));
        workspace.set_project_hideable(personal, true).unwrap();
        workspace.set_project_hideable(other, true).unwrap();
        view.select_project(&workspace, personal).unwrap();

        view.set_hiding(true);
        let shown: Vec<_> = view.visible_projects(&workspace).map(|p| p.id).collect();
        assert_eq!(shown, vec![work]);
        assert_eq!(view.hidden_count(&workspace), 2);
        // The shown project was hidden: the first one left shows instead.
        assert_eq!(view.active_project(&workspace).map(|p| p.id), Some(work));

        // Shown again, the one shown before is back.
        view.set_hiding(false);
        assert_eq!(view.active_project(&workspace).map(|p| p.id), Some(personal));
        assert_eq!(view.hidden_count(&workspace), 0);
    }

    #[test]
    fn selecting_a_hidden_project_shows_the_hidden_ones() {
        let (mut workspace, mut view, _) = setup();
        let personal = workspace.add_project(None, PathBuf::from("/tmp/personal"));
        workspace.set_project_hideable(personal, true).unwrap();
        view.set_hiding(true);
        let tab = workspace.project(personal).unwrap().tabs[0].id;
        view.select_tab(&workspace, tab).unwrap();
        assert!(!view.is_hiding());
        assert_eq!(view.active_project(&workspace).map(|p| p.id), Some(personal));
    }

    #[test]
    fn nothing_hides_while_every_project_is_marked() {
        let (mut workspace, mut view, work) = setup();
        workspace.set_project_hideable(work, true).unwrap();
        view.set_hiding(true);
        assert!(view.is_hiding());
        assert!(!view.hides(&workspace));
        assert_eq!(view.visible_projects(&workspace).count(), 1);
    }

    #[test]
    fn serializes_round_trip() {
        let (workspace, mut view, project) = setup();
        view.set_expanded(&workspace, project, false).unwrap();
        view.update_panel(PanelKind::Right, Some(true), Some(40));
        view.set_folder_expanded(PathBuf::from("/tmp/demo/src"), true);
        let json = serde_json::to_string(&view).unwrap();
        assert_eq!(serde_json::from_str::<View>(&json).unwrap(), view);
    }
}
