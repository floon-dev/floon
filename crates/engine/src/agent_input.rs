//! What users tell agents: prompts, answers to their questions, and
//! interruptions, turned into the keys each agent takes. Interfaces say
//! what they mean; how an agent wants it typed is known here, once.

use std::time::{Duration, Instant};

use model::PaneId;
use protocol::{AgentKind, Answer, ErrorCode, Failure, PaneInput};
use term::{KeyCode, KeyInput, Modifiers};

use crate::{
    Engine, agents,
    agents::{Input, Reply},
};

/// How long after a prompt is pasted it is sent off: an agent that takes
/// the paste and the Enter in one read may count the Enter as pasted.
const SUBMIT_AFTER: Duration = Duration::from_millis(80);

/// How long between the keys of an answer: an agent's form draws its next
/// question, or ticks an answer, before it takes the next key.
const KEY_GAP: Duration = Duration::from_millis(120);

/// How long an agent may still show a question after the last key of its
/// answer, until it draws what follows.
const ANSWER_SHOWS: Duration = Duration::from_secs(2);

impl Engine {
    /// Writes `text` to the agent in `pane` and sends it off.
    pub(crate) fn prompt(&mut self, pane: PaneId, text: String) -> Result<Answer, Failure> {
        self.agent_in(pane)?;
        self.prompt_sent(pane, &text);
        self.send_to_pane(pane, PaneInput::Paste(text));
        let Some(terminal) = self.terminals.get(pane) else { return Err(no_agent()) };
        tokio::spawn(async move {
            tokio::time::sleep(SUBMIT_AFTER).await;
            let enter = KeyInput::new(KeyCode::Enter, Modifiers::empty());
            if let Err(err) = terminal.send_key(enter) {
                tracing::debug!(%pane, %err, "prompt not sent off");
            }
        });
        Ok(Answer::Done)
    }

    /// Answers `question` of the agent in `pane` with `reply`, if it still
    /// asks it.
    pub(crate) fn answer(
        &mut self,
        pane: PaneId,
        question: &str,
        reply: Reply,
    ) -> Result<Answer, Failure> {
        let kind = self.agent_in(pane)?;
        let terminal = self.terminals.get(pane).ok_or_else(no_agent)?;
        let asked = self.monitor.asked(pane, kind, &terminal.screen());
        let now = Instant::now();
        let ids: Vec<String> = asked.iter().map(|asked| asked.question.id.clone()).collect();
        let asked = asked.into_iter().find(|asked| asked.question.id == question);
        let Some(asked) = asked.filter(|_| !self.monitor.answered(pane, question, now)) else {
            return Err(Failure::new(ErrorCode::QuestionGone, "The agent no longer asks this"));
        };
        let Some(inputs) = asked.inputs(reply) else {
            return Err(Failure::new(ErrorCode::NotFound, "The question has no such answer"));
        };
        let typed = KEY_GAP * u32::try_from(inputs.len()).unwrap_or(u32::MAX);
        self.monitor.answering(pane, ids, now + typed + ANSWER_SHOWS);
        // Each once the agent took the one before: a form moves to its
        // next question in between, a row opens for the text.
        tokio::spawn(async move {
            for (at, input) in inputs.into_iter().enumerate() {
                if at > 0 {
                    tokio::time::sleep(KEY_GAP).await;
                }
                let sent = match input {
                    Input::Key(key) => terminal.send_key(key),
                    Input::Paste(text) => terminal.paste(text),
                };
                if let Err(err) = sent {
                    tracing::debug!(%pane, %err, "answer not given");
                    return;
                }
            }
        });
        Ok(Answer::Done)
    }

    /// Stops the turn of the agent in `pane`.
    pub(crate) fn interrupt(&mut self, pane: PaneId) -> Result<Answer, Failure> {
        let agent = self.agent_in(pane)?;
        self.send_to_pane(pane, PaneInput::Key(agents::of(agent).interrupt()));
        Ok(Answer::Done)
    }

    /// The agent that runs in `pane`.
    pub(crate) fn agent_in(&self, pane: PaneId) -> Result<AgentKind, Failure> {
        let agent = self.activity.pane(pane).and_then(|activity| activity.agent.as_ref());
        agent.map(|agent| agent.kind).ok_or_else(no_agent)
    }
}

pub(crate) fn no_agent() -> Failure {
    Failure::new(ErrorCode::NoAgent, "No agent runs there")
}
