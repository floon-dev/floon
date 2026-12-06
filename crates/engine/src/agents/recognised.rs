//! Agents floon recognises but does not start: their state is read from
//! their screen.

use protocol::AgentKind;

use super::Agent;

/// An agent known by its process alone.
pub(super) struct Recognised {
    kind: AgentKind,
    names: &'static [&'static str],
    markers: &'static [&'static str],
}

pub(super) static AIDER: Recognised =
    Recognised { kind: AgentKind::Aider, names: &["aider"], markers: &["aider"] };

pub(super) static CURSOR_AGENT: Recognised = Recognised {
    kind: AgentKind::CursorAgent,
    names: &["cursor-agent"],
    markers: &["cursor-agent"],
};

pub(super) static AMP: Recognised =
    Recognised { kind: AgentKind::Amp, names: &["amp"], markers: &["@sourcegraph/amp"] };

pub(super) static COPILOT: Recognised =
    Recognised { kind: AgentKind::Copilot, names: &["copilot"], markers: &["@github/copilot"] };

impl Agent for Recognised {
    fn kind(&self) -> AgentKind {
        self.kind
    }

    fn names(&self) -> &'static [&'static str] {
        self.names
    }

    fn markers(&self) -> &'static [&'static str] {
        self.markers
    }
}
