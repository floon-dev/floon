//! What the engine published, and the questions every user interface asks
//! of it: what is shown, what a pane is doing, what to call it, which agents
//! wait for the user, and which saved sessions can be continued.
//!
//! The answers are data, not wording: how to put them is up to each
//! interface.

use model::{Body, PaneId, Project, ProjectId, Tab, Target, View, Workspace};

use serde::{Deserialize, Serialize};

use crate::{
    Activity, AgentActivity, AgentSession, AgentSessions, AgentState, Overview, PaneActivity,
    overview::Summary,
};

/// The engine's state at one moment, as a user interface received it.
#[derive(Debug, Clone, Copy)]
pub struct Snapshot<'a> {
    pub workspace: &'a Workspace,
    /// How this interface looks at the workspace.
    pub view: &'a View,
    pub activity: &'a Activity,
    /// Saved agent sessions, which can be continued.
    pub sessions: &'a AgentSessions,
}

/// What a pane (or the most urgent pane of a tab) is doing, from the least
/// to the most urgent.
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
pub enum Status {
    /// Only the shell runs.
    Idle,
    /// An agent is done with its turn and asks nothing.
    Ready,
    /// Some program runs.
    Running,
    /// An agent works on its own.
    Working,
    /// An agent asks the user something.
    NeedsInput,
}

impl Status {
    /// The status of a pane doing `activity`.
    #[must_use]
    pub fn of(activity: Option<&PaneActivity>) -> Self {
        match activity {
            Some(PaneActivity { agent: Some(agent), .. }) => match agent.state {
                AgentState::Idle => Self::Ready,
                AgentState::Working => Self::Working,
                AgentState::NeedsInput => Self::NeedsInput,
            },
            Some(activity) if activity.busy => Self::Running,
            _ => Self::Idle,
        }
    }
}

impl<'a> Snapshot<'a> {
    /// What the receiver shows, worked out, for interfaces that do not
    /// ask a snapshot themselves.
    #[must_use]
    pub fn overview(&self) -> Overview {
        let workspace = self.workspace;
        let panes = workspace
            .panes()
            .map(|pane| {
                (pane.id, Summary::new(self.pane_status(pane.id), self.pane_label(pane.id)))
            })
            .collect();
        let tabs = workspace
            .projects
            .iter()
            .flat_map(|project| &project.tabs)
            .map(|tab| (tab.id, Summary::new(self.tab_status(tab), self.tab_label(tab))))
            .collect();
        Overview {
            panes,
            tabs,
            waiting: self.panes_with(Status::NeedsInput),
            working: self.panes_with(Status::Working),
            projects: self.view.visible_projects(workspace).map(|project| project.id).collect(),
            hidden: self.view.hidden_count(workspace),
        }
    }

    // ---- what is shown -------------------------------------------------

    #[must_use]
    pub fn active_project(&self) -> Option<&'a Project> {
        self.view.active_project(self.workspace)
    }

    #[must_use]
    pub fn active_tab(&self) -> Option<&'a Tab> {
        self.view.active_tab(self.workspace)
    }

    /// The pane that receives keyboard input.
    #[must_use]
    pub fn focused_pane(&self) -> Option<PaneId> {
        self.view.focused_pane(self.workspace)
    }

    /// The folders a file browser shows for the active tab: those of its
    /// terminals, in reading order, each once; one inside another is shown
    /// within it.
    #[must_use]
    pub fn file_roots(&self) -> Vec<std::path::PathBuf> {
        let Some(tab) = self.active_tab() else { return Vec::new() };
        let Some(layout) = tab.layout() else { return Vec::new() };
        let folders: Vec<&std::path::Path> = layout
            .panes()
            .into_iter()
            .filter_map(|pane| tab.pane(pane))
            .map(|pane| pane.cwd.as_path())
            .collect();
        let mut roots: Vec<std::path::PathBuf> = Vec::new();
        for folder in &folders {
            let inside_another =
                folders.iter().any(|other| other != folder && folder.starts_with(other));
            if !inside_another && !roots.iter().any(|root| root == folder) {
                roots.push(folder.to_path_buf());
            }
        }
        roots
    }

    // ---- what panes do -------------------------------------------------

    #[must_use]
    pub fn pane_activity(&self, pane: PaneId) -> Option<&'a PaneActivity> {
        self.activity.pane(pane)
    }

    #[must_use]
    pub fn pane_status(&self, pane: PaneId) -> Status {
        Status::of(self.pane_activity(pane))
    }

    /// The most urgent status of the tab's panes.
    #[must_use]
    pub fn tab_status(&self, tab: &Tab) -> Status {
        tab.panes().iter().map(|pane| self.pane_status(pane.id)).max().unwrap_or(Status::Idle)
    }

    /// The panes with `status`, in the order the workspace lists them,
    /// of the projects shown: what hidden projects do is not counted, nor
    /// told, until they show again.
    #[must_use]
    pub fn panes_with(&self, status: Status) -> Vec<PaneId> {
        self.view
            .visible_projects(self.workspace)
            .flat_map(|project| &project.tabs)
            .flat_map(Tab::panes)
            .map(|pane| pane.id)
            .filter(|p| self.pane_status(*p) == status)
            .collect()
    }

    /// Name shown for a pane: the user's name, else the title of the agent's
    /// session, the agent or the program; for a shell waiting for input,
    /// the folder it is in.
    #[must_use]
    pub fn pane_label(&self, pane: PaneId) -> String {
        let custom = self.workspace.find_pane(pane).and_then(|(_, _, p)| p.name.clone());
        let activity = self.pane_activity(pane);
        let agent = activity.and_then(|a| a.agent.as_ref());
        let busy = activity.filter(|a| a.busy).map(|a| a.program.clone());
        custom
            .or_else(|| agent.and_then(|agent| self.session_title(pane, agent)))
            .or_else(|| agent.map(|agent| agent.kind.name().to_owned()))
            .or(busy)
            .or_else(|| self.pane_folder(pane))
            .or_else(|| activity.map(|a| a.program.clone()))
            .filter(|label| !label.is_empty())
            .unwrap_or_else(|| "shell".to_owned())
    }

    /// Name shown for a tab: the user's name, else its sheet's or page's,
    /// else its focused pane's label.
    #[must_use]
    pub fn tab_label(&self, tab: &Tab) -> String {
        let label = || match &tab.body {
            Body::Sheet { sheet } => sheet.label().to_owned(),
            Body::Page { page } => page.title.clone(),
            Body::Terminals { .. } => {
                self.view.focused_in(tab).map(|pane| self.pane_label(pane)).unwrap_or_default()
            }
        };
        tab.name.clone().unwrap_or_else(label)
    }

    /// The name the user gave, which renaming starts from; derived labels
    /// are not names. Projects always have one.
    #[must_use]
    pub fn custom_name(&self, target: Target) -> Option<String> {
        match target {
            Target::Project(id) => self.workspace.project(id).map(|p| p.name.clone()),
            Target::Tab(id) => self.workspace.find_tab(id).and_then(|(_, tab)| tab.name.clone()),
            Target::Pane(id) => self.workspace.find_pane(id).and_then(|(_, _, p)| p.name.clone()),
        }
    }

    /// Whether some program runs in `pane` besides its shell.
    #[must_use]
    pub fn pane_busy(&self, pane: PaneId) -> bool {
        self.pane_activity(pane).is_some_and(|activity| activity.busy)
    }

    /// Whether quitting would interrupt the pane's program: one other
    /// than the shell runs, but not an agent that is idle, whose session
    /// continues when floon starts again.
    #[must_use]
    pub fn pane_interrupted_by_quit(&self, pane: PaneId) -> bool {
        self.pane_activity(pane).is_some_and(|activity| {
            activity.busy
                && !activity.agent.as_ref().is_some_and(|agent| agent.state == AgentState::Idle)
        })
    }

    /// The git branch of a project's folder.
    #[must_use]
    pub fn project_branch(&self, project: ProjectId) -> Option<&'a str> {
        self.activity.branches.get(&project).map(String::as_str)
    }

    /// The git branch of a tab's focused terminal, where it differs from
    /// its project's.
    #[must_use]
    pub fn tab_branch(&self, project: &Project, tab: &Tab) -> Option<&'a str> {
        let branch = self.pane_activity(self.view.focused_in(tab)?)?.branch.as_deref()?;
        (self.project_branch(project.id) != Some(branch)).then_some(branch)
    }

    /// The name of a pane's folder, if it is not its project's.
    /// The name of the folder a pane is in, without the path to it.
    fn pane_folder(&self, pane: PaneId) -> Option<String> {
        let (_, _, pane) = self.workspace.find_pane(pane)?;
        let name = pane.cwd.file_name().unwrap_or(pane.cwd.as_os_str());
        Some(name.to_string_lossy().into_owned())
    }

    /// Title of the session the agent in `pane` works on.
    fn session_title(&self, pane: PaneId, agent: &AgentActivity) -> Option<String> {
        let (project, _, _) = self.workspace.find_pane(pane)?;
        let session = self.sessions.find(project.id, agent.kind, agent.session.as_deref()?)?;
        Some(session.title.clone())
    }

    /// The agents running in `folder` or below, e.g. in a repository
    /// whose files are about to change; each kind once.
    #[must_use]
    pub fn agents_in(&self, folder: &std::path::Path) -> Vec<crate::AgentKind> {
        let mut agents = Vec::new();
        for pane in self.workspace.panes().filter(|pane| pane.cwd.starts_with(folder)) {
            if let Some(agent) = self.pane_activity(pane.id).and_then(|a| a.agent.as_ref())
                && !agents.contains(&agent.kind)
            {
                agents.push(agent.kind);
            }
        }
        agents
    }

    // ---- saved sessions ------------------------------------------------

    /// The pane where `session` is open.
    #[must_use]
    pub fn pane_of(&self, session: &AgentSession) -> Option<PaneId> {
        self.activity.pane_with_session(session.agent, &session.id)
    }

    /// Whether `project`'s folder does not exist: its new terminals start
    /// in the home folder.
    #[must_use]
    pub fn folder_missing(&self, project: ProjectId) -> bool {
        self.activity.missing.contains(&project)
    }

    /// Whether a new tab of `project` can start an agent or continue a
    /// saved session.
    #[must_use]
    pub fn offers_agents(&self, project: ProjectId) -> bool {
        !self.sessions.installed.is_empty() || !self.sessions.of(project).is_empty()
    }

    /// The saved sessions of `project` that are not open, most recent
    /// first.
    pub fn resumable(&self, project: ProjectId) -> impl Iterator<Item = &'a AgentSession> {
        let snapshot = *self;
        self.sessions.of(project).iter().filter(move |s| snapshot.pane_of(s).is_none())
    }

    /// The saved sessions of `project` that match every word of `query` in
    /// their title, branch or agent, most recent first.
    pub fn search(
        &self,
        project: ProjectId,
        query: &str,
    ) -> impl Iterator<Item = &'a AgentSession> + use<'a> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        self.sessions.of(project).iter().filter(move |session| {
            let text = format!(
                "{} {} {}",
                session.title,
                session.branch.as_deref().unwrap_or_default(),
                session.agent.name()
            )
            .to_lowercase();
            words.iter().all(|word| text.contains(word.as_str()))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::AgentKind;

    fn session(id: &str, title: &str) -> AgentSession {
        AgentSession {
            agent: AgentKind::ClaudeCode,
            id: id.into(),
            title: title.into(),
            cwd: "/src".into(),
            branch: Some("main".into()),
            updated: 0,
            size: 0,
        }
    }

    #[test]
    fn agents_of_hidden_projects_are_not_counted_until_they_show() {
        let mut workspace = Workspace::default();
        let work = workspace.add_project(None, "/work".into());
        let personal = workspace.add_project(None, "/personal".into());
        workspace.set_project_hideable(personal, true).unwrap();
        let first = |project| workspace.project(project).unwrap().tabs[0].first_pane().unwrap();
        let (at_work, at_home) = (first(work), first(personal));
        let asking = PaneActivity {
            agent: Some(AgentActivity {
                kind: AgentKind::ClaudeCode,
                state: AgentState::NeedsInput,
                session: None,
                question: None,
            }),
            ..PaneActivity::default()
        };
        let activity = Activity {
            panes: HashMap::from([(at_work, asking.clone()), (at_home, asking)]),
            ..Activity::default()
        };
        let mut view = View::default();
        let sessions = AgentSessions::default();
        let waiting = |view: &View| {
            Snapshot { workspace: &workspace, view, activity: &activity, sessions: &sessions }
                .panes_with(Status::NeedsInput)
        };
        assert_eq!(waiting(&view), vec![at_work, at_home]);
        view.set_hiding(true);
        assert_eq!(waiting(&view), vec![at_work]);
    }

    #[test]
    fn quitting_interrupts_programs_and_agents_at_work_but_not_idle_agents() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, "/src".into());
        let pane = workspace.project(project).unwrap().tabs[0].first_pane().unwrap();
        let view = View::default();
        let sessions = AgentSessions::default();
        let interrupted = |activity: Option<PaneActivity>| {
            let activity = Activity {
                panes: activity.into_iter().map(|activity| (pane, activity)).collect(),
                ..Activity::default()
            };
            Snapshot {
                workspace: &workspace,
                view: &view,
                activity: &activity,
                sessions: &sessions,
            }
            .pane_interrupted_by_quit(pane)
        };
        let agent = |state| PaneActivity {
            program: "claude".into(),
            busy: true,
            agent: Some(AgentActivity {
                kind: AgentKind::ClaudeCode,
                state,
                session: Some("abc".into()),
                question: None,
            }),
            branch: None,
        };
        assert!(!interrupted(None));
        assert!(!interrupted(Some(PaneActivity {
            program: "bash".into(),
            ..PaneActivity::default()
        })));
        assert!(interrupted(Some(PaneActivity {
            program: "top".into(),
            busy: true,
            ..PaneActivity::default()
        })));
        assert!(!interrupted(Some(agent(AgentState::Idle))));
        assert!(interrupted(Some(agent(AgentState::Working))));
        assert!(interrupted(Some(agent(AgentState::NeedsInput))));
    }

    #[test]
    fn labels_and_statuses_follow_the_agents() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(None, "/src".into());
        let pane = workspace.project(project).unwrap().tabs[0].first_pane().unwrap();
        let agent = AgentActivity {
            kind: AgentKind::ClaudeCode,
            state: AgentState::NeedsInput,
            session: Some("a".into()),
            question: None,
        };
        let activity = Activity {
            panes: HashMap::from([(
                pane,
                PaneActivity {
                    program: "claude".into(),
                    busy: true,
                    agent: Some(agent),
                    ..PaneActivity::default()
                },
            )]),
            ..Activity::default()
        };
        let mut sessions = AgentSessions::default();
        sessions.projects.insert(project, vec![session("a", "Fix login"), session("b", "Docs")]);
        let view = View::default();
        let snapshot = Snapshot {
            workspace: &workspace,
            view: &view,
            activity: &activity,
            sessions: &sessions,
        };

        assert_eq!(snapshot.focused_pane(), Some(pane));
        assert_eq!(snapshot.pane_status(pane), Status::NeedsInput);
        assert!(snapshot.pane_busy(pane));
        assert_eq!(snapshot.panes_with(Status::NeedsInput), vec![pane]);
        assert_eq!(snapshot.pane_label(pane), "Fix login");
        // A shell waiting for input is named after its folder.
        let idle = Activity::default();
        assert_eq!(Snapshot { activity: &idle, ..snapshot }.pane_label(pane), "src");
        assert_eq!(snapshot.custom_name(Target::Pane(pane)), None);
        let resumable: Vec<&str> = snapshot.resumable(project).map(|s| s.id.as_str()).collect();
        assert_eq!(resumable, ["b"]);
        assert_eq!(snapshot.search(project, "LOGIN main").count(), 1);
        assert_eq!(snapshot.search(project, "login docs").count(), 0);
        // The agent runs in its project's folder, not elsewhere.
        assert_eq!(snapshot.agents_in(std::path::Path::new("/src")), [AgentKind::ClaudeCode]);
        assert_eq!(snapshot.agents_in(std::path::Path::new("/src/app")), []);
        assert_eq!(snapshot.agents_in(std::path::Path::new("/srcs")), []);
    }
}
