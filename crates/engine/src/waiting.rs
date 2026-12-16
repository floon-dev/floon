//! The prompts sent to agents that they have not taken yet: an agent at
//! work takes one after its turn or its step, and only then records it.
//! Till then they come with the conversation as
//! [`Conversation::waiting`], and each leaves as it shows among the
//! entries, so that a client shows a prompt once, waiting or taken.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use model::PaneId;
use protocol::{AgentState, Content, Conversation, Entry};

/// How long an agent at rest has to show a prompt: it takes one at once,
/// so one still waiting by then went elsewhere, such as into a question.
const TAKEN_WITHIN: Duration = Duration::from_secs(15);

/// How much earlier than sent an agent may record a prompt, as clocks
/// differ by a little.
const RECORDED_EARLIER_BY: u64 = 2_000;

/// How much of a prompt's start tells it apart: agents may cut a long one.
const TOLD_BY: usize = 80;

/// The prompts waiting, by pane.
#[derive(Default)]
pub(crate) struct Waiting {
    panes: HashMap<PaneId, Pane>,
}

#[derive(Default)]
struct Pane {
    prompts: Vec<Sent>,
    /// When the agent was last seen at work, or asking.
    busy: Option<Instant>,
    /// Numbers the prompts, for their entries' ids.
    sent: u64,
}

struct Sent {
    entry: Entry,
    /// When it was sent.
    at: Instant,
    /// The conversation's last entry then: the prompt shows after it.
    after: Option<String>,
}

impl Waiting {
    /// `text` was sent to the agent in `pane`, whose conversation ended
    /// with the entry `after`; at `millis` since 1970.
    pub(crate) fn sent(&mut self, pane: PaneId, text: &str, after: Option<String>, millis: u64) {
        let waiting = self.panes.entry(pane).or_default();
        waiting.sent += 1;
        let content = Content::Prompt { text: text.to_owned(), images: 0, files: Vec::new() };
        let mut entry =
            Entry { id: format!("waiting-{}", waiting.sent), at: Some(millis), content };
        crate::attachments::name_files(std::slice::from_mut(&mut entry));
        waiting.prompts.push(Sent { entry, at: Instant::now(), after });
    }

    /// The panes where prompts wait.
    pub(crate) fn panes(&self) -> Vec<PaneId> {
        self.panes.keys().copied().collect()
    }

    /// What still waits in `pane` at `now`: the prompts `conversation`
    /// shows leave, and so do those an agent at rest did not take. No
    /// agent, nothing waits.
    pub(crate) fn settle(
        &mut self,
        pane: PaneId,
        conversation: Option<&Conversation>,
        agent: Option<AgentState>,
        now: Instant,
    ) -> Vec<Entry> {
        let Some(agent) = agent else {
            self.panes.remove(&pane);
            return Vec::new();
        };
        let Some(waiting) = self.panes.get_mut(&pane) else { return Vec::new() };
        if agent != AgentState::Idle {
            waiting.busy = Some(now);
        }
        if let Some(conversation) = conversation {
            let mut shown: Vec<&Entry> = Vec::new();
            waiting.prompts.retain(|sent| {
                let found = conversation
                    .entries
                    .iter()
                    .skip(after(&conversation.entries, sent.after.as_deref()))
                    .find(|entry| !shown.contains(entry) && shows(entry, &sent.entry));
                if let Some(entry) = found {
                    shown.push(entry);
                }
                found.is_none()
            });
        }
        let busy = waiting.busy;
        waiting.prompts.retain(|sent| {
            let since = busy.map_or(sent.at, |busy| busy.max(sent.at));
            agent != AgentState::Idle || now.duration_since(since) < TAKEN_WITHIN
        });
        let prompts = waiting.prompts.iter().map(|sent| sent.entry.clone()).collect();
        if waiting.prompts.is_empty() {
            self.panes.remove(&pane);
        }
        prompts
    }
}

/// Where the entries after the one of id `last` start: all of them if it
/// is not among them.
fn after(entries: &[Entry], last: Option<&str>) -> usize {
    last.and_then(|last| entries.iter().position(|entry| entry.id == last)).map_or(0, |at| at + 1)
}

/// Whether `entry` is the prompt `waiting` as the agent recorded it: not
/// before it was sent, with its start, or its files when it has no text.
fn shows(entry: &Entry, waiting: &Entry) -> bool {
    let (
        Content::Prompt { text, files, .. },
        Content::Prompt { text: sent, files: sent_files, .. },
    ) = (&entry.content, &waiting.content)
    else {
        return false;
    };
    let before =
        matches!((entry.at, waiting.at), (Some(at), Some(sent)) if at + RECORDED_EARLIER_BY < sent);
    if before {
        return false;
    }
    let start: String = sent.trim().chars().take(TOLD_BY).collect();
    if start.is_empty() {
        let names = |files: &[protocol::PromptFile]| {
            files.iter().map(|f| f.name.clone()).collect::<Vec<_>>()
        };
        return !sent_files.is_empty() && names(files) == names(sent_files);
    }
    text.contains(&start)
}

#[cfg(test)]
mod tests {
    use protocol::AgentKind;

    use super::*;

    const SENT_AT: u64 = 1_000_000;

    fn prompt(id: &str, at: Option<u64>, text: &str) -> Entry {
        Entry {
            id: id.into(),
            at,
            content: Content::Prompt { text: text.into(), images: 0, files: Vec::new() },
        }
    }

    fn reply(id: &str) -> Entry {
        Entry { id: id.into(), at: None, content: Content::Reply { text: "ok".into() } }
    }

    fn conversation(entries: Vec<Entry>) -> Conversation {
        Conversation {
            agent: AgentKind::ClaudeCode,
            session: "s".into(),
            entries,
            earlier: false,
            waiting: Vec::new(),
        }
    }

    fn texts(entries: &[Entry]) -> Vec<&str> {
        entries
            .iter()
            .filter_map(|entry| match &entry.content {
                Content::Prompt { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_prompt_waits_till_the_agent_records_it() {
        let pane = PaneId::new();
        let mut waiting = Waiting::default();
        let now = Instant::now();
        let before = conversation(vec![prompt("p1", Some(1), "Run the tests"), reply("r1")]);
        waiting.sent(pane, "Also fix the docs", Some("r1".into()), SENT_AT);
        let shown = waiting.settle(pane, Some(&before), Some(AgentState::Working), now);
        assert_eq!(texts(&shown), ["Also fix the docs"]);

        let mut entries = before.entries.clone();
        entries.push(prompt("p2", Some(SENT_AT + 5_000), "Also fix the docs"));
        let taken = conversation(entries);
        assert_eq!(
            waiting.settle(pane, Some(&taken), Some(AgentState::Working), now),
            Vec::<Entry>::new()
        );
        assert_eq!(waiting.panes(), Vec::<PaneId>::new());
    }

    #[test]
    fn the_same_words_said_before_are_not_the_prompt() {
        let pane = PaneId::new();
        let mut waiting = Waiting::default();
        let now = Instant::now();
        // Said before it was sent, and before the last entry then.
        let said =
            conversation(vec![prompt("p1", Some(SENT_AT - 60_000), "continue"), reply("r1")]);
        waiting.sent(pane, "continue", Some("r1".into()), SENT_AT);
        let shown = waiting.settle(pane, Some(&said), Some(AgentState::Working), now);
        assert_eq!(texts(&shown), ["continue"]);
        // Nor without a time, when it came before the last entry then.
        let untimed = conversation(vec![prompt("p1", None, "continue"), reply("r1")]);
        assert_eq!(waiting.settle(pane, Some(&untimed), Some(AgentState::Working), now).len(), 1);
    }

    #[test]
    fn prompts_sent_together_each_leave_with_their_own() {
        let pane = PaneId::new();
        let mut waiting = Waiting::default();
        let now = Instant::now();
        waiting.sent(pane, "first", None, SENT_AT);
        waiting.sent(pane, "second", None, SENT_AT);
        let one = conversation(vec![prompt("p1", Some(SENT_AT), "first")]);
        let shown = waiting.settle(pane, Some(&one), Some(AgentState::Working), now);
        assert_eq!(texts(&shown), ["second"]);
        // Taken in one, as Claude Code does with prompts queued.
        let both =
            conversation(vec![prompt("p1", Some(SENT_AT), "first"), prompt("p2", None, "second")]);
        assert_eq!(
            waiting.settle(pane, Some(&both), Some(AgentState::Working), now),
            Vec::<Entry>::new()
        );
    }

    #[test]
    fn a_long_prompt_cut_by_the_agent_is_known_by_its_start() {
        let pane = PaneId::new();
        let mut waiting = Waiting::default();
        let long = "word ".repeat(100);
        waiting.sent(pane, &long, None, SENT_AT);
        let cut = conversation(vec![prompt("p1", Some(SENT_AT), &format!("{}…", &long[..200]))]);
        assert_eq!(
            waiting.settle(pane, Some(&cut), Some(AgentState::Working), Instant::now()),
            Vec::<Entry>::new()
        );
    }

    #[test]
    fn a_prompt_an_agent_at_rest_did_not_take_goes() {
        let pane = PaneId::new();
        let mut waiting = Waiting::default();
        let start = Instant::now();
        waiting.sent(pane, "hi", None, SENT_AT);
        // At work, it waits as long as it takes.
        let later = start + TAKEN_WITHIN * 4;
        assert_eq!(waiting.settle(pane, None, Some(AgentState::Working), later).len(), 1);
        // At rest, a while from when it was last at work.
        let resting = later + TAKEN_WITHIN / 2;
        assert_eq!(waiting.settle(pane, None, Some(AgentState::Idle), resting).len(), 1);
        assert_eq!(
            waiting.settle(pane, None, Some(AgentState::Idle), later + TAKEN_WITHIN),
            Vec::<Entry>::new()
        );
    }

    #[test]
    fn without_an_agent_nothing_waits() {
        let pane = PaneId::new();
        let mut waiting = Waiting::default();
        waiting.sent(pane, "hi", None, SENT_AT);
        assert_eq!(waiting.settle(pane, None, None, Instant::now()), Vec::<Entry>::new());
        assert_eq!(waiting.panes(), Vec::<PaneId>::new());
    }
}
