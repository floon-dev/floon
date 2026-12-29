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

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{
    Error, PaneId, PanelTab, PluginId, PluginView, Project, ProjectId, Result, Sidebars, Tab,
    TabId, Workspace,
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

impl PluginUse {
    fn plugin(&self) -> &PluginId {
        match self {
            Self::View(PluginView { plugin, .. }) | Self::Command { plugin, .. } => plugin,
        }
    }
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
///
/// It is read and written through [`Deserialize`] and [`Serialize`] below:
/// what is read is put right first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(remote = "Self")]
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
    /// Projects whose tabs are folded in the list of projects.
    #[serde(default)]
    collapsed: BTreeSet<ProjectId>,
    #[serde(default = "default_panels")]
    panels: Vec<Panel>,
    /// The sidebars the user opened beside a tab that wants all the room,
    /// see [`Pane::wide`](crate::Pane::wide): all others are folded there,
    /// and `panels` stays as it is beside any other tab.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    beside_wide: Vec<PanelKind>,
    /// The tool shown last. This and the plugin's panel are for older
    /// interfaces, which show one at a time: [`Self::sidebars`] says it all.
    #[serde(default)]
    tool: Tool,
    /// The plugin's panel shown last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plugin_panel: Option<PluginView>,
    #[serde(flatten)]
    sidebars: Sidebars,
    /// The tabs the sidebars showed when the user went from a project to
    /// another: they show again once the user is back.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    left_open: BTreeMap<ProjectId, Vec<PanelTab>>,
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
            beside_wide: Vec::new(),
            tool: Tool::default(),
            plugin_panel: None,
            sidebars: Sidebars::default(),
            left_open: BTreeMap::new(),
            plugin_uses: Vec::new(),
            folders: BTreeMap::new(),
            hiding: false,
            changes_by_folder: false,
        }
    }
}

impl Serialize for View {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for View {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let mut view = Self::deserialize(deserializer)?;
        view.put_right();
        Ok(view)
    }
}

/// Room for the names of the tabs it has at first, with all their buttons.
const RIGHT_SIZE: u16 = 38;
/// What it was before one of the names got longer.
const NARROWER_RIGHT_SIZE: u16 = 32;

fn default_panels() -> Vec<Panel> {
    vec![
        Panel { kind: PanelKind::Left, side: Side::Left, size: 28, visible: true },
        Panel { kind: PanelKind::Right, side: Side::Right, size: RIGHT_SIZE, visible: true },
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

    /// The sidebars as they are beside most tabs; [`Self::panels_now`] has
    /// them as they are beside the one that shows.
    #[must_use]
    pub fn panels(&self) -> &[Panel] {
        &self.panels
    }

    /// The sidebars as they are beside the tab that shows.
    pub fn panels_now(&self, workspace: &Workspace) -> impl Iterator<Item = Panel> {
        let wide = self.shows_wide(workspace);
        self.panels.iter().map(move |panel| {
            let beside = wide.then(|| self.beside_wide.contains(&panel.kind));
            Panel { visible: beside.unwrap_or(panel.visible), ..*panel }
        })
    }

    /// Whether a sidebar is open beside the tab that shows.
    #[must_use]
    pub fn is_open(&self, workspace: &Workspace, kind: PanelKind) -> bool {
        self.panels_now(workspace).any(|panel| panel.kind == kind && panel.visible)
    }

    /// Whether the tab that shows wants all the room there is.
    fn shows_wide(&self, workspace: &Workspace) -> bool {
        self.active_tab(workspace).is_some_and(Tab::is_wide)
    }

    #[must_use]
    pub fn panel(&self, kind: PanelKind) -> Option<&Panel> {
        self.panels.iter().find(|panel| panel.kind == kind)
    }

    /// The tabs of the sidebars, and which show.
    #[must_use]
    pub fn sidebars(&self) -> &Sidebars {
        &self.sidebars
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
        self.update_panel(self.sidebars.opens_in(&tab), Some(true), None);
        self.show_within_sidebar(tab);
    }

    /// Shows `tab` in the sidebar that has it, which stays hidden if it is.
    fn show_within_sidebar(&mut self, tab: PanelTab) {
        self.shown_last(&tab);
        self.sidebars.show(tab);
    }

    /// Shows a tool as older interfaces ask for it: of plugins the panel
    /// shown last. A hidden sidebar stays hidden.
    pub fn select_tool(&mut self, tool: Tool) {
        let own = PanelTab::OWN.into_iter().find(|tab| tab.tool() == Some(tool));
        let tab = own.or_else(|| self.plugin_panel.clone().map(PanelTab::Plugin));
        if let Some(tab) = tab {
            self.show_within_sidebar(tab);
        }
    }

    /// Shows a plugin's panel as older interfaces ask for it. A hidden
    /// sidebar stays hidden.
    pub fn select_plugin_panel(&mut self, panel: PluginView) {
        self.show_within_sidebar(PanelTab::Plugin(panel));
    }

    /// Tells older interfaces that `tab` shows.
    fn shown_last(&mut self, tab: &PanelTab) {
        self.tool = tab.tool().unwrap_or(self.tool);
        if let Some(panel) = tab.plugin() {
            self.plugin_panel = Some(panel.clone());
        }
    }

    /// Takes the tab of `tab` away, until it is shown again.
    pub fn hide_tab(&mut self, tab: &PanelTab) {
        let shows = |panel: &PanelKind| self.sidebars.shown_in(*panel) == Some(tab);
        let showed = PanelKind::ALL.into_iter().find(shows);
        let from = self.sidebars.sidebar_of(tab);
        self.sidebars.remove(tab);
        self.fold_if_empty(from);
        if tab.plugin().is_some() && tab.plugin() == self.plugin_panel.as_ref() {
            self.plugin_panel = None;
            if self.tool == Tool::Plugin {
                self.tool = Tool::default();
            }
        }
        if let Some(next) = showed.and_then(|panel| self.sidebars.shown_in(panel)).cloned() {
            self.shown_last(&next);
        }
    }

    /// Moves `tab` to a sidebar, before another one there or behind all.
    /// From elsewhere, it shows there, and so does the sidebar.
    pub fn move_tab(&mut self, tab: &PanelTab, to: PanelKind, before: Option<&PanelTab>) {
        let from = self.sidebars.sidebar_of(tab);
        self.sidebars.put(tab, to, before);
        if from != Some(to) {
            self.shown_last(tab);
            self.update_panel(to, Some(true), None);
            self.fold_if_empty(from);
        }
    }

    /// Hides a sidebar that has no tabs. It can be opened all the same.
    fn fold_if_empty(&mut self, panel: Option<PanelKind>) {
        if let Some(panel) = panel.filter(|panel| self.sidebars.tabs_in(*panel).is_empty()) {
            self.update_panel(panel, Some(false), None);
        }
    }

    /// Hides the sidebars without tabs, as floon starts: one opened to put
    /// something there is not in the way the next time.
    pub fn fold_empty_sidebars(&mut self) {
        for panel in PanelKind::ALL {
            self.fold_if_empty(Some(panel));
        }
    }

    /// Whether it says anything of plugins.
    #[must_use]
    pub fn names_plugins(&self) -> bool {
        self.plugin_panel.is_some() || !self.plugin_uses.is_empty() || self.sidebars.have_plugins()
    }

    /// Forgets the tabs of the plugins that are `gone`, and what was used
    /// of them.
    pub fn forget_plugins(&mut self, gone: impl Fn(&PluginId) -> bool) {
        let tabs = PanelKind::ALL.into_iter().flat_map(|panel| self.sidebars.tabs_in(panel).iter());
        let tabs = tabs.filter(|tab| tab.plugin().is_some_and(|view| gone(&view.plugin)));
        for tab in tabs.cloned().collect::<Vec<_>>() {
            self.hide_tab(&tab);
        }
        self.plugin_panel.take_if(|view| gone(&view.plugin));
        self.plugin_uses.retain(|used| !gone(used.plugin()));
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
        self.go_to(workspace, id);
        Ok(())
    }

    /// Shows `project`, with the tabs in the sidebars it was left with; one
    /// not seen before keeps those that show.
    fn go_to(&mut self, workspace: &Workspace, project: ProjectId) {
        let from = self.active_project(workspace).map(|project| project.id);
        self.active_project = Some(project);
        if from == Some(project) {
            return;
        }
        if let Some(from) = from {
            self.left_open.insert(from, self.sidebars.shown().cloned().collect());
        }
        self.show_left_open(project);
    }

    /// Shows the tabs `project` was left with, those that are still there.
    /// The projects stay where they show: the user goes through them.
    fn show_left_open(&mut self, project: ProjectId) {
        for tab in self.left_open.get(&project).cloned().unwrap_or_default() {
            let shown = self.sidebars.sidebar_of(&tab).map(|panel| self.sidebars.shown_in(panel));
            if shown.is_some_and(|shown| shown != Some(&PanelTab::Projects)) {
                self.show_within_sidebar(tab);
            }
        }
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
        self.go_to(workspace, project.id);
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
        self.go_to(workspace, project.id);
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
    /// project, and its project's tabs in the list of projects. For jumping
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

    /// Makes a change to the sidebars as they are beside the tab that shows.
    /// Beside one that wants all the room, what opens or folds does so only
    /// there: beside the others they stay as the user left them.
    pub fn change_sidebars(&mut self, workspace: &Workspace, change: impl FnOnce(&mut Self)) {
        if !self.shows_wide(workspace) {
            return change(self);
        }
        let elsewhere = self.panels.clone();
        self.panels = self.panels_now(workspace).collect();
        change(self);
        let open = self.panels.iter().filter(|panel| panel.visible);
        self.beside_wide = open.map(|panel| panel.kind).collect();
        for (panel, elsewhere) in self.panels.iter_mut().zip(elsewhere) {
            // One that lost its last tab folds everywhere.
            let has_tabs = !self.sidebars.tabs_in(panel.kind).is_empty();
            panel.visible = elsewhere.visible && has_tabs;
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
            if let Some(project) = self.active_project {
                self.show_left_open(project);
            }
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

    /// Forgets what no longer exists in `workspace`.
    pub fn prune(&mut self, workspace: &Workspace) {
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
        self.left_open.retain(|project, _| workspace.project(*project).is_some());
        if !workspace.panes().any(|pane| pane.wide) {
            self.beside_wide.clear();
        }
        // Folders are remembered while a project or a terminal is in them.
        let places: Vec<&Path> = workspace
            .projects
            .iter()
            .map(|project| project.root.as_path())
            .chain(workspace.panes().map(|pane| pane.cwd.as_path()))
            .collect();
        self.folders.retain(|folder, _| places.iter().any(|place| folder.starts_with(place)));
    }
}

impl View {
    /// Puts right what was read: restores the panels and tabs a hand-edited
    /// file lost, and where an older floon wrote it, shows the tool it did.
    fn put_right(&mut self) {
        for panel in default_panels() {
            if self.panel(panel.kind).is_none() {
                self.panels.push(panel);
            }
        }
        for panel in &mut self.panels {
            if panel.kind == PanelKind::Right && panel.size == NARROWER_RIGHT_SIZE {
                panel.size = RIGHT_SIZE;
            }
        }
        if self.sidebars.are_unknown() {
            self.sidebars = Sidebars::default();
            self.select_tool(self.tool);
        }
        self.sidebars.repair();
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
        // The old name of the right sidebar still reads.
        let old: Panel = serde_json::from_str(
            r#"{"kind": "details", "side": "right", "size": 30, "visible": false}"#,
        )
        .unwrap();
        assert_eq!(old.kind, PanelKind::Right);
    }

    #[test]
    fn a_right_sidebar_nobody_resized_has_room_for_its_tabs() {
        let read = |size: u16| {
            let mut view = View::default();
            view.panels.iter_mut().find(|p| p.kind == PanelKind::Right).unwrap().size = size;
            let view: View = serde_json::from_str(&serde_json::to_string(&view).unwrap()).unwrap();
            view.panel(PanelKind::Right).unwrap().size
        };
        assert_eq!([NARROWER_RIGHT_SIZE, 30, 42].map(read), [RIGHT_SIZE, 30, 42]);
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
