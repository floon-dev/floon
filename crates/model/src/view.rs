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
    AreaHeight, Arrangement, Error, PaneId, Panel, PanelPlace, PluginId, PluginView, Project,
    ProjectId, Result, SidebarSide, Sidebars, Tab, TabId, Workspace, panels::Shown,
};

/// A direction on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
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

/// One user interface's view of a [`Workspace`].
///
/// It refers to the workspace by id only, so it never contradicts it:
/// whatever it names that no longer exists is ignored, and a tab without a
/// chosen pane focuses its first one.
///
/// It is read and written through [`Deserialize`] and [`Serialize`] below:
/// what is read is put right first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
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
    #[serde(default)]
    sidebars: Sidebars,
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

impl Serialize for View {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for View {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let mut view = Self::deserialize(deserializer)?;
        view.sidebars.repair();
        Ok(view)
    }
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

    /// What is shown, as far as the sidebars go by it.
    fn shown(&self, workspace: &Workspace) -> Shown {
        let project = self.active_project(workspace);
        let tab = project.and_then(|project| self.active_tab_of(project));
        Shown { project: project.map(|project| project.id), wide: tab.is_some_and(Tab::is_wide) }
    }

    /// The panels of the sidebars in the project shown.
    #[must_use]
    pub fn arrangement(&self, workspace: &Workspace) -> &Arrangement {
        self.sidebars.of(self.shown(workspace))
    }

    /// Whether a sidebar is open beside the tab that shows.
    #[must_use]
    pub fn is_open(&self, workspace: &Workspace, side: SidebarSide) -> bool {
        self.sidebars.is_open(self.shown(workspace), side)
    }

    /// The columns of a sidebar.
    #[must_use]
    pub fn sidebar_width(&self, side: SidebarSide) -> u16 {
        self.sidebars.width(side)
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

    /// Opens a panel, or moves it, and shows its sidebar; see
    /// [`Arrangement::open`].
    pub fn open_panel(&mut self, workspace: &Workspace, panel: Panel, place: Option<PanelPlace>) {
        self.sidebars.change(self.shown(workspace), |now| now.open(panel, place));
    }

    /// Closes a panel, and its area if it was the only one there.
    pub fn close_panel(&mut self, workspace: &Workspace, panel: &Panel) {
        self.sidebars.change(self.shown(workspace), |now| now.close(panel));
    }

    /// Makes the areas of some panels as high as `areas` says.
    pub fn resize_panels(&mut self, workspace: &Workspace, areas: &[AreaHeight]) {
        self.sidebars.change(self.shown(workspace), |now| now.resize(areas));
    }

    /// Gives every project the panels that show now.
    pub fn use_panels_everywhere(&mut self, workspace: &Workspace) {
        let projects = workspace.projects.iter().map(|project| project.id);
        self.sidebars.use_everywhere(self.shown(workspace), projects);
    }

    /// Gives the other projects back the panels they had before that.
    pub fn bring_back_panels(&mut self, workspace: &Workspace) {
        self.sidebars.bring_back(self.shown(workspace));
    }

    /// Shows a sidebar, or folds it.
    pub fn set_sidebar_open(&mut self, workspace: &Workspace, side: SidebarSide, open: bool) {
        self.sidebars.change(self.shown(workspace), |now| now.set_open(side, open));
    }

    /// Makes a sidebar as wide as `width`, within reason, in every project.
    pub fn set_sidebar_width(&mut self, side: SidebarSide, width: u16) {
        self.sidebars.set_width(side, width);
    }

    /// Folds the sidebars that have no panels, as floon starts.
    pub fn fold_empty_sidebars(&mut self) {
        self.sidebars.fold_empty();
    }

    /// Whether it says anything of plugins.
    #[must_use]
    pub fn names_plugins(&self) -> bool {
        !self.plugin_uses.is_empty() || self.sidebars.have_plugins()
    }

    /// Closes the panels of plugins that are `gone`, and forgets what was
    /// used of them.
    pub fn forget_plugins(&mut self, gone: impl Fn(&PluginId) -> bool) {
        self.sidebars.forget_plugins(&gone);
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

    /// Shows `project`, with its sidebars as the user left them there.
    fn go_to(&mut self, workspace: &Workspace, project: ProjectId) {
        let from = self.active_project(workspace).map(|project| project.id);
        self.active_project = Some(project);
        if from != Some(project) {
            self.sidebars.go(from, project);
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
        let any_wide = workspace.panes().any(|pane| pane.wide);
        self.sidebars.prune(|project| workspace.project(project).is_some(), any_wide);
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
        assert_eq!(view, View::default());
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
        view.set_sidebar_width(SidebarSide::Right, 40);
        view.close_panel(&workspace, &Panel::Files);
        view.set_folder_expanded(PathBuf::from("/tmp/demo/src"), true);
        let json = serde_json::to_string(&view).unwrap();
        assert_eq!(serde_json::from_str::<View>(&json).unwrap(), view);
    }
}
