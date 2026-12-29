//! How Codex shows prompts, as seen with 0.180: behind a `›` in a shaded
//! block, with an empty row above and below. Scrolled up, its first row
//! repeats the prompt above what shows, without the empty rows.

use term::{KeyCode, KeyInput, Modifiers, Nudge, PromptRows, Prompts, Screen};

use super::super::prompts::{above_field, blocks, cell, is_blank, is_shaded};

pub(super) struct CodexPrompts;

fn is_marked(screen: &Screen, row: u16) -> bool {
    let sign = cell(screen, 0, row);
    sign.symbol == "›" && is_shaded(&sign)
}

fn is_padding(screen: &Screen, row: u16) -> bool {
    let start = cell(screen, 0, row);
    is_blank(&start) && is_shaded(&start)
}

/// Whether the prompt in the first row is one: its block goes on below it,
/// and is not the next one's.
fn is_whole(screen: &Screen) -> bool {
    let after = (1..screen.size().rows).find(|row| !is_padding(screen, *row));
    after.is_some_and(|after| after > 1 && !is_marked(screen, after))
}

impl Prompts for CodexPrompts {
    fn find(&self, screen: &Screen) -> Vec<PromptRows> {
        blocks(
            screen,
            |row| match row {
                0 if is_marked(screen, 0) => is_whole(screen),
                _ if is_padding(screen, row) => is_marked(screen, row + 1),
                _ => false,
            },
            |first, row| {
                (row == first + 1 && is_marked(screen, row))
                    || (is_padding(screen, row) && !is_marked(screen, row + 1))
            },
        )
    }

    fn header(&self, screen: &Screen) -> Option<u16> {
        (is_marked(screen, 0) && !is_whole(screen)).then_some(0)
    }

    /// It turns the wheel by a row, though it does not ask for the mouse.
    fn line(&self, up: bool) -> Option<Nudge> {
        Some(Nudge::Wheel { up })
    }

    fn bottom(&self, screen: &Screen) -> u16 {
        above_field(screen)
    }

    fn end(&self) -> KeyInput {
        KeyInput::new(KeyCode::End, Modifiers::CTRL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::prompts::drawn::{found, screen};

    const SHADE: &str = "\x1b[48;2;68;68;68m";

    fn row(text: &str) -> String {
        format!("{SHADE}{text:<40}\x1b[0m")
    }

    #[test]
    fn prompts_come_with_the_empty_rows_around_them() {
        let shown = screen(&[
            "• an answer",
            &row(""),
            &row("› Fix the tests"),
            &row(""),
            &row("  and the docs"),
            &row(""),
            "• Done.",
            "› not sent yet",
        ]);
        assert_eq!(found(&CodexPrompts, &shown), [(1, 5)]);
    }

    #[test]
    fn the_header_is_no_prompt() {
        let header = screen(&[&row("› Fix the tests"), "• Done."]);
        assert_eq!(found(&CodexPrompts, &header), []);
        assert_eq!(CodexPrompts.header(&header), Some(0));
        let above = screen(&[&row("› Fix"), &row(""), &row("› Go on"), &row(""), "• Done."]);
        assert_eq!(found(&CodexPrompts, &above), [(1, 3)]);
        let at_top = screen(&[&row("› Fix the tests"), &row(""), "• Done."]);
        assert_eq!(found(&CodexPrompts, &at_top), [(0, 2)]);
        assert_eq!(CodexPrompts.header(&at_top), None);
    }
}
