//! What an agent did in a session, and when: the stretches it worked, the
//! tokens each took and what they cost at list prices, and the commits made
//! meanwhile. Facts only: which task they were for is for others to say.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// What tokens cost: what `agent.price_tokens` answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TokenCosts {
    /// Those of the tokens asked about, in their order, as each `cost` of
    /// `WorkTokens`: none where floon knows no price for the model.
    pub costs: Vec<Option<u64>>,
}

/// The work in a session, from its first prompt on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SessionWork {
    /// When the agent worked, in order. Between two of them it waited: for
    /// a prompt, or for an answer. One ends with each commit, and the next
    /// goes on from there.
    pub stretches: Vec<WorkStretch>,
    /// The prompt sent last, while nothing came of it yet: the agent thinks
    /// about it, or it is a command of the agent's own program, such as
    /// `/model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub begun: Option<WorkBegun>,
    /// Prompts sent before this time, in milliseconds since 1970, are no
    /// longer in the terminal of the agent that works on the session: it was
    /// started after the conversation was summarized, and shows only what
    /// came since. None where all of them may be there, or no agent runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown_since: Option<u64>,
    /// The user's commits in the session's repository from its start until
    /// a day after its end, and those its agent made in others; in order.
    /// Only for clients with the right `git.read`.
    pub commits: Vec<WorkCommit>,
}

/// A prompt that nothing came of yet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorkBegun {
    /// When it was sent, in milliseconds since 1970.
    pub at: u64,
    pub prompt: String,
}

/// A time an agent worked without a pause.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorkStretch {
    /// In milliseconds since 1970.
    pub began: u64,
    /// In milliseconds since 1970.
    pub ended: u64,
    /// The start of the prompt it began with; none where the agent went on
    /// after an answer or a commit, or by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// The git branch, where the agent records it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// What the models read and wrote, helpers (subagents) included.
    pub tokens: Vec<WorkTokens>,
    /// The files the agent and its helpers changed with their tools, each
    /// once, in the order they first did. What a command changed is not
    /// among them: agents do not record it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<PathBuf>,
    /// The headings of what the agent answered, in order and without their
    /// markup: `agent.show_prompt` goes to them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headings: Vec<String>,
}

/// The tokens of requests to one model that sent about as much each.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorkTokens {
    /// As the agent names it, e.g. `claude-opus-5-5`.
    pub model: String,
    /// Whose it is, where the agent says: `OpenCode` has many.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    pub requests: u64,
    /// Sent, and not from a cache.
    pub input: u64,
    /// Sent, from a cache.
    pub cache_read: u64,
    /// Sent and kept in a cache.
    pub cache_write: u64,
    /// Those of `cache_write` kept for an hour, which costs more.
    pub cache_write_hour: u64,
    /// Written, its thinking included.
    pub output: u64,
    /// What they cost at the model's list price, as its provider's API
    /// charges, in millionths of a dollar; none where floon knows no price
    /// for the model. A subscription costs its fixed price instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<u64>,
}

/// A commit made while a session went on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorkCommit {
    /// Its full hash.
    pub id: String,
    /// When it was made, in milliseconds since 1970: a stretch that led to
    /// it has ended by then.
    pub at: u64,
    /// The whole message, unless it is very long.
    pub message: String,
    /// Lines added and removed.
    pub lines: u64,
    /// Whether the session's agent made it, and not the user by hand or
    /// another session.
    pub by_agent: bool,
}
