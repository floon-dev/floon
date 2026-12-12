//! What users tell agents: prompts, answers to their questions, and
//! interruptions, turned into the keys each agent takes. Interfaces say
//! what they mean; how an agent wants it typed is known here, once.

use std::time::Duration;

use model::PaneId;
use protocol::{AgentKind, ErrorCode, Event, PaneInput};
use term::{KeyCode, KeyInput, Modifiers};

use crate::{Engine, Route, agents};

/// How long after a prompt is pasted it is sent off: an agent that takes
/// the paste and the Enter in one read may count the Enter as pasted.
const SUBMIT_AFTER: Duration = Duration::from_millis(80);

impl Engine {
    /// Writes `text` to the agent in `pane` and sends it off.
    pub(crate) fn prompt(&mut self, route: Route, pane: PaneId, text: String) {
        if self.agent_in(route, pane).is_none() {
            return;
        }
        self.send_to_pane(pane, PaneInput::Paste(text));
        self.taken(route);
        let Some(terminal) = self.terminals.get(pane) else { return };
        tokio::spawn(async move {
            tokio::time::sleep(SUBMIT_AFTER).await;
            let enter = KeyInput::new(KeyCode::Enter, Modifiers::empty());
            if let Err(err) = terminal.send_key(enter) {
                tracing::debug!(%pane, %err, "prompt not sent off");
            }
        });
    }

    /// Answers `question` of the agent in `pane` with its option at
    /// `option`, if it still asks it.
    pub(crate) fn answer(&mut self, route: Route, pane: PaneId, question: &str, option: usize) {
        if self.agent_in(route, pane).is_none() {
            return;
        }
        let screen = self.terminals.get(pane).map(|terminal| terminal.screen());
        let asked = screen.and_then(|screen| agents::question(&screen));
        let keys = asked
            .as_ref()
            .filter(|asked| asked.question.id == question)
            .and_then(|asked| asked.keys(option));
        let Some(keys) = keys else {
            let message = "The agent no longer asks this".to_owned();
            return self.answer_error(route, ErrorCode::QuestionGone, message);
        };
        for &key in keys {
            self.send_to_pane(pane, PaneInput::Key(key));
        }
        self.taken(route);
    }

    /// Stops the turn of the agent in `pane`.
    pub(crate) fn interrupt(&mut self, route: Route, pane: PaneId) {
        if let Some(agent) = self.agent_in(route, pane) {
            self.send_to_pane(pane, PaneInput::Key(agents::of(agent).interrupt()));
            self.taken(route);
        }
    }

    /// The agent that runs in `pane`; else the client that asked is told
    /// there is none.
    /// Tells the client that asked that its request went to the agent.
    fn taken(&self, route: Route) {
        self.clients.outbox().to(route.client, Event::Taken { request: route.request });
    }

    fn agent_in(&self, route: Route, pane: PaneId) -> Option<AgentKind> {
        let agent = self.activity.pane(pane).and_then(|activity| activity.agent.as_ref());
        if agent.is_none() {
            let message = "No agent runs there".to_owned();
            self.answer_error(route, ErrorCode::NoAgent, message);
        }
        agent.map(|agent| agent.kind)
    }
}
