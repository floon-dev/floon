//! How `OpenCode` shows prompts, as seen with 2.4: in a shaded block with a
//! coloured line on its left. The one being written has such a line too,
//! but unshaded; what the agent asks the user is in its place, in a block
//! like a prompt's. Alt+End goes to the last prompt.

use term::{Cell, KeyCode, KeyInput, Modifiers, Nudge, PromptRows, Prompts, Screen};

use super::super::prompts::{blocks, cell};

pub(super) struct OpenCodePrompts;

/// The columns the line may be in: less far in where there is little room.
const LINE: std::ops::RangeInclusive<usize> = 1..=2;

/// The first row below the title of the session.
const BELOW_TITLE: u16 = 1;

/// What shows while the end is out of sight.
const SCROLLED_UP: &str = "Jump to latest";

/// The edge of a block in a row: its line, with what is left of it and
/// what is in the block.
struct Edge {
    outside: Cell,
    line: Cell,
    inside: Cell,
}

impl Edge {
    fn of(screen: &Screen, row: u16) -> Option<Self> {
        let at = LINE.into_iter().find(|at| cell(screen, *at, row).symbol == "┃")?;
        let cell = |column| cell(screen, column, row);
        Some(Self { outside: cell(0), line: cell(at), inside: cell(at + 2) })
    }

    fn is_shaded(&self) -> bool {
        self.line.bg != self.outside.bg
    }

    fn is_prompts(&self) -> bool {
        self.is_shaded()
            // In another shade while the mouse is over it.
            && self.inside.bg != self.outside.bg
            // The blocks of its tools have an invisible one.
            && self.line.fg != self.outside.bg
    }
}

/// The lowest row of the field to write in; `None` while the agent asks
/// something.
fn field(screen: &Screen) -> Option<u16> {
    (0..screen.size().rows).rev().find(|row| is_field(screen, *row))
}

fn is_field(screen: &Screen, row: u16) -> bool {
    Edge::of(screen, row).is_some_and(|edge| !edge.is_shaded())
}

/// The blocks of prompts, and last that of what the agent asks.
fn shaded(screen: &Screen) -> Vec<PromptRows> {
    let colour = |row| {
        let edge = Edge::of(screen, row).filter(Edge::is_prompts);
        edge.map(|edge| edge.line.fg)
    };
    blocks(screen, |row| colour(row).is_some(), |first, row| colour(row) == colour(first))
}

fn is_scrolled_up(screen: &Screen) -> bool {
    let size = screen.size();
    screen.text_between((0, size.rows / 2), (u16::MAX, size.rows)).contains(SCROLLED_UP)
}

impl Prompts for OpenCodePrompts {
    fn find(&self, screen: &Screen) -> Vec<PromptRows> {
        let mut found = shaded(screen);
        if field(screen).is_none() {
            found.pop();
        }
        if let Some(first) = found.first_mut() {
            // Its first row is empty, as others may be: right below the title,
            // there is no telling.
            first.cut = first.row <= BELOW_TITLE;
        }
        found
    }

    fn top(&self) -> u16 {
        BELOW_TITLE + 1
    }

    fn bottom(&self, screen: &Screen) -> u16 {
        let first = match field(screen) {
            Some(last) => (0..=last).rev().take_while(|row| is_field(screen, *row)).last(),
            None => shaded(screen).last().map(|asked| asked.row),
        };
        // The row above says how to get back to the end.
        first.map_or(screen.size().rows, |first| first.saturating_sub(1))
    }

    /// As far as the field to write in: a wide window has a sidebar.
    fn right(&self, screen: &Screen) -> u16 {
        let is_edge = |row: &u16| LINE.into_iter().any(|at| cell(screen, at, *row).symbol == "╹");
        let Some(edge) = (0..screen.size().rows).rev().find(is_edge) else {
            return screen.size().cols;
        };
        let of_edge = |column: &u16| {
            let symbol = cell(screen, usize::from(*column), edge).symbol;
            symbol == "▀" || symbol == "╹"
        };
        (0..screen.size().cols).rev().find(of_edge).map_or(screen.size().cols, |last| last + 1)
    }

    fn line(&self, up: bool) -> Option<Nudge> {
        let key = KeyCode::Char(if up { 'y' } else { 'e' });
        Some(Nudge::Key(KeyInput::new(key, Modifiers::CTRL.union(Modifiers::ALT))))
    }

    fn more(&self, screen: &Screen, up: bool) -> Option<bool> {
        (!up).then(|| is_scrolled_up(screen))
    }

    fn leap(&self, screen: &Screen) -> Option<Nudge> {
        let last = KeyInput::new(KeyCode::End, Modifiers::ALT);
        // It passes over one that begins just above what shows.
        let begins_above = self.find(screen).first().is_some_and(|prompt| prompt.cut);
        (!begins_above && !is_scrolled_up(screen)).then_some(Nudge::Key(last))
    }

    fn leaps(&self) -> usize {
        1
    }

    fn end(&self) -> KeyInput {
        KeyInput::new(KeyCode::Char('g'), Modifiers::CTRL.union(Modifiers::ALT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::prompts::drawn::{found, screen};

    /// A row on the background of the program, with `text` in a block with
    /// this background and line.
    fn row(block: &str, line: &str, text: &str) -> String {
        format!("\x1b[48;2;8;8;8m  \x1b[{block}m\x1b[{line}m┃\x1b[39m  {text:<30}\x1b[0m")
    }

    const PROMPT: (&str, &str) = ("48;2;20;20;20", "38;2;118;153;254");

    #[test]
    fn prompts_are_told_from_tools_and_from_the_one_being_written() {
        let prompt = |text| row(PROMPT.0, PROMPT.1, text);
        let shown = screen(&[
            "a title",
            "an answer",
            &prompt(""),
            &prompt("Fix the tests"),
            &prompt(""),
            "",
            &row(PROMPT.0, "38;2;8;8;8", "$ cargo test"),
            "",
            &row("48;2;8;8;8", PROMPT.1, "not sent yet"),
        ]);
        assert_eq!(found(&OpenCodePrompts, &shown), [(2, 3)]);
        assert!(!OpenCodePrompts.find(&shown)[0].cut);
        assert!(OpenCodePrompts.leap(&shown).is_some());
    }

    #[test]
    fn right_below_the_title_a_prompt_may_be_cut() {
        let prompt = |text| row(PROMPT.0, PROMPT.1, text);
        let field = row("48;2;8;8;8", PROMPT.1, "");
        let shown = screen(&["a title", &prompt("and the docs"), &prompt(""), "an answer", &field]);
        assert!(OpenCodePrompts.find(&shown)[0].cut);
        assert_eq!(OpenCodePrompts.leap(&shown), None);
    }

    #[test]
    fn what_the_agent_asks_is_no_prompt() {
        let asked = |text| row(PROMPT.0, "38;2;35;52;75", text);
        let shown = screen(&[
            "a title",
            "",
            &row(PROMPT.0, PROMPT.1, "Which colour?"),
            "",
            &asked("Questions"),
            &asked("1. red"),
        ]);
        assert_eq!(found(&OpenCodePrompts, &shown), [(2, 1)]);
        assert_eq!(OpenCodePrompts.bottom(&shown), 3);
    }

    #[test]
    fn a_prompt_below_the_mouse_is_one_still() {
        let below = "\x1b[48;2;8;8;8m  \x1b[48;2;20;20;20m\x1b[38;2;118;153;254m┃\x1b[48;2;32;32;32m  Hi\x1b[0m";
        let field = row("48;2;8;8;8", PROMPT.1, "");
        assert_eq!(found(&OpenCodePrompts, &screen(&["a title", "", below, "", &field])), [(2, 1)]);
    }

    #[test]
    fn the_sidebar_is_left_out() {
        let shown = screen(&["an answer            Context", "  ╹▀▀▀▀▀▀▀▀▀▀▀       12 K"]);
        assert_eq!(OpenCodePrompts.right(&shown), 14);
        assert_eq!(OpenCodePrompts.right(&screen(&["an answer"])), screen(&[""]).size().cols);
    }

    #[test]
    fn it_leaps_only_from_the_end() {
        let shown = screen(&["", "", "", "", "", "", "", "", "      Jump to latest ↓"]);
        assert_eq!(OpenCodePrompts.leap(&shown), None);
        assert_eq!(OpenCodePrompts.more(&shown, false), Some(true));
        assert_eq!(OpenCodePrompts.more(&screen(&["an answer"]), false), Some(false));
    }
}
