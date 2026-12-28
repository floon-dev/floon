//! The Output of a query console: what ran, as it was written, each with
//! how it went, the last at the bottom.
//!
//! ```text
//! shop> UPDATE users
//!       SET name = 'Ana'
//!       WHERE id = 1
//!   ✓ 1 row changed · 4 ms
//! ```

use std::time::Instant;

use model::ProjectColor;
use ratatui::{buffer::Buffer, layout::Rect, style::Style};
use sql::{Dialect, TokenKind};
use unicode_width::UnicodeWidthChar;

use super::{ViewContext, grouped, list_scrollbar, put, sheet, text_width, took, wrap};
use crate::{
    hit::{Hit, HitMap, SheetHit},
    widgets::ListScroll,
};

/// Entries kept.
const KEPT: usize = 200;

/// Spaces a tab is.
const TAB: usize = 4;

/// How a statement went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Running(Instant),
    Rows {
        millis: u64,
    },
    Done {
        changed: u64,
        millis: u64,
    },
    Failed(String),
    /// The database asks first, saying this.
    Confirm(String),
}

#[derive(Debug)]
enum Entry {
    Ran(Ran),
    /// Said of what ran, as why the rest did not.
    Note(String),
}

#[derive(Debug)]
struct Ran {
    sql: String,
    state: RunState,
    /// The statement laid out, for the width it is of.
    laid: Option<(usize, Vec<SqlLine>)>,
}

/// A line of a statement: its pieces, each of one kind.
type SqlLine = Vec<(TokenKind, String)>;

#[derive(Debug)]
pub struct Output {
    dialect: Dialect,
    entries: Vec<Entry>,
    scroll: ListScroll,
    /// Lines there were in the last frame.
    total: usize,
    /// Stays at the end as more runs, until scrolled away from it.
    follows: bool,
}

impl Output {
    #[must_use]
    pub fn new(dialect: Dialect) -> Self {
        Self {
            dialect,
            entries: Vec::new(),
            scroll: ListScroll::default(),
            total: 0,
            follows: true,
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.follows = true;
    }

    /// `sql` runs, or was done.
    pub fn ran(&mut self, sql: String, state: RunState) {
        self.add(Entry::Ran(Ran { sql, state, laid: None }));
    }

    pub fn note(&mut self, text: String) {
        self.add(Entry::Note(text));
    }

    fn add(&mut self, entry: Entry) {
        if self.entries.len() >= KEPT {
            self.entries.remove(0);
        }
        self.entries.push(entry);
        self.follows = true;
    }

    /// How the statement that ran last goes now.
    pub fn set_state(&mut self, state: RunState) {
        let last = self.entries.iter_mut().rev().find_map(|entry| match entry {
            Entry::Ran(ran) => Some(ran),
            Entry::Note(_) => None,
        });
        if let Some(ran) = last {
            ran.state = state;
        }
    }

    /// Scrolls by `lines`.
    pub fn scroll(&mut self, lines: isize) {
        self.scroll.by(lines);
        self.scrolled();
    }

    /// Scrolls to the start, or to the end.
    pub fn scroll_to(&mut self, end: bool) {
        self.scroll.offset = if end { self.total } else { 0 };
        self.scrolled();
    }

    /// Lines a page is.
    #[must_use]
    pub fn page(&self) -> isize {
        isize::try_from(self.scroll.page()).unwrap_or(isize::MAX)
    }

    /// A press on its scrollbar at screen row `row`: how far below the
    /// thumb's top it is held, if there is one.
    pub fn grab(&mut self, row: u16) -> Option<u16> {
        let grab = self.scroll.grab(row, self.total)?;
        self.scrolled();
        Some(grab)
    }

    /// Drags the scrollbar's thumb, held `grab` rows below its top, to
    /// screen row `row`.
    pub fn drag(&mut self, row: u16, grab: u16) {
        self.scroll.drag(row, grab, self.total);
        self.scrolled();
    }

    fn scrolled(&mut self) {
        let last = self.total.saturating_sub(self.scroll.page());
        self.scroll.offset = self.scroll.offset.min(last);
        self.follows = self.scroll.offset == last;
    }

    /// Draws it in `area`, each statement after the name of its database.
    pub fn render(
        &mut self,
        name: &str,
        area: Rect,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) {
        hits.add(area, Hit::Sheet(SheetHit::OutputText));
        // A margin on both sides, and the scrollbar at the edge.
        let text = Rect { x: area.x + 2, width: area.width.saturating_sub(4).max(1), ..area };
        let width = usize::from(text.width);
        let lines = lines(&mut self.entries, self.dialect, name, width, ctx);
        self.total = lines.len();
        if self.follows {
            self.scroll.offset = self.total;
        }
        let track = Rect::new(area.right().saturating_sub(1), area.y, 1, area.height);
        let first = self.scroll.layout(area.height, track, self.total, None);
        for (y, line) in (text.y..text.bottom()).zip(lines.iter().skip(first)) {
            let mut x = text.x;
            match line {
                Line::Blank => {}
                Line::Sql { prompt, indent, pieces } => {
                    let accent = Style::new().fg(ctx.theme.accent);
                    if let Some(prompt) = prompt {
                        put(buf, x, y, prompt, accent, text.right());
                    }
                    x += indent;
                    for (kind, piece) in *pieces {
                        let style = sheet::sql_style(*kind, ctx).unwrap_or_default();
                        x = put(buf, x, y, piece, style, text.right()).right();
                    }
                }
                Line::Said { text: said, style, asks } => {
                    x = put(buf, x + 2, y, said, *style, text.right()).right();
                    // The one asked about runs once agreed.
                    if *asks {
                        let hit = Hit::Sheet(SheetHit::Confirm);
                        let style =
                            if ctx.hovered(hit) { ctx.theme.hover } else { ctx.theme.button };
                        let button = put(buf, x + 2, y, " Run anyway ", style, text.right());
                        hits.add(button, hit);
                    }
                }
            }
        }
        let bar = Hit::Sheet(SheetHit::OutputScrollbar);
        list_scrollbar(&self.scroll, self.total, bar, buf, ctx, hits);
    }

    #[cfg(test)]
    pub fn states(&self) -> Vec<(&str, &RunState)> {
        let ran = self.entries.iter().filter_map(|entry| match entry {
            Entry::Ran(ran) => Some((ran.sql.as_str(), &ran.state)),
            Entry::Note(_) => None,
        });
        ran.collect()
    }

    #[cfg(test)]
    pub fn notes(&self) -> Vec<&str> {
        let notes = self.entries.iter().filter_map(|entry| match entry {
            Entry::Note(text) => Some(text.as_str()),
            Entry::Ran(_) => None,
        });
        notes.collect()
    }
}

/// All lines of `entries`, `width` columns wide.
fn lines<'a>(
    entries: &'a mut [Entry],
    dialect: Dialect,
    name: &str,
    width: usize,
    ctx: &ViewContext<'_>,
) -> Vec<Line<'a>> {
    let prompt = format!("{name}> ");
    let wide = usize::from(text_width(&prompt));
    // The statement stands beside its prompt, or below a long one.
    let beside = wide * 3 <= width;
    let indent = if beside { wide } else { 2 };
    let room = width.saturating_sub(indent);
    let indent = u16::try_from(indent).unwrap_or(u16::MAX);
    let mut lines = Vec::new();
    let mut long_before = false;
    for (index, entry) in entries.iter_mut().enumerate() {
        let (sql, (said, style, asks)) = match entry {
            Entry::Ran(ran) => {
                let said = said(&ran.state, ctx);
                (ran.lines(dialect, room), said)
            }
            Entry::Note(text) => {
                let style = Style::new().fg(ctx.theme.attention);
                (&[][..], (text.clone(), style, false))
            }
        };
        // Those of several lines stand apart.
        let long = sql.len() > 1;
        if index > 0 && (long || long_before) && !sql.is_empty() {
            lines.push(Line::Blank);
        }
        long_before = long;
        let mut prompt = Some(prompt.clone());
        if !beside && !sql.is_empty() {
            lines.push(Line::Sql { prompt: prompt.take(), indent, pieces: &[] });
        }
        for pieces in sql {
            lines.push(Line::Sql { prompt: prompt.take(), indent, pieces });
        }
        // Beside the button, where there is one.
        let room = width.saturating_sub(if asks { 18 } else { 2 });
        for (index, text) in wrap(&said, room).into_iter().enumerate() {
            lines.push(Line::Said { text, style, asks: asks && index == 0 });
        }
    }
    lines
}

/// A line as drawn.
enum Line<'a> {
    Blank,
    Sql {
        prompt: Option<String>,
        indent: u16,
        pieces: &'a [(TokenKind, String)],
    },
    /// How it went; with a button to run it all the same if it `asks`.
    Said {
        text: String,
        style: Style,
        asks: bool,
    },
}

impl Ran {
    /// The statement in lines of `width` columns, laid out anew only for
    /// another width.
    fn lines(&mut self, dialect: Dialect, width: usize) -> &[SqlLine] {
        if self.laid.as_ref().is_none_or(|(of, _)| *of != width) {
            self.laid = Some((width, lay_out(&self.sql, dialect, width)));
        }
        self.laid.as_ref().map_or(&[], |(_, lines)| lines)
    }
}

/// How it went, in words; and whether it asks first.
fn said(state: &RunState, ctx: &ViewContext<'_>) -> (String, Style, bool) {
    let green = Style::new().fg(ctx.theme.project_color(ProjectColor::Green));
    match state {
        RunState::Running(_) => ("Running…".to_owned(), ctx.theme.muted, false),
        RunState::Rows { millis } => {
            (format!("✓ Rows in Result · {}", took(*millis)), green, false)
        }
        RunState::Done { changed, millis } => {
            let what = match changed {
                0 if *millis == 0 => "✓ Done".to_owned(),
                0 => format!("✓ Done · {}", took(*millis)),
                1 => format!("✓ 1 row changed · {}", took(*millis)),
                n => format!("✓ {} rows changed · {}", grouped(*n), took(*millis)),
            };
            (what, green, false)
        }
        RunState::Failed(message) => {
            (format!("✗ {message}"), Style::new().fg(ctx.theme.danger), false)
        }
        RunState::Confirm(message) => {
            (format!("? {message}"), Style::new().fg(ctx.theme.attention), true)
        }
    }
}

/// The part of `text` at `start..end`, a statement, as it was written but
/// for the indent it all has.
#[must_use]
pub fn as_written(text: &str, start: usize, end: usize) -> String {
    let line = &text[..start];
    let before = &line[line.rfind('\n').map_or(0, |at| at + 1)..];
    let indent = if before.trim().is_empty() { before.chars().count() } else { 0 };
    let mut lines = text[start..end].split('\n');
    let mut written = lines.next().unwrap_or_default().to_owned();
    for line in lines {
        let extra = line.chars().take(indent).take_while(|c| *c == ' ' || *c == '\t').count();
        written.push('\n');
        // Spaces and tabs are a byte each.
        written.push_str(&line[extra..]);
    }
    written
}

/// `sql` in lines of `width` columns at most, in the lines it has: longer
/// ones broken after a space or a comma where they can be, their indent
/// kept.
fn lay_out(sql: &str, dialect: Dialect, width: usize) -> Vec<SqlLine> {
    let width = width.max(8);
    let tokens = sql::tokens(sql, dialect);
    let mut tokens = tokens.iter().peekable();
    let mut lines = Vec::new();
    let mut line: Vec<(TokenKind, char)> = Vec::new();
    for (at, c) in sql.char_indices() {
        while tokens.peek().is_some_and(|token| token.range.end <= at) {
            tokens.next();
        }
        let kind = match tokens.peek() {
            Some(token) if token.range.contains(&at) => token.kind,
            _ => TokenKind::Symbol,
        };
        match c {
            '\n' => break_line(&std::mem::take(&mut line), width, &mut lines),
            '\t' => line.extend([(kind, ' '); TAB]),
            c if c.is_control() => {}
            c => line.push((kind, c)),
        }
    }
    break_line(&line, width, &mut lines);
    lines
}

/// Adds `line` to `lines`, in as many as it takes.
fn break_line(line: &[(TokenKind, char)], width: usize, lines: &mut Vec<SqlLine>) {
    let indent = line.iter().take_while(|(_, c)| *c == ' ').count();
    let indent = if indent * 2 > width { 0 } else { indent };
    let mut rest = line;
    let mut lead = 0;
    loop {
        let mut columns = lead;
        let fits = rest
            .iter()
            .take_while(|(_, c)| {
                columns += c.width().unwrap_or(0);
                columns <= width
            })
            .count();
        let cut = if fits == rest.len() {
            fits
        } else {
            // What is only indent is no place to break at.
            let text = rest.iter().take_while(|(_, c)| *c == ' ').count();
            (text + 1..=fits)
                .rev()
                .find(|cut| matches!(rest[cut - 1].1, ' ' | ','))
                .unwrap_or(fits.max(1))
        };
        let mut pieces: SqlLine = Vec::new();
        if lead > 0 {
            pieces.push((TokenKind::Symbol, " ".repeat(lead)));
        }
        for (kind, c) in &rest[..cut] {
            match pieces.last_mut() {
                Some((last, piece)) if last == kind => piece.push(*c),
                _ => pieces.push((*kind, c.to_string())),
            }
        }
        lines.push(pieces);
        rest = &rest[cut..];
        if rest.is_empty() {
            return;
        }
        lead = indent;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn laid(sql: &str, width: usize) -> Vec<String> {
        let lines = lay_out(sql, Dialect::MySql, width);
        lines.into_iter().map(|line| line.into_iter().map(|(_, piece)| piece).collect()).collect()
    }

    #[test]
    fn a_statement_keeps_its_lines_and_breaks_long_ones() {
        let sql = "UPDATE a\nSET b = 1\nWHERE c IN (\n  'one','two','three')";
        assert_eq!(laid(sql, 40), sql.split('\n').collect::<Vec<_>>());
        assert_eq!(
            laid(sql, 14),
            ["UPDATE a", "SET b = 1", "WHERE c IN (", "  'one','two',", "  'three')"]
        );
        assert_eq!(laid("select abcdefghijkl", 10), ["select ", "abcdefghij", "kl"]);
        assert_eq!(laid("select '日本語日本語'", 10), ["select ", "'日本語日", "本語'"]);
    }

    #[test]
    fn a_word_broken_in_two_keeps_its_colour() {
        let lines = lay_out("select 'abc def ghi'", Dialect::MySql, 12);
        assert_eq!(lines[0][0].0, TokenKind::Keyword);
        assert_eq!(lines[1], [(TokenKind::Text, "def ghi'".to_owned())]);
    }

    #[test]
    fn a_statement_is_told_without_the_indent_it_all_has() {
        let text = "select 1;\n    update a\n      set b = 1\n  where c;";
        let start = text.find("update").unwrap();
        assert_eq!(as_written(text, start, text.len() - 1), "update a\n  set b = 1\nwhere c");
        assert_eq!(as_written("a; b\n  c", 3, 8), "b\n  c", "not alone on its line");
    }

    #[test]
    fn it_stays_at_the_end_until_scrolled() {
        let mut output = Output::new(Dialect::MySql);
        output.total = 50;
        output.scroll.layout(10, Rect::new(0, 0, 1, 10), 50, None);
        output.scroll_to(true);
        assert!(output.follows);
        output.scroll(-3);
        assert!(!output.follows);
        assert_eq!(output.scroll.offset, 37);
        output.scroll(3);
        assert!(output.follows, "back at the end");
        output.scroll_to(false);
        output.ran("COMMIT".into(), RunState::Done { changed: 0, millis: 0 });
        assert!(output.follows, "what runs shows");
    }
}
