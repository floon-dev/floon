//! A cell's value shown whole, over the rows: JSON laid out on indented,
//! coloured lines, or as stored; a long value scrolls.
//!
//! ```text
//! ╭ meta_data json ────────────────────────────────────╮
//! │                                                    │
//! │   Formatted  Raw          First 400 of 3,772 chars │
//! │                                                    │
//! │   ▒ {                                           ┃▒ │
//! │   ▒   "custom": {                               ┃▒ │
//! │   ▒     "name": "Cityprint"                      ▒ │
//! │                                                    │
//! │                                   Copy    Close    │
//! │                                                    │
//! ╰────────────────────────────────────────────────────╯
//! ```

use crossterm::event::{KeyCode, KeyEvent};
use model::ProjectColor;
use protocol::{Cell, ColumnInfo};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Rect},
    style::{Modifier, Style},
};

use super::{
    ViewContext, dialog_buttons, floating_card, grid::grouped, list_scrollbar, put, text_width,
};
use crate::{
    hit::{Hit, HitMap, TableHit},
    json::{self, Kind, Line},
    widgets::ListScroll,
};

/// What a key asks of the value shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueOutcome {
    None,
    Copy,
    Close,
}

/// The value whole, where a page cut it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whole {
    /// The cell holds it all.
    InCell,
    /// To ask for.
    Wanted,
    Asked,
    Read(Cell),
    /// Not to be read: why.
    Failed(String),
}

/// The value shown whole: which, how, and how far it is scrolled.
#[derive(Debug, Clone)]
pub struct ValueView {
    /// Its row and column.
    at: (usize, usize),
    pub whole: Whole,
    /// As stored, rather than laid out.
    raw: bool,
    scroll: ListScroll,
    /// The rows laid out, to draw, copy and scroll by.
    rows: Vec<Line>,
    /// What they were laid out for: the width, raw, and the value read
    /// whole; laid out again only when that changes.
    laid: Option<(u16, bool, bool)>,
    /// Whether the value is JSON.
    json: bool,
}

impl ValueView {
    /// The value of `row` at `column`; `cut` if its cell holds only its
    /// start.
    #[must_use]
    pub fn new((row, column): (usize, usize), cut: bool) -> Self {
        Self {
            at: (row, column),
            whole: if cut { Whole::Wanted } else { Whole::InCell },
            raw: false,
            scroll: ListScroll::default(),
            rows: Vec::new(),
            laid: None,
            json: false,
        }
    }

    /// Its row and column.
    #[must_use]
    pub fn at(&self) -> (usize, usize) {
        self.at
    }

    /// The value whole, once read.
    #[must_use]
    pub fn read(&self) -> Option<&Cell> {
        match &self.whole {
            Whole::Read(cell) => Some(cell),
            _ => None,
        }
    }

    /// Shows JSON as stored, or laid out again.
    pub fn switch(&mut self) {
        self.show_raw(!self.raw);
    }

    /// Shows JSON as stored if `raw`, else laid out.
    pub fn show_raw(&mut self, raw: bool) {
        if self.raw != raw {
            self.raw = raw;
            self.scroll.reset();
        }
    }

    /// Whether it shows JSON laid out.
    fn formatted(&self) -> bool {
        self.json && !self.raw
    }

    /// What is shown, to copy: laid out as shown, else as stored.
    #[must_use]
    pub fn shown_text(&self, stored: String) -> String {
        if self.formatted() { json::text(&self.rows) } else { stored }
    }

    pub fn key(&mut self, key: KeyEvent) -> ValueOutcome {
        let page = isize::try_from(self.scroll.page()).unwrap_or(1);
        match key.code {
            KeyCode::Char('c') => return ValueOutcome::Copy,
            KeyCode::Char('f') => self.switch(),
            KeyCode::Up => self.scroll.by(-1),
            KeyCode::Down => self.scroll.by(1),
            KeyCode::PageUp => self.scroll.by(-page),
            KeyCode::PageDown => self.scroll.by(page),
            KeyCode::Home => self.scroll.reset(),
            KeyCode::End => self.scroll.by(isize::MAX),
            _ => return ValueOutcome::Close,
        }
        ValueOutcome::None
    }

    pub fn wheel(&mut self, delta: isize) {
        self.scroll.by(delta);
    }

    pub fn grab(&mut self, row: u16) -> Option<u16> {
        self.scroll.grab(row, self.rows.len())
    }

    pub fn drag(&mut self, row: u16, grab: u16) {
        self.scroll.drag(row, grab, self.rows.len());
    }
}

/// From the dialog's edges to its content, its frame included: columns,
/// rows.
const PAD: (u16, u16) = (3, 2);

/// Draws `cell` of `column` whole over `body`.
pub fn render(
    view: &mut ValueView,
    cell: &Cell,
    column: &ColumnInfo,
    body: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let cell = view.read().cloned().unwrap_or_else(|| cell.clone());
    let readable = !matches!(cell, Cell::Null | Cell::Bytes(_));
    // As wide as the rows allow up to a comfortable measure; as tall as
    // the text, up to most of the rows, then it scrolls.
    let width = body.width.saturating_sub(8).min(100);
    // The code's room: a column of space each side, and the scrollbar.
    let code_width = width.saturating_sub(2 * PAD.0 + 3);
    let laid = (code_width, view.raw, view.read().is_some());
    if view.laid != Some(laid) {
        lay_out(view, &cell, code_width);
        view.laid = Some(laid);
    }
    let shown = match (&view.whole, &cell) {
        (Whole::Failed(why), _) => Some(why.clone()),
        (Whole::Wanted | Whole::Asked, _) => Some("Reading the rest…".to_owned()),
        (_, Cell::Cut { start, chars }) => {
            let start = start.chars().count() as u64;
            Some(format!("First {} of {} characters", grouped(start), grouped(*chars)))
        }
        _ => None,
    };
    let toolbar = view.json || shown.is_some();
    let note = shown;

    // The frame and padding, the buttons and the toolbar, each with a gap.
    let chrome = 2 * PAD.1 + 2 + if toolbar { 2 } else { 0 };
    let most = (body.height * 3 / 4).max(chrome + 3).min(body.height);
    let rows = u16::try_from(view.rows.len()).unwrap_or(u16::MAX);
    let height = rows.saturating_add(chrome + 2).min(most);
    let area = super::centered(body, width, height);
    let inner = area.inner(Margin::new(PAD.0, PAD.1));

    // The column's name on the border, its type beside it.
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let name = super::truncate(&column.name, usize::from(inner.width / 2));
    floating_card(buf, area, (&name, inner.x, bold), ctx.theme.float_border, ctx.theme.surface);
    let type_x = inner.x + text_width(&name) + 1;
    put(buf, type_x, area.y, &format!("{} ", column.type_name), ctx.theme.muted, inner.right());
    hits.add(area, Hit::Table(TableHit::Value));

    let mut y = inner.y;
    if toolbar {
        if view.json {
            render_modes(view.raw, (inner.x, y), buf, ctx, hits);
        }
        if let Some(note) = &note {
            let x = inner.right().saturating_sub(text_width(note));
            put(buf, x, y, note, ctx.theme.muted, inner.right());
        }
        y += 2;
    }

    // The value on an inset, its scrollbar at the inset's right edge.
    let code = Rect::new(inner.x, y, inner.width, inner.bottom().saturating_sub(y + 2));
    buf.set_style(code, ctx.theme.group);
    let text_area = Rect::new(code.x + 1, code.y + 1, code_width, code.height.saturating_sub(2));
    let track = Rect::new(code.right().saturating_sub(1), text_area.y, 1, text_area.height);
    let first = view.scroll.layout(text_area.height, track, view.rows.len(), None);
    for (y, row) in (text_area.y..text_area.bottom()).zip(view.rows.iter().skip(first)) {
        let mut x = text_area.x + u16::try_from(row.indent).unwrap_or(0);
        for (kind, piece) in &row.pieces {
            let style = if readable { style(*kind, ctx) } else { ctx.theme.muted };
            x = put(buf, x, y, piece, style, text_area.right()).right();
        }
    }
    let scrollbar = Hit::Table(TableHit::ValueScrollbar);
    list_scrollbar(&view.scroll, view.rows.len(), scrollbar, buf, ctx, hits);

    let buttons = [
        (Hit::Table(TableHit::ValueCopy), "Copy", false),
        (Hit::Table(TableHit::ValueClose), "Close", true),
    ];
    dialog_buttons(&buttons, inner, buf, ctx, hits);
}

/// Lays `cell` out in rows of `width` columns: JSON on indented lines
/// unless asked raw, other text as it is.
fn lay_out(view: &mut ValueView, cell: &Cell, width: u16) {
    let text = match cell {
        Cell::Null => "NULL".to_owned(),
        Cell::Bytes(size) => format!("Binary data, {}", super::grid::bytes(*size)),
        cell => cell.text().unwrap_or_default().replace('\r', ""),
    };
    // Whatever the column's type: MariaDB's JSON reads as a blob.
    view.json = !matches!(cell, Cell::Null | Cell::Bytes(_)) && json::is_json(&text);
    let lines = if view.formatted() {
        json::format(&text)
    } else {
        super::grid::wrap(&text, usize::from(width))
            .into_iter()
            .map(|line| Line { pieces: vec![(Kind::Other, line)], ..Line::new(0) })
            .collect()
    };
    view.rows = json::wrap(&lines, usize::from(width));
}

/// The two ways to show JSON, side by side, the one shown marked.
fn render_modes(
    raw: bool,
    (x, y): (u16, u16),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let mut x = x;
    for (label, as_raw) in [(" Formatted ", false), (" Raw ", true)] {
        let hit = Hit::Table(TableHit::ValueRaw(as_raw));
        let style = match (as_raw == raw, ctx.hovered(hit)) {
            (true, _) => ctx.theme.active.add_modifier(Modifier::BOLD),
            (false, true) => ctx.theme.hover,
            (false, false) => ctx.theme.muted,
        };
        let drawn = put(buf, x, y, label, style, x + text_width(label));
        hits.add(drawn, hit);
        x = drawn.right();
    }
}

/// The colour of a piece of JSON, as the console colours SQL.
fn style(kind: Kind, ctx: &ViewContext<'_>) -> Style {
    let colour = |color| Style::new().fg(ctx.theme.project_color(color));
    match kind {
        Kind::Key => colour(ProjectColor::Violet),
        Kind::Text => colour(ProjectColor::Green),
        Kind::Number => colour(ProjectColor::Cyan),
        Kind::Literal => colour(ProjectColor::Orange),
        Kind::Punctuation => ctx.theme.muted,
        Kind::Other => Style::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_what_is_laid_out_with_broken_lines_whole() {
        let mut view = ValueView::new((0, 0), false);
        let cell = Cell::Text(r#"{"key": "a long text value", "n": [1, 2]}"#.into());
        lay_out(&mut view, &cell, 16);
        assert_eq!(
            view.shown_text(String::new()),
            "{\n  \"key\": \"a long text value\",\n  \"n\": [\n    1,\n    2\n  ]\n}"
        );
        view.show_raw(true);
        lay_out(&mut view, &cell, 16);
        assert_eq!(view.shown_text("as stored".into()), "as stored");
    }

    #[test]
    fn a_cut_value_is_read_whole() {
        assert_eq!(ValueView::new((3, 1), true).whole, Whole::Wanted);
        assert_eq!(ValueView::new((3, 1), false).whole, Whole::InCell);
    }
}
