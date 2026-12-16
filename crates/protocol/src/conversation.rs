//! What an agent and the user said to each other in a session, in one
//! shape for every agent: what an app shows as a chat. Each agent's
//! handler reads it from the agent's own record of the session.

use serde::{Deserialize, Serialize};

use crate::AgentKind;

/// A session's conversation, its latest entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Conversation {
    pub agent: AgentKind,
    /// The agent's own id of the session.
    pub session: String,
    /// In the order they happened.
    pub entries: Vec<Entry>,
    /// Earlier entries were left out.
    pub earlier: bool,
    /// Prompts sent to the agent that it has not taken yet, oldest first,
    /// each a [`Content::Prompt`]: one leaves as it shows among `entries`,
    /// which an agent at work does after its turn or its step. Added in
    /// revision 12.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<Entry>,
}

/// One thing said or done in a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Entry {
    /// Names the entry within its session: an entry that changes, like a
    /// tool call that finished, keeps it.
    pub id: String,
    /// When, in milliseconds since 1970, where the agent records it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    #[serde(flatten)]
    pub content: Content,
}

/// A file that came with a prompt from a device, kept by floon for a
/// while: [`Command::ReadAttachment`](crate::Command) reads it while it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PromptFile {
    /// Its name, as it came.
    pub name: String,
    /// Which kept file it is, for reading it.
    pub id: String,
}

/// What a tool changed in a file: the parts that changed, with the lines
/// around them, as git's diffs show them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FileChange {
    /// The file was made, not changed: every line is new.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub created: bool,
    /// How many lines it added and removed, all told.
    pub added: u32,
    pub removed: u32,
    pub hunks: Vec<crate::Hunk>,
    /// Lines were left out of `hunks`, the change being long.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

/// What an entry holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Content {
    /// What the user wrote: a prompt, or a command like `/model`.
    Prompt {
        text: String,
        /// How many images came with it.
        #[serde(default, skip_serializing_if = "is_zero")]
        images: u32,
        /// The files that came with it from a device, which `text` no
        /// longer names. Added in revision 1.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<PromptFile>,
    },
    /// What the agent wrote, in Markdown.
    Reply { text: String },
    /// A tool the agent used, and how it went.
    Tool {
        /// The agent's name of the tool, e.g. `Bash` or `Edit`.
        name: String,
        /// What it works on, in a line: the command, the file, the pattern.
        summary: String,
        state: ToolState,
        /// The start of what it returned.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        /// What it changed in a file, where it edited or wrote one. Added
        /// in revision 1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        change: Option<Box<FileChange>>,
        /// How many images it returned: a screenshot the agent took, a
        /// picture it opened. Each is read when shown
        /// ([`Command::ReadImage`](crate::Command)). Added in revision 4.
        #[serde(default, skip_serializing_if = "is_zero")]
        images: u32,
    },
    /// Something that happened in the conversation.
    Note {
        note: Note,
        /// Says more, where there is more to say: an error's message.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
}

/// How a tool call went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToolState {
    /// It runs, or waits for the user's permission.
    Running,
    Done,
    Failed,
    /// The user did not allow it.
    Denied,
}

/// What happened in a conversation besides what was said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Note {
    /// The agent summarised what came before, to go on with less.
    Compacted,
    /// The user stopped the agent's turn.
    Interrupted,
    /// The agent's turn failed, e.g. as its service did not answer.
    Error,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes a reference")]
fn is_zero(count: &u32) -> bool {
    *count == 0
}

/// What changed in a conversation since the last one sent, or all of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ConversationUpdate {
    pub agent: AgentKind,
    pub session: String,
    /// Whether `entries` holds the whole conversation, which replaces what
    /// the client had: the first time, and when the conversation changed
    /// other than by going on. Else `entries` holds the entries that
    /// changed, which replace those with their id, and the new ones, which
    /// follow in their order.
    pub full: bool,
    pub entries: Vec<Entry>,
    /// Earlier entries were left out.
    pub earlier: bool,
    /// [`Conversation::waiting`], all of it, in every update: one without
    /// it leaves none waiting. Added in revision 12.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<Entry>,
}

impl ConversationUpdate {
    /// What changed from `previous`, the conversation the client has, to
    /// `next`; all of `next` without one, or when it is not how `previous`
    /// went on: another session, or entries gone. `None` when nothing
    /// changed, the prompts waiting included.
    #[must_use]
    pub fn between(previous: Option<&Conversation>, next: &Conversation) -> Option<Self> {
        let continued = previous.filter(|previous| {
            previous.agent == next.agent
                && previous.session == next.session
                && previous.earlier == next.earlier
                && previous.entries.len() <= next.entries.len()
                && previous.entries.iter().zip(&next.entries).all(|(old, new)| old.id == new.id)
        });
        let Some(previous) = continued else { return Some(Self::full(next)) };
        let entries: Vec<Entry> = next
            .entries
            .iter()
            .enumerate()
            .filter(|(index, entry)| previous.entries.get(*index) != Some(entry))
            .map(|(_, entry)| entry.clone())
            .collect();
        let changed = !entries.is_empty() || previous.waiting != next.waiting;
        changed.then(|| Self { full: false, entries, ..Self::full_header(next) })
    }

    /// All of `conversation`.
    #[must_use]
    pub fn full(conversation: &Conversation) -> Self {
        Self { entries: conversation.entries.clone(), ..Self::full_header(conversation) }
    }

    fn full_header(conversation: &Conversation) -> Self {
        Self {
            agent: conversation.agent,
            session: conversation.session.clone(),
            full: true,
            entries: Vec::new(),
            earlier: conversation.earlier,
            waiting: conversation.waiting.clone(),
        }
    }

    /// `conversation` with this update applied, as a client does.
    #[must_use]
    pub fn apply(&self, conversation: Option<Conversation>) -> Conversation {
        let mut conversation = match conversation {
            Some(conversation) if !self.full => conversation,
            _ => Conversation {
                agent: self.agent,
                session: self.session.clone(),
                entries: Vec::new(),
                earlier: self.earlier,
                waiting: Vec::new(),
            },
        };
        conversation.waiting.clone_from(&self.waiting);
        for entry in &self.entries {
            match conversation.entries.iter_mut().find(|old| old.id == entry.id) {
                Some(old) => *old = entry.clone(),
                None => conversation.entries.push(entry.clone()),
            }
        }
        conversation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, text: &str) -> Entry {
        Entry { id: id.into(), at: None, content: Content::Reply { text: text.into() } }
    }

    fn tool(id: &str, state: ToolState) -> Entry {
        let content = Content::Tool {
            name: "Bash".into(),
            summary: "ls".into(),
            state,
            output: None,
            change: None,
            images: 0,
        };
        Entry { id: id.into(), at: Some(1), content }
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

    #[test]
    fn a_conversation_going_on_sends_what_changed_and_what_is_new() {
        let before = conversation(vec![entry("a", "hi"), tool("t", ToolState::Running)]);
        let after =
            conversation(vec![entry("a", "hi"), tool("t", ToolState::Done), entry("b", "done")]);
        let update = ConversationUpdate::between(Some(&before), &after).unwrap();
        assert!(!update.full);
        assert_eq!(update.entries, after.entries[1..]);
        assert_eq!(update.apply(Some(before.clone())), after);
        assert_eq!(ConversationUpdate::between(Some(&after), &after), None);
    }

    #[test]
    fn a_conversation_that_went_another_way_is_sent_whole() {
        let before = conversation(vec![entry("a", "hi"), entry("b", "old")]);
        let rewound = conversation(vec![entry("a", "hi"), entry("c", "new")]);
        let update = ConversationUpdate::between(Some(&before), &rewound).unwrap();
        assert!(update.full);
        assert_eq!(update.apply(Some(before.clone())), rewound);

        let other = Conversation { session: "other".into(), ..before.clone() };
        assert!(ConversationUpdate::between(Some(&before), &other).unwrap().full);
        assert!(ConversationUpdate::between(None, &before).unwrap().full);
    }

    #[test]
    fn prompts_waiting_come_with_every_update_and_their_change_is_one() {
        let prompt = |id: &str| Entry {
            id: id.into(),
            at: None,
            content: Content::Prompt { text: "also".into(), images: 0, files: Vec::new() },
        };
        let before = conversation(vec![entry("a", "hi")]);
        let waiting = Conversation { waiting: vec![prompt("w1")], ..before.clone() };
        let update = ConversationUpdate::between(Some(&before), &waiting).unwrap();
        assert!(!update.full);
        assert_eq!(update.entries, Vec::<Entry>::new());
        assert_eq!(update.apply(Some(before.clone())), waiting);

        // Taken: it shows among the entries as it leaves the waiting.
        let taken = conversation(vec![entry("a", "hi"), prompt("p")]);
        let update = ConversationUpdate::between(Some(&waiting), &taken).unwrap();
        assert_eq!(update.waiting, Vec::<Entry>::new());
        assert_eq!(update.apply(Some(waiting.clone())), taken);
        assert_eq!(ConversationUpdate::between(Some(&waiting), &waiting), None);
    }

    #[test]
    fn entries_are_written_flat_with_their_type() {
        let json = serde_json::to_value(tool("t", ToolState::Denied)).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "id": "t", "at": 1, "type": "tool",
                "name": "Bash", "summary": "ls", "state": "denied"
            })
        );
        let prompt = Entry {
            id: "p".into(),
            at: None,
            content: Content::Prompt { text: "go".into(), images: 0, files: Vec::new() },
        };
        let json = serde_json::to_string(&prompt).unwrap();
        assert_eq!(json, r#"{"id":"p","type":"prompt","text":"go"}"#);
        assert_eq!(serde_json::from_str::<Entry>(&json).unwrap(), prompt);
    }
}
