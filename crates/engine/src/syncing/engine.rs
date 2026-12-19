//! The engine's side of session sync: the interface's sync commands, the
//! turns agents finish, sessions that sync by default, a continued
//! version opening in a tab, and telling floon's own interface what
//! syncs. Which session runs where is the engine's; the syncing itself is
//! the [`Syncer`](super::Syncer)'s.

use std::{path::PathBuf, sync::Arc, time::Instant};

use model::{AgentKind, PaneId, ProjectId};
use protocol::{Activity, AgentActivity, AgentState, Command, ErrorCode, Event, Launch};

use super::Continued;
use crate::{ClientId, ClientKind, Engine, Route};

/// Who asked to continue a version, and the project whose tab it opens
/// in: kept by the engine until the continue ends.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Continuing {
    pub route: Route,
    pub project: ProjectId,
}

/// An agent session running in a pane, as sync needs it.
struct PaneSession {
    agent: AgentKind,
    id: String,
    /// Its project's folder.
    folder: PathBuf,
    title: Option<String>,
}

impl Engine {
    /// Carries out a sync command of the interface.
    pub(crate) fn sync_command(&mut self, route: Route, command: Command) {
        match command {
            Command::SetSync { pane, mode } => match self.pane_session(pane) {
                Ok(PaneSession { agent, id, folder, title }) => {
                    self.syncer.set(agent, &id, folder, title, mode);
                }
                Err(why) => self.answer_error(route, ErrorCode::NoAgent, why.to_owned()),
            },
            Command::SyncNow { pane } => match self.pane_session(pane) {
                Ok(PaneSession { agent, id, folder, title }) => {
                    self.syncer.sync_now(agent, &id, folder, title);
                }
                Err(why) => self.answer_error(route, ErrorCode::NoAgent, why.to_owned()),
            },
            Command::ListSynced => {
                let folders = self.project_folders().into_iter().map(|(_, folder)| folder);
                self.syncer.list(folders);
            }
            Command::ContinueSynced { project, version } => {
                let Some(folder) = self.workspace.project(project).map(|p| p.root.clone()) else {
                    let why = "No such project".to_owned();
                    return self.answer_error(route, ErrorCode::NotFound, why);
                };
                match self.syncer.take(&version, folder) {
                    Ok(ticket) => {
                        self.continuing.insert(ticket, Continuing { route, project });
                    }
                    Err(why) => self.answer_error(route, ErrorCode::CannotStart, why.to_string()),
                }
            }
            _ => {}
        }
        self.publish_sync();
    }

    /// Tells sync of the turns agents finished since `before`: a pane's
    /// agent worked on a session and now doesn't, as it is done, asks
    /// something, or ended. One that ended is as a pane closed: its
    /// syncs go at once.
    pub(crate) fn sync_turns(&mut self, before: &Activity) {
        for (pane, was) in &before.panes {
            let Some(AgentActivity { kind, session: Some(id), state, .. }) = &was.agent else {
                continue;
            };
            let now = self.activity.pane(*pane).and_then(|pane| pane.agent.as_ref());
            let same = now.filter(|now| now.kind == *kind && now.session.as_ref() == Some(id));
            let finished = *state == AgentState::Working
                && same.is_none_or(|now| now.state != AgentState::Working);
            if finished && let Some((project, ..)) = self.workspace.find_pane(*pane) {
                let title = self.session_title(project.id, *kind, id);
                self.syncer.turn_finished(*kind, id, project.root.clone(), title);
            }
            if same.is_none() {
                self.syncer.closed(*kind, id);
            }
        }
    }

    /// The sessions running in projects whose sessions sync, which were
    /// never set on their own, start to sync.
    fn sync_by_default(&mut self, now: Instant) {
        for project in self.workspace.projects.iter().filter(|project| project.sync.is_on()) {
            for pane in project.tabs.iter().flat_map(model::Tab::panes) {
                let agent = self.activity.pane(pane.id).and_then(|pane| pane.agent.as_ref());
                if let Some(AgentActivity { kind, session: Some(id), .. }) = agent {
                    let title = self.session_title(project.id, *kind, id);
                    self.syncer.sync_by_default(*kind, id, &project.root, title, now);
                }
            }
        }
    }

    /// Takes what became of a continue: the session opens in a new tab of
    /// its project, or the client that asked is told why not.
    pub(crate) fn on_continued(&mut self, continued: Continued) {
        match continued {
            Continued::Ready { ticket, agent, agent_session, folder } => {
                let Some(Continuing { route, project }) = self.continuing.remove(&ticket) else {
                    return;
                };
                let launch = Launch::Resume { agent, id: agent_session };
                self.launch(route, project, &launch, Some(folder));
                // Listed among the saved sessions from now on.
                self.scan();
            }
            Continued::Failed { ticket, why } => {
                if let Some(continuing) = self.continuing.remove(&ticket) {
                    self.answer_error(continuing.route, ErrorCode::CannotStart, why.to_string());
                }
            }
        }
    }

    /// Tells floon's own interfaces what syncs, if it changed.
    pub(crate) fn publish_sync(&mut self) {
        let projects = self.project_folders();
        let activity = &self.activity;
        let state = self
            .syncer
            .state(&projects, |agent, id| activity.pane_with_session(agent, id).is_some());
        if state != *self.sync_state {
            self.sync_state = Arc::new(state);
            for client in self.local_clients() {
                self.clients.to(client, Event::Sync { sync: Arc::clone(&self.sync_state) });
            }
        }
    }

    /// Tells `client` what syncs, if it is floon's own interface.
    pub(crate) fn tell_sync(&self, client: ClientId) {
        if self.local_clients().contains(&client) {
            self.clients.to(client, Event::Sync { sync: Arc::clone(&self.sync_state) });
        }
    }

    /// What is due of syncing: pushes, and listing the projects' versions.
    pub(crate) fn sync_tick(&mut self) {
        let now = Instant::now();
        let folders = self.project_folders().into_iter().map(|(_, folder)| folder);
        self.syncer.tick(now, folders);
        self.sync_by_default(now);
        self.publish_sync();
    }

    /// floon's own interfaces: sync is theirs, until the app shows it.
    fn local_clients(&self) -> Vec<ClientId> {
        self.clients
            .iter()
            .filter(|(_, viewer)| viewer.kind == ClientKind::Local)
            .map(|(id, _)| id)
            .collect()
    }

    /// Each project, with its folder.
    fn project_folders(&self) -> Vec<(ProjectId, PathBuf)> {
        self.workspace.projects.iter().map(|project| (project.id, project.root.clone())).collect()
    }

    /// The agent session in `pane`.
    fn pane_session(&self, pane: PaneId) -> Result<PaneSession, &'static str> {
        let agent = self.activity.pane(pane).and_then(|pane| pane.agent.as_ref());
        let Some(AgentActivity { kind, session: Some(id), .. }) = agent else {
            return Err("No agent session runs there");
        };
        let (project, ..) = self.workspace.find_pane(pane).ok_or("No such terminal")?;
        Ok(PaneSession {
            agent: *kind,
            id: id.clone(),
            folder: project.root.clone(),
            title: self.session_title(project.id, *kind, id),
        })
    }

    /// The title of the session `id` of `agent`, in `project`.
    fn session_title(&self, project: ProjectId, agent: AgentKind, id: &str) -> Option<String> {
        self.agent_sessions.find(project, agent, id).map(|session| session.title.clone())
    }
}
