//! Going to the user's prompts in an agent's terminal, with the keyboard
//! or from the terminal's menu.

use crossterm::event::KeyEvent;
use model::PaneId;
use protocol::{Command, ErrorCode, Failure, PromptSought, RequestId};

use super::{App, parse_binding};
use crate::{keys::KeyBinding, views::toast::ToastKind};

/// The shortcuts that go from prompt to prompt.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct PromptKeys {
    previous: Option<KeyBinding>,
    next: Option<KeyBinding>,
}

impl PromptKeys {
    pub(super) fn of(keys: &config::KeyConfig) -> Self {
        Self {
            previous: parse_binding(&keys.previous_prompt),
            next: parse_binding(&keys.next_prompt),
        }
    }

    fn sought(self, key: &KeyEvent) -> Option<PromptSought> {
        let is = |binding: Option<KeyBinding>| binding.is_some_and(|b| b.matches(key));
        if is(self.previous) {
            Some(PromptSought::Previous)
        } else if is(self.next) {
            Some(PromptSought::Next)
        } else {
            None
        }
    }
}

impl App {
    /// Goes to a prompt if `key` is a shortcut for it and an agent runs in
    /// the focused terminal; else the key is the terminal's.
    pub(super) fn on_prompt_key(&mut self, key: &KeyEvent) -> bool {
        let Some(prompt) = self.prompt_keys.sought(key) else { return false };
        let Some(pane) = self.snapshot().focused_pane().filter(|pane| self.runs_agent(*pane))
        else {
            return false;
        };
        self.show_prompt(pane, prompt);
        true
    }

    pub(super) fn runs_agent(&self, pane: PaneId) -> bool {
        self.activity.pane(pane).is_some_and(|pane| pane.agent.is_some())
    }

    pub(super) fn show_prompt(&mut self, pane: PaneId, prompt: PromptSought) {
        // What was selected scrolls away.
        self.selection = None;
        let request = self.engine.send(Command::ShowPrompt { pane, prompt });
        self.prompt_asked = Some(request);
    }

    /// The terminal that shows that a prompt is being sought in it.
    pub(super) fn seeking_pane(&self) -> Option<PaneId> {
        let seeks =
            |pane: &PaneId| self.screens.screen(*pane).is_some_and(|screen| screen.info().seeking);
        self.layout.panes.iter().map(|area| area.pane).find(seeks)
    }

    pub(super) fn stop_seeking(&mut self, pane: PaneId) {
        self.engine.send(Command::StopSeeking { pane });
    }

    /// Says that there is no such prompt, if `request` asked for one;
    /// returns whether it did.
    pub(super) fn on_no_prompt(&mut self, request: RequestId, failure: &Failure) -> bool {
        let asked = self.prompt_asked.take_if(|asked| *asked == request).is_some();
        let none = asked && failure.code == ErrorCode::NotFound;
        if none {
            self.toast("No earlier prompt in this terminal", ToastKind::Info);
        }
        none
    }
}
