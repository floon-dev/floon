//! How Claude Code shows prompts, as seen with 2.1: shaded, behind a dim
//! `❯`. Scrolled up, its first row repeats the prompt above what shows,
//! with the `❯` as bright as the text; a click there goes to it.

use term::{KeyCode, KeyInput, Modifiers, Nudge, PromptRows, Prompts, Screen};

use super::super::prompts::{above_field, blocks, cell, is_blank, is_shaded};

pub(super) struct ClaudePrompts;

fn is_marked(screen: &Screen, row: u16) -> bool {
    let sign = cell(screen, 0, row);
    sign.symbol == "❯" && is_shaded(&sign)
}

/// Whether the first row repeats a prompt.
fn has_header(screen: &Screen) -> bool {
    is_marked(screen, 0) && cell(screen, 0, 0).fg == cell(screen, 2, 0).fg
}

/// Whether how to get back to the end shows, over the last row of the
/// answers: `Jump to bottom (ctrl+end) ↓`.
fn leads_down(screen: &Screen) -> bool {
    let last = above_field(screen).saturating_sub(1);
    screen.text_between((0, last), (u16::MAX, last)).contains('↓')
}

impl Prompts for ClaudePrompts {
    fn find(&self, screen: &Screen) -> Vec<PromptRows> {
        let header = has_header(screen);
        let goes_on = |first, row| {
            let start = cell(screen, 0, row);
            is_blank(&start) && start.bg == cell(screen, 0, first).bg
        };
        // The rest of the prompt in the header shows right below it.
        let is_rest = |row| header && row == 1 && goes_on(0, 1);
        let begins = |row| is_rest(row) || (is_marked(screen, row) && !(row == 0 && header));
        let mut found = blocks(screen, begins, goes_on);
        if let Some(first) = found.first_mut() {
            first.cut = is_rest(first.row);
        }
        found
    }

    fn header(&self, screen: &Screen) -> Option<u16> {
        has_header(screen).then_some(0)
    }

    fn more(&self, screen: &Screen, up: bool) -> Option<bool> {
        let header = has_header(screen);
        match (up, leads_down(screen)) {
            (true, _) => header.then_some(true),
            (false, true) => Some(true),
            // Only at the end there is neither.
            (false, false) => (!header).then_some(false),
        }
    }

    fn leap(&self, screen: &Screen) -> Option<Nudge> {
        self.header(screen).map(Nudge::Click)
    }

    fn leaps(&self) -> usize {
        usize::MAX
    }

    fn bottom(&self, screen: &Screen) -> u16 {
        let bottom = above_field(screen);
        if leads_down(screen) { bottom.saturating_sub(1) } else { bottom }
    }

    fn end(&self) -> KeyInput {
        KeyInput::new(KeyCode::End, Modifiers::CTRL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::prompts::drawn::{found, screen};

    const PROMPT: &str = "\x1b[48;5;17m\x1b[38;5;243m❯ \x1b[38;5;181m";
    const MORE: &str = "\x1b[48;5;17m  \x1b[38;5;181m";
    const HEADER: &str = "\x1b[48;5;17m\x1b[38;5;181m❯ ";

    #[test]
    fn prompts_are_told_from_answers_and_from_the_one_being_written() {
        let shown = screen(&[
            "\x1b[38;5;181m●\x1b[0m an answer",
            "",
            &format!("{PROMPT}Fix the tests\x1b[0m"),
            &format!("{MORE}\x1b[0m"),
            &format!("{MORE}and the docs\x1b[0m"),
            "",
            "● Done.",
            "────────────",
            "❯ not sent yet",
            "────────────",
        ]);
        assert_eq!(found(&ClaudePrompts, &shown), [(2, 3)]);
        assert_eq!(ClaudePrompts.leap(&shown), None);
    }

    #[test]
    fn the_header_leads_to_the_prompt_it_repeats() {
        let shown = screen(&[
            &format!("{HEADER}Fix the tests\x1b[0m"),
            "  the end of an answer",
            &format!("{PROMPT}Go on\x1b[0m"),
        ]);
        assert_eq!(found(&ClaudePrompts, &shown), [(2, 1)]);
        assert_eq!(ClaudePrompts.leap(&shown), Some(Nudge::Click(0)));
        let at_top = screen(&[&format!("{PROMPT}Fix the tests\x1b[0m"), "", "● Done."]);
        assert_eq!(found(&ClaudePrompts, &at_top), [(0, 1)]);
        assert_eq!(ClaudePrompts.leap(&at_top), None);
    }

    #[test]
    fn whether_there_is_more_shows_in_the_header_and_below_the_answer() {
        let line = &"─".repeat(40);
        let header = &format!("{HEADER}Fix the tests\x1b[0m");
        let down = "text Jump to bottom (ctrl+end) ↓ text";
        let more = |first: &str, last: &str| {
            let shown = screen(&[first, "● Done.", last, "", line, "❯", line]);
            (ClaudePrompts.more(&shown, true), ClaudePrompts.more(&shown, false))
        };
        assert_eq!(more(header, down), (Some(true), Some(true)));
        assert_eq!(more("text", down), (None, Some(true)));
        assert_eq!(more(header, "text"), (Some(true), None), "the hint may come late");
        assert_eq!(more("text", "text"), (None, Some(false)));
    }

    #[test]
    fn what_covers_the_last_row_is_not_scrolled() {
        let line = &"─".repeat(40);
        let covered =
            screen(&["● Done.", "for exam Jump to bottom (ctrl+end) ↓ s", "", line, "❯", line]);
        assert_eq!(ClaudePrompts.bottom(&covered), 1);
        let free = screen(&["● Done.", "for example this", "", line, "❯", line]);
        assert_eq!(ClaudePrompts.bottom(&free), 2);
    }
}
