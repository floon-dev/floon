//! The engine's side of session sync: the interface's sync commands,
//! sessions that sync by default, a continued version opening in a tab,
//! and telling floon's own interface what syncs. The syncing itself is
//! [`crate::syncing`]'s.

use std::{path::PathBuf, sync::Arc, time::Instant};

use model::{AgentKind, PaneId, ProjectId};
use protocol::{AgentActivity, Command, ErrorCode, Event, Launch};

use crate::{
    ClientId, ClientKind, Engine, Route,
    syncing::{Continued, Continuing},
};

impl Engine {
    /// Carries out a sync command of the interface.
    pub(crate) fn sync_command(&mut self, route: Route, command: Command) {
        match command {
            Command::SetSync { pane, on } => match self.pane_session(pane) {
                Ok((kind, id, folder)) => {
                    let title = self.session_title(pane, kind, &id);
                    self.syncer.set(kind, &id, folder, title, on);
                }
                Err(why) => self.answer_error(route, ErrorCode::NoAgent, why),
            },
            Command::SyncNow { pane } => match self.pane_session(pane) {
                Ok((kind, id, folder)) => {
                    let title = self.session_title(pane, kind, &id);
                    self.syncer.sync_now(kind, &id, folder, title);
                }
                Err(why) => self.answer_error(route, ErrorCode::NoAgent, why),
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
                let continuing = Continuing { route, project };
                if let Err(why) = self.syncer.take(&version, folder, continuing) {
                    self.answer_error(route, ErrorCode::CannotStart, why);
                }
            }
            _ => {}
        }
        self.publish_sync();
    }

    /// The sessions running in projects whose sessions sync, which were
    /// never set on their own, start to sync.
    pub(crate) fn sync_by_default(&mut self) {
        for project in self.workspace.projects.iter().filter(|project| project.sync) {
            for pane in project.tabs.iter().flat_map(|tab| &tab.panes) {
                let agent = self.activity.pane(pane.id).and_then(|pane| pane.agent.as_ref());
                if let Some(AgentActivity { kind, session: Some(id), .. }) = agent {
                    let title = self.agent_sessions.find(project.id, *kind, id);
                    let title = title.map(|session| session.title.clone());
                    self.syncer.sync_by_default(*kind, id, &project.root, title);
                }
            }
        }
    }

    /// Takes what became of a continue: the session opens in a new tab of
    /// its project, or the client that asked is told why not.
    pub(crate) fn on_continued(&mut self, continued: Continued) {
        match continued {
            Continued::Ready { continuing, agent, agent_session, folder } => {
                let Continuing { route, project } = continuing;
                let launch = Launch::Resume { agent, id: agent_session };
                self.launch(route, project, &launch, Some(folder));
                // Listed among the saved sessions from now on.
                self.scan();
            }
            Continued::Failed { continuing, why } => {
                self.answer_error(continuing.route, ErrorCode::CannotStart, why);
            }
        }
    }

    /// Tells floon's own interfaces what syncs, if it changed.
    pub(crate) fn publish_sync(&mut self) {
        let projects = self.project_folders();
        let workspace = &self.workspace;
        let state = self.syncer.state(&projects, |agent, id| {
            workspace.panes().any(|pane| {
                pane.session
                    .as_ref()
                    .is_some_and(|session| session.agent == agent && session.id == id)
            })
        });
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
        let folders = self.project_folders().into_iter().map(|(_, folder)| folder);
        self.syncer.tick(Instant::now(), folders);
        self.sync_by_default();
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

    /// The agent session in `pane`, and its project's folder.
    fn pane_session(&self, pane: PaneId) -> Result<(AgentKind, String, PathBuf), String> {
        let agent = self.activity.pane(pane).and_then(|pane| pane.agent.as_ref());
        let Some(AgentActivity { kind, session: Some(id), .. }) = agent else {
            return Err("No agent session runs there".into());
        };
        let (project, ..) = self.workspace.find_pane(pane).ok_or("No such terminal")?;
        Ok((*kind, id.clone(), project.root.clone()))
    }

    /// The title of the session `id` of `agent`, running in `pane`.
    fn session_title(&self, pane: PaneId, agent: AgentKind, id: &str) -> Option<String> {
        let (project, ..) = self.workspace.find_pane(pane)?;
        self.agent_sessions.find(project.id, agent, id).map(|session| session.title.clone())
    }
}
