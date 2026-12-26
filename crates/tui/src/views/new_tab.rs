//! What a new tab of a project can run: a terminal, a new agent session,
//! or a saved session continued. Offered by the new-tab picker and where a
//! project has no tab.

use model::ProjectId;
use protocol::{AgentKind, AgentSession, Command, Launch, Snapshot};

use crate::theme::Icons;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewTab<'a> {
    /// A plain terminal.
    Terminal,
    /// A new session of an installed agent.
    Agent(AgentKind),
    /// A saved session, continued.
    Resume(&'a AgentSession),
}

impl<'a> NewTab<'a> {
    /// A terminal, then a new session of each installed agent.
    #[must_use]
    pub fn starts(state: &Snapshot<'a>) -> Vec<Self> {
        let agents = state.sessions.installed.iter().map(|agent| Self::Agent(*agent));
        std::iter::once(Self::Terminal).chain(agents).collect()
    }

    /// The icon and the text that name it.
    #[must_use]
    pub fn label(self, icons: &Icons) -> (&'static str, String) {
        match self {
            Self::Terminal => (icons.terminal, "New terminal".to_owned()),
            Self::Agent(agent) => (icons.add, format!("New {} session", agent.name())),
            Self::Resume(session) => (icons.history, session.title.clone()),
        }
    }

    /// Opens it in `project`; a session open already is focused instead.
    #[must_use]
    pub fn command(self, project: ProjectId) -> Command {
        let launch = match self {
            Self::Terminal => None,
            Self::Agent(agent) => Some(Launch::Agent { agent, prompt: None }),
            Self::Resume(session) => {
                Some(Launch::Resume { agent: session.agent, id: session.id.clone() })
            }
        };
        Command::CreateTab { project, launch, cwd: None }
    }
}
