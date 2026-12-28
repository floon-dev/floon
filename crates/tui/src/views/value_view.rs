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
use protocol::{Cell, ColumnInfo, DatabaseReply};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Rect},
    style::{Modifier, Style},
};

use super::{
    ViewContext, dialog_buttons, file_size, floating_card, grouped, list_scrollbar, put,
    text_width, wrap,
};
use crate::{
    hit::{Hit, HitMap, SheetHit},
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
enum Whole {
    /// The cell holds it all.
    InCell,
    /// To ask for.
    Wanted,
    Asked,
    Read(Cell),
    /// Not to be read: why.
    Failed(String),
}

/// A cell's value shown whole: the cell as it was when opened, whatever
/// the grid does since; how it is shown, and how far scrolled.
#[derive(Debug, Clone)]
pub struct ValueView {
    /// Its row and column.
    at: (usize, usize),
    cell: Cell,
    column: ColumnInfo,
    whole: Whole,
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
    /// The value of `cell`, at `at`, of `column`; read whole if the cell
    /// holds only its start.
    #[must_use]
    pub fn new(at: (usize, usize), cell: Cell, column: ColumnInfo) -> Self {
        let whole = if matches!(cell, Cell::Cut { .. }) { Whole::Wanted } else { Whole::InCell };
        Self {
            at,
            cell,
            column,
            whole,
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

    /// Whether the rest of it is to be asked for.
    #[must_use]
    pub fn wants_whole(&self) -> bool {
        self.whole == Whole::Wanted
    }

    /// The rest was asked for; or cannot be, for why.
    pub fn asked(&mut self, asked: Result<(), String>) {
        self.whole = match asked {
            Ok(()) => Whole::Asked,
            Err(why) => Whole::Failed(why),
        };
    }

    /// The database answered what was asked: the value whole, or why not.
    pub fn answered(&mut self, reply: &DatabaseReply) {
        self.whole = match reply {
            DatabaseReply::Value { cell, .. } => Whole::Read(cell.clone()),
            DatabaseReply::Failed { message } => Whole::Failed(message.clone()),
            _ => return,
        };
    }

    /// The value as known: whole once read, else as the cell has it.
    fn shown_cell(&self) -> &Cell {
        match &self.whole {
            Whole::Read(cell) => cell,
            _ => &self.cell,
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

    /// What is shown, to copy: laid out as shown, else as stored.
    #[must_use]
    pub fn copy_text(&self) -> String {
        if self.json && !self.raw {
            return json::text(&self.rows);
        }
        match self.shown_cell() {
            Cell::Null => "NULL".to_owned(),
            Cell::Bytes(size) => format!("{size} bytes"),
            cell => cell.text().unwrap_or_default().to_owned(),
        }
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

    /// Lays the value out in rows of `width` columns, unless it is laid
    /// out so already.
    fn lay_out(&mut self, width: u16) {
        let laid = (width, self.raw, matches!(self.whole, Whole::Read(_)));
        if self.laid == Some(laid) {
            return;
        }
        let (json, rows) = lay_out(self.shown_cell(), width, self.raw);
        (self.json, self.rows, self.laid) = (json, rows, Some(laid));
    }
}

/// From the dialog's edges to its content, its frame included: columns,
/// rows.
const PAD: (u16, u16) = (3, 2);

/// Draws the value whole over `body`.
pub fn render(
    view: &mut ValueView,
    body: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    // As wide as the rows allow up to a comfortable measure; as tall as
    // the text, up to most of the rows, then it scrolls.
    let width = body.width.saturating_sub(8).min(100);
    // The code's room: a column of space each side, and the scrollbar.
    let code_width = width.saturating_sub(2 * PAD.0 + 3);
    view.lay_out(code_width);
    let readable = !matches!(view.shown_cell(), Cell::Null | Cell::Bytes(_));
    let note = match (&view.whole, view.shown_cell()) {
        (Whole::Failed(why), _) => Some(why.clone()),
        (Whole::Wanted | Whole::Asked, _) => Some("Reading the rest…".to_owned()),
        (_, Cell::Cut { start, chars }) => {
            let start = start.chars().count() as u64;
            Some(format!("First {} of {} characters", grouped(start), grouped(*chars)))
        }
        _ => None,
    };
    let toolbar = view.json || note.is_some();

    // The frame and padding, the buttons and the toolbar, each with a gap.
    let chrome = 2 * PAD.1 + 2 + if toolbar { 2 } else { 0 };
    let most = (body.height * 3 / 4).max(chrome + 3).min(body.height);
    let rows = u16::try_from(view.rows.len()).unwrap_or(u16::MAX);
    let height = rows.saturating_add(chrome + 2).min(most);
    let area = super::centered(body, width, height);
    let inner = area.inner(Margin::new(PAD.0, PAD.1));

    // The column's name on the border, its type beside it.
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let name = super::truncate(&view.column.name, usize::from(inner.width / 2));
    floating_card(buf, area, (&name, inner.x, bold), ctx.theme.float_border, ctx.theme.surface);
    let type_x = inner.x + text_width(&name) + 1;
    let type_name = format!("{} ", view.column.type_name);
    put(buf, type_x, area.y, &type_name, ctx.theme.muted, inner.right());
    hits.add(area, Hit::Sheet(SheetHit::Value));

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
            let style = if readable { json_style(*kind, ctx) } else { ctx.theme.muted };
            x = put(buf, x, y, piece, style, text_area.right()).right();
        }
    }
    let scrollbar = Hit::Sheet(SheetHit::ValueScrollbar);
    list_scrollbar(&view.scroll, view.rows.len(), scrollbar, buf, ctx, hits);

    let buttons = [
        (Hit::Sheet(SheetHit::ValueCopy), "Copy", false),
        (Hit::Sheet(SheetHit::ValueClose), "Close", true),
    ];
    dialog_buttons(&buttons, inner, buf, ctx, hits);
}

/// `cell` laid out in rows of `width` columns: JSON on indented lines
/// unless asked `raw`, other text wrapped between words. Whether it is
/// JSON, whatever its column's type: MariaDB's JSON reads as a blob.
fn lay_out(cell: &Cell, width: u16, raw: bool) -> (bool, Vec<Line>) {
    let plain = |text: &str| {
        wrap(text, usize::from(width))
            .into_iter()
            .map(|line| Line { pieces: vec![(Kind::Other, line)], ..Line::new(0) })
            .collect()
    };
    let text = match cell {
        Cell::Null => return (false, plain("NULL")),
        Cell::Bytes(size) => return (false, plain(&format!("Binary data, {}", file_size(*size)))),
        cell => cell.text().unwrap_or_default().replace('\r', ""),
    };
    let json = json::is_json(&text);
    if json && !raw {
        (json, json::wrap(&json::format(&text), usize::from(width)))
    } else {
        (json, plain(&text))
    }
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
        let hit = Hit::Sheet(SheetHit::ValueRaw(as_raw));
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
pub(super) fn json_style(kind: Kind, ctx: &ViewContext<'_>) -> Style {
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

    fn column() -> ColumnInfo {
        ColumnInfo {
            name: "meta".into(),
            type_name: "json".into(),
            nullable: true,
            key: false,
            numeric: false,
            binary: false,
            default: None,
            ..ColumnInfo::default()
        }
    }

    #[test]
    fn copies_what_is_laid_out_with_broken_lines_whole() {
        let cell = Cell::Text(r#"{"key": "a long text value", "n": [1, 2]}"#.into());
        let mut view = ValueView::new((0, 0), cell, column());
        view.lay_out(16);
        assert_eq!(
            view.copy_text(),
            "{\n  \"key\": \"a long text value\",\n  \"n\": [\n    1,\n    2\n  ]\n}"
        );
        view.show_raw(true);
        view.lay_out(16);
        assert_eq!(view.copy_text(), r#"{"key": "a long text value", "n": [1, 2]}"#);
    }

    #[test]
    fn a_cut_value_is_read_whole_and_shown_so() {
        let cut = Cell::Cut { start: "ab".into(), chars: 3 };
        let mut view = ValueView::new((3, 1), cut, column());
        assert!(view.wants_whole());
        view.asked(Ok(()));
        assert!(!view.wants_whole());
        view.answered(&DatabaseReply::Value { cell: Cell::Text("abc".into()), cursor: None });
        assert_eq!(view.copy_text(), "abc");
        assert!(!ValueView::new((0, 0), Cell::Text("a".into()), column()).wants_whole());
    }
}
