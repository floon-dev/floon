//! What a terminal needs to know of the program in it to find the prompts
//! on its screen and to go from one to the next: who knows the program, a
//! coding agent, says so through [`Prompts`].

use crate::{KeyInput, PromptRows, Screen};

/// A program that takes prompts and shows them among its answers.
pub trait Prompts: Sync {
    /// Where prompts show on `screen`, from the top: those sent, not the
    /// one being written, nor one repeated in a header.
    fn find(&self, screen: &Screen) -> Vec<PromptRows>;

    /// The first row that is not covered by a header while a prompt is at
    /// the top.
    fn top(&self) -> u16 {
        0
    }

    /// The first column right of what scrolls: programs may have a sidebar.
    fn right(&self, screen: &Screen) -> u16 {
        screen.size().cols
    }

    /// The first row below what scrolls: that of the field to write in, or
    /// whatever it keeps above that.
    fn bottom(&self, screen: &Screen) -> u16 {
        screen.size().rows
    }

    /// The row that repeats the prompt above what shows, if one does.
    fn header(&self, _screen: &Screen) -> Option<u16> {
        None
    }

    /// Whether there is more above or below what shows, where the program
    /// scrolls by itself and `screen` tells: then nobody has to wait to see
    /// whether it still moves.
    fn more(&self, screen: &Screen, up: bool) -> Option<bool> {
        (up && self.header(screen).is_some()).then_some(true)
    }

    /// How the program, where it scrolls by itself, goes from `screen` to
    /// the prompt before what shows, in one step; `None` where it cannot,
    /// also where it would pass over one that begins above what shows.
    fn leap(&self, _screen: &Screen) -> Option<Nudge> {
        None
    }

    /// How many prompts it can go back over from the end that way.
    fn leaps(&self) -> usize {
        0
    }

    /// What scrolls it by exactly one row, where it scrolls by itself;
    /// `None` where it has nothing so exact.
    fn line(&self, _up: bool) -> Option<Nudge> {
        None
    }

    /// The key that takes it to the end of what it shows, where it scrolls
    /// by itself.
    fn end(&self) -> KeyInput;
}

/// Something done to a program so that it scrolls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nudge {
    Key(KeyInput),
    /// A click somewhere in this row.
    Click(u16),
    /// A turn of the wheel.
    Wheel {
        up: bool,
    },
}

/// The prompt to show, or the end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Goal {
    /// The one before the prompt shown last; at first, the last one there is
    /// up to the end of the screen.
    Earlier,
    /// The one after it, or what follows the last.
    Later,
    /// The last one that says `text`, but for as many as `later` that say
    /// the same after it; or `heading` in the answer to it.
    Said { text: String, later: usize, heading: Option<String> },
    /// The end, whatever the program still does.
    End,
}

/// How many characters tell one prompt from another: more are not compared,
/// as programs cut long ones.
const TOLD_BY: usize = 80;

/// The fewest characters of a line that is wrapped.
const WRAPPED: usize = 16;

/// A prompt's words, however a program wraps, indents and styles them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Words {
    text: String,
    /// There is more of it than is known.
    cut: bool,
}

impl Words {
    /// What a prompt that says `text` is told by.
    pub(crate) fn of(text: &str) -> Self {
        let words = |keep: fn(char) -> bool| {
            text.chars().filter(|c| keep(*c)).take(TOLD_BY).collect::<String>()
        };
        let letters = words(char::is_alphanumeric);
        // One of signs alone, such as `?`.
        let text = if letters.is_empty() { words(|c| !c.is_whitespace()) } else { letters };
        Self { text, cut: false }
    }

    /// The words of a prompt that reads `shown` on the screen, or that
    /// begins so if it is `cut` there.
    pub(crate) fn shown(shown: &str, cut: bool) -> Self {
        let cut = cut || shown.trim_end().ends_with('…');
        // Without the sign that marks a prompt.
        let words: String = shown.trim_start().chars().skip(1).collect();
        Self { cut, ..Self::of(&words) }
    }

    /// Whether a line that says all of `line` begins these: one that is
    /// wrapped goes on in the next.
    pub(crate) fn begin_with(&self, line: &str) -> bool {
        let line = Self::of(line).text;
        line == self.text || (line.len() >= WRAPPED && self.text.starts_with(&line))
    }

    /// Whether there is more of it than is known.
    pub(crate) fn is_cut(&self) -> bool {
        self.cut
    }

    /// Whether both are the same prompt's, as far as they are known.
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.text == other.text
            || (self.cut && !self.text.is_empty() && other.text.starts_with(&self.text))
            || (other.cut && !other.text.is_empty() && self.text.starts_with(&other.text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_is_told_by_its_words() {
        let asked = Words::of("Fix `main`:\n\n- the tests\n- the docs");
        assert!(asked.same(&Words::of("Fix main:   • the tests\n  • the docs")));
        assert!(!asked.same(&Words::of("Fix main")));
        assert!(asked.same(&Words { cut: true, ..Words::of("Fix main") }), "the rest is below");
        assert!(!asked.same(&Words { cut: true, ..Words::of("…") }));
        assert!(Words::of("?").same(&Words::of(" ? ")));
        assert!(!Words::of("yes").same(&Words::of("yes, go on")));
    }
}
