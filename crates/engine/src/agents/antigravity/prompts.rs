//! How Antigravity CLI shows prompts, as seen with 1.6: bold and coloured
//! behind a `>`, under a line across the screen. It leaves scrolling to the
//! terminal.

use term::{Attrs, KeyCode, KeyInput, Modifiers, PromptRows, Prompts, Screen};

use super::super::prompts::{blocks, cell, is_blank};

pub(super) struct AntigravityPrompts;

impl Prompts for AntigravityPrompts {
    fn find(&self, screen: &Screen) -> Vec<PromptRows> {
        let is_bold = |column, row| cell(screen, column, row).attrs.contains(Attrs::BOLD);
        blocks(
            screen,
            |row| {
                let under_line = row == 0 || cell(screen, 0, row - 1).symbol == "─";
                under_line && cell(screen, 0, row).symbol == ">" && is_bold(0, row)
            },
            |first, row| {
                let start = cell(screen, 0, row);
                is_blank(&start) && is_bold(0, row) && start.fg == cell(screen, 0, first).fg
            },
        )
    }

    /// Asked for only of programs that scroll by themselves.
    fn end(&self) -> KeyInput {
        KeyInput::new(KeyCode::End, Modifiers::empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::prompts::drawn::{found, screen};

    #[test]
    fn prompts_are_told_from_answers_and_from_the_one_being_written() {
        let shown = screen(&[
            "\x1b[90m────────────\x1b[0m",
            "\x1b[1;34m> Fix the tests\x1b[0m",
            "\x1b[1;34m  \x1b[0m",
            "\x1b[1;34m  and the docs\x1b[0m",
            "",
            "\x1b[1m> \x1b[0ma quote in an answer",
            "\x1b[90m────────────\x1b[0m",
            "\x1b[94m>\x1b[0m not sent yet",
            "\x1b[90m────────────\x1b[0m",
        ]);
        assert_eq!(found(&AntigravityPrompts, &shown), [(1, 3)]);
    }
}
