//! Goes to the user's prompts in the terminals of agents
//! (`agent.show_prompt`): tells each terminal which agent runs in it, whose
//! handler knows how prompts look there.

use std::time::Instant;

use model::PaneId;
use protocol::{Answer, ErrorCode, Failure, PromptSought};
use term::Goal;

use crate::{Engine, agent_input::no_agent, agents, due::Due};

impl Engine {
    /// Tells the terminals whose agent began or ended.
    pub(crate) fn guide_terminals(&mut self) {
        for (pane, terminal) in self.terminals.handles() {
            let agent = self.activity.pane(pane).and_then(|pane| pane.agent.as_ref());
            let agent = agent.map(|agent| agent.kind);
            if self.guided.get(&pane).copied() == agent {
                continue;
            }
            if let Err(err) = terminal.set_program(agent.map(|kind| agents::of(kind).prompts())) {
                tracing::debug!(%pane, %err, "terminal gone");
            }
            match agent {
                Some(kind) => self.guided.insert(pane, kind),
                None => self.guided.remove(&pane),
            };
        }
    }

    /// Scrolls the terminal of the agent in `pane` to a prompt; answers
    /// once it shows.
    pub(crate) fn show_prompt(&mut self, due: Due, pane: PaneId, prompt: PromptSought) {
        let terminal = self.agent_in(pane).ok().and_then(|_| self.terminals.get(pane));
        let Some(terminal) = terminal else { return due.settle(Err(no_agent())) };
        // The agent draws because it is scrolled, not because it works.
        self.monitor.turns.input(pane, Instant::now());
        let goal = match prompt {
            PromptSought::Previous => Goal::Earlier,
            PromptSought::Next => Goal::Later,
            PromptSought::Said { text, later, heading } => {
                let later = usize::try_from(later).unwrap_or(usize::MAX);
                Goal::Said { text, later, heading }
            }
        };
        let done = Box::new(move |found| {
            due.settle(if found {
                Ok(Answer::Done)
            } else {
                Err(Failure::new(ErrorCode::NotFound, "The terminal has no such prompt"))
            });
        });
        if let Err(err) = terminal.seek(goal, done) {
            tracing::debug!(%pane, %err, "prompt not sought");
        }
    }

    /// Ends the way to a prompt in the terminal of the agent in `pane`.
    pub(crate) fn stop_seeking(&mut self, due: Due, pane: PaneId) {
        let terminal = self.agent_in(pane).ok().and_then(|_| self.terminals.get(pane));
        let Some(terminal) = terminal else { return due.settle(Err(no_agent())) };
        self.monitor.turns.input(pane, Instant::now());
        if let Err(err) = terminal.stop_seeking() {
            tracing::debug!(%pane, %err, "terminal gone");
        }
        due.settle(Ok(Answer::Done));
    }
}
