//! What narrows down a plugin's view: a field to search in, and choices
//! below it.
//!
//! ```text
//!  ⌕ Search tasks                          12 of 75
//!  Time 30 days ▾   Project floon ▾
//! ```
//!
//! Each choice is a menu, so that the line looks the same however many
//! options there are.

use crossterm::event::{KeyCode, KeyEvent};
use protocol::{PluginChoice, PluginSearch};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
};

use super::{ViewContext, file_search::SearchField, fill_rounded, put, text_width, truncate};
use crate::{
    hit::{Hit, HitMap, PluginHit},
    views::plugin_view::{PluginArea, whole_parts},
    widgets::TextInput,
};

/// Widest what is chosen from a menu shows.
const MAX_CHOSEN: u16 = 24;
/// Columns between two choices.
const APART: u16 = 2;
/// Columns between what the field is for and how much there is.
const APART_FROM_HINT: u16 = 3;
/// Widest the field gets.
const MAX_FIELD: u16 = 72;

/// Where the button of a choice is: the columns it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Place {
    pub choice: usize,
    pub x: u16,
    pub width: u16,
}

fn chosen(choice: &PluginChoice) -> String {
    let chosen = choice.chosen.and_then(|at| choice.options.get(at));
    chosen.map_or_else(String::new, |one| truncate(&one.title, MAX_CHOSEN.into()))
}

/// Where `choices` go in `width`: those of each line.
pub(super) fn places(choices: &[PluginChoice], width: u16) -> Vec<Vec<Place>> {
    let mut lines: Vec<Vec<Place>> = Vec::new();
    let mut x = 0;
    for (choice, of) in choices.iter().enumerate() {
        // The title, what is chosen and an arrow, a space between them.
        let needs = text_width(&of.title) + 1 + text_width(&chosen(of)) + 2 + 2;
        if lines.is_empty() || x + needs > width {
            lines.push(Vec::new());
            x = 0;
        }
        let line = lines.last_mut().expect("there is one");
        line.push(Place { choice, x, width: needs.min(width) });
        x += needs + APART;
    }
    lines
}

#[expect(clippy::too_many_arguments, reason = "where it is, how it is and what draws it")]
/// Draws the button of a choice at its `place` in `row`.
pub(super) fn draw(
    choice: &PluginChoice,
    place: &Place,
    row: Rect,
    selected: bool,
    hit: Hit,
    at: PluginArea,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let area = Rect { x: row.x + place.x, width: place.width, ..row }.intersection(row);
    let outside = at.outside(ctx);
    let lit = if selected {
        Some(ctx.theme.highlight)
    } else {
        ctx.hovered(hit).then_some(ctx.theme.hover)
    };
    if let Some(style) = lit {
        fill_rounded(buf, area, style, outside);
    }
    hits.add(area, hit);
    let (x, right) = (area.x + 1, area.right().saturating_sub(1));
    // On the highlight all text has its color.
    let quiet = if selected { Style::new() } else { ctx.theme.muted };
    let title = put(buf, x, row.y, &choice.title, quiet, right);
    let chosen = put(buf, title.right() + 1, row.y, &chosen(choice), Style::new(), right);
    put(buf, chosen.right() + 1, row.y, ctx.theme.icons.expanded, quiet, right + 1);
}

/// What a key did to the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Typed {
    /// It says something else now.
    Edited,
    /// Only the cursor moved, or nothing.
    Taken,
    /// The user goes to what was found: its first row, or the next line.
    Found,
    Below,
    /// The user is done with it.
    Left,
}

/// The field as this window has it. What is typed shows at once; the plugin
/// is asked for one text at a time, and then for the latest, so that it
/// never falls behind.
#[derive(Debug, Default)]
pub(super) struct Search {
    input: TextInput,
    /// What the plugin was asked for last.
    asked: String,
    /// It is not done with that.
    waits: bool,
}

impl Search {
    /// Takes over what the plugin says the field says, unless the user is
    /// `typing`: what they typed is newer.
    pub(super) fn show(&mut self, search: &PluginSearch, typing: bool) {
        if !typing && !self.waits && self.input.value() != search.text {
            self.input = TextInput::new(&search.text);
            self.asked.clone_from(&search.text);
        }
    }

    pub(super) fn key(&mut self, key: KeyEvent) -> Typed {
        match key.code {
            KeyCode::Esc if self.input.value().is_empty() => return Typed::Left,
            KeyCode::Esc => {
                self.input = TextInput::default();
                return Typed::Edited;
            }
            KeyCode::Enter => return Typed::Found,
            KeyCode::Down | KeyCode::Tab => return Typed::Below,
            _ => {}
        }
        let before = self.input.value().to_owned();
        self.input.handle_key(key);
        if self.input.value() == before { Typed::Taken } else { Typed::Edited }
    }

    pub(super) fn insert(&mut self, text: &str) {
        self.input.insert(text);
    }

    /// What to ask the plugin for now, if it is to be asked.
    pub(super) fn ask(&mut self) -> Option<String> {
        if self.waits || self.input.value() == self.asked {
            return None;
        }
        self.waits = true;
        self.input.value().clone_into(&mut self.asked);
        Some(self.asked.clone())
    }

    /// The plugin is done with what it was asked for.
    pub(super) fn answered(&mut self) {
        self.waits = false;
    }

    #[expect(clippy::too_many_arguments, reason = "where it is, how it is and what draws it")]
    /// Draws the field; returns where its cursor is while the user types.
    pub(super) fn draw(
        &self,
        search: &PluginSearch,
        stop: usize,
        (typing, inset): (bool, u16),
        row: Rect,
        at: PluginArea,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) -> Option<Position> {
        let row = Rect { width: row.width.min(MAX_FIELD), ..row };
        // How many there are lines up with what stands so much further in.
        let found = search.found.as_ref();
        let hint = search.hint.as_deref().unwrap_or("Search");
        // What it is for is said before how much there is.
        let empty = self.input.value().is_empty();
        let room = row.width.saturating_sub(SearchField::AROUND + inset);
        let room = room.saturating_sub(if empty { text_width(hint) + APART_FROM_HINT } else { 0 });
        let found = found.map(|found| if empty { whole_parts(found, room.into()) } else { found });
        let found = found.map(|found| found.to_owned() + &" ".repeat(inset.into()));
        let field = SearchField {
            input: &self.input,
            hint,
            count: found.as_deref(),
            typing,
            hit: Hit::Plugin(at.spot, PluginHit::Stop(stop)),
            outside: at.outside(ctx),
        };
        field.render(row, buf, ctx, hits)
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyModifiers;
    use protocol::PluginAction;

    use super::*;

    fn choice(title: &str, options: &[&str]) -> PluginChoice {
        let option = |title: &&str| PluginAction { title: (*title).into(), action: String::new() };
        PluginChoice {
            title: title.into(),
            options: options.iter().map(option).collect(),
            chosen: Some(0),
        }
    }

    #[test]
    fn choices_stand_beside_each_other_while_there_is_room() {
        let all = [choice("Time", &["30 days", "All"]), choice("Project", &["shop"])];
        let at = |choice, x, width| Place { choice, x, width };
        assert_eq!(places(&all, 80), [[at(0, 0, 16), at(1, 18, 16)]]);
        assert_eq!(places(&all, 30), [[at(0, 0, 16)], [at(1, 0, 16)]]);
        assert_eq!(places(&all, 10), [[at(0, 0, 10)], [at(1, 0, 10)]]);
        assert_eq!(places(&[], 20), Vec::<Vec<Place>>::new());
    }

    #[test]
    fn the_plugin_is_asked_for_the_latest_text_once_it_is_done() {
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let mut search = Search::default();
        assert_eq!(search.ask(), None, "nothing typed");
        assert_eq!(search.key(key(KeyCode::Char('a'))), Typed::Edited);
        assert_eq!(search.ask().as_deref(), Some("a"));
        search.key(key(KeyCode::Char('b')));
        search.key(key(KeyCode::Char('c')));
        assert_eq!(search.ask(), None, "one at a time");
        // What it says by then is of before.
        let says = |text: &str| PluginSearch { text: text.into(), ..PluginSearch::default() };
        search.show(&says("a"), false);
        assert_eq!(search.input.value(), "abc");
        search.answered();
        assert_eq!(search.ask().as_deref(), Some("abc"));
        search.answered();
        assert_eq!(search.ask(), None);
        // Changed elsewhere, it follows, but never while the user types.
        search.show(&says("other"), true);
        assert_eq!(search.input.value(), "abc");
        search.show(&says("other"), false);
        assert_eq!(search.input.value(), "other");
        assert_eq!(search.ask(), None);
        assert_eq!(search.key(key(KeyCode::Esc)), Typed::Edited);
        assert_eq!(search.key(key(KeyCode::Esc)), Typed::Left);
    }
}
