//! A table's rows in a tab of the middle area, as an IDE shows them: a
//! filter and an order above the [grid](super::grid).
//!
//! ```text
//! ╭────────╯ ▦ users × ╰─────────────────────────────────────────────╮
//! │ ↻ │ ▿ WHERE  status = 'paid'          │ ⇅ ORDER BY  id DESC, name │
//! │──────────────────────────────────────────────────────────────────│
//! │    │ ⚷ id ↓ │ name       │ email               │ bio              │
//! │  1 │      1 │ User 1     │ user1@example.com   │ Bio of user 1…   ┃
//! │                                                                  │
//! │ Enter value  / filter   1–37 of ~190,480   ◎ MySQL · shop .env │
//! ╰──────────────────────────────────────────────────────────────────╯
//! ```

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use model::ProjectId;
use protocol::{DatabaseConnection, DatabaseReply, Order, TableInfo, TableKind};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::{
    ViewContext,
    grid::{self, ChunkRequest, Grid, GridOutcome, Source, Want, fit},
    put, tab_sheet,
};
use crate::{
    hit::{Hit, HitMap, TableHit},
    widgets::TextInput,
};

/// How an order is written, when one is not.
const ORDER_HOW: &str = "Write columns, each with DESC if down, as in: name DESC, id";

/// What has the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Grid,
    Filter,
    Order,
}

/// What a key or a click asks of the interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SheetOutcome {
    None,
    Copy(String),
}

#[derive(Debug)]
pub struct TableViewer {
    connection: String,
    /// Its database, as listed.
    database: DatabaseConnection,
    /// The table, as its database listed it.
    info: TableInfo,
    filter: TextInput,
    /// The order typed.
    order_input: TextInput,
    grid: Grid,
    focus: Focus,
}

impl TableViewer {
    #[must_use]
    pub fn new(project: ProjectId, database: DatabaseConnection, info: TableInfo) -> Self {
        let connection = database.id.clone();
        let source = Source::Table {
            table: info.name.clone(),
            filter: String::new(),
            order: Vec::new(),
            estimate: info.rows.filter(|_| info.kind == TableKind::Table),
        };
        Self {
            grid: Grid::new(project, connection.clone(), source),
            connection,
            database,
            info,
            filter: TextInput::default(),
            order_input: TextInput::default(),
            focus: Focus::Grid,
        }
    }

    /// Whether it shows `table` of `connection`.
    #[must_use]
    pub fn is(&self, connection: &str, table: &str) -> bool {
        self.connection == connection && self.info.name == table
    }

    #[must_use]
    pub fn info(&self) -> &TableInfo {
        &self.info
    }

    /// Its database as listed again: its name or where it is may have
    /// changed.
    pub fn listed(&mut self, database: &DatabaseConnection) {
        if database.id == self.connection {
            self.database = database.clone();
        }
    }

    #[must_use]
    pub fn grid_mut(&mut self) -> &mut Grid {
        &mut self.grid
    }

    /// Pastes into the field with the keys, else into the filter.
    pub fn paste(&mut self, text: &str) {
        if self.focus == Focus::Order {
            self.order_input.insert(text);
        } else {
            self.focus = Focus::Filter;
            self.filter.insert(text);
        }
    }

    pub fn requests(&mut self) -> Vec<ChunkRequest> {
        self.grid.requests()
    }

    pub fn answer(&mut self, generation: u64, want: Want, reply: &DatabaseReply) {
        self.grid.answer(generation, want, reply);
    }

    fn applied_filter(&self) -> &str {
        match self.grid.source() {
            Source::Table { filter, .. } => filter,
            Source::Statement { .. } => "",
        }
    }

    /// Reads with `filter` and `order` instead.
    fn read(&mut self, filter: String, order: Vec<Order>) {
        let estimate = self.info.rows.filter(|_| self.info.kind == TableKind::Table);
        let table = self.info.name.clone();
        self.grid.set_source(Source::Table { table, filter, order, estimate });
    }

    fn apply_filter(&mut self) {
        let order = self.grid.order().to_vec();
        self.read(self.filter.value().trim().to_owned(), order);
    }

    /// Sorts as typed; where it can't be read, says how it is written.
    fn apply_order(&mut self) {
        let filter = self.applied_filter().to_owned();
        if let Some(order) = parse_order(self.order_input.value()) {
            self.read(filter, order);
        } else {
            self.grid.reload();
            self.grid.fail(ORDER_HOW.to_owned());
        }
    }

    fn on_grid(&mut self, outcome: GridOutcome) -> SheetOutcome {
        match outcome {
            GridOutcome::None => SheetOutcome::None,
            GridOutcome::Copy(text) => SheetOutcome::Copy(text),
            GridOutcome::Sorted => {
                self.order_input = TextInput::new(&written(self.grid.order()));
                SheetOutcome::None
            }
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> SheetOutcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if self.grid.showing_value() {
            let outcome = self.grid.key(key);
            return self.on_grid(outcome);
        }
        match self.focus {
            Focus::Filter => match key.code {
                KeyCode::Enter => self.apply_filter(),
                KeyCode::Tab => self.focus = Focus::Order,
                KeyCode::Esc | KeyCode::Down => self.focus = Focus::Grid,
                _ => {
                    self.filter.handle_key(key);
                }
            },
            Focus::Order => match key.code {
                KeyCode::Enter => self.apply_order(),
                KeyCode::BackTab => self.focus = Focus::Filter,
                KeyCode::Esc | KeyCode::Tab | KeyCode::Down => self.focus = Focus::Grid,
                _ => {
                    self.order_input.handle_key(key);
                }
            },
            Focus::Grid => match key.code {
                KeyCode::Char('/' | 'f') if !ctrl => self.focus = Focus::Filter,
                KeyCode::Char('f') if ctrl => self.focus = Focus::Filter,
                KeyCode::Char('o') if !ctrl => self.focus = Focus::Order,
                _ => {
                    let outcome = self.grid.key(key);
                    return self.on_grid(outcome);
                }
            },
        }
        SheetOutcome::None
    }

    pub fn click(&mut self, hit: Hit, double: bool) -> SheetOutcome {
        let Hit::Table(hit) = hit else {
            self.grid.close_value();
            return SheetOutcome::None;
        };
        if self.grid.showing_value() {
            let outcome = self.grid.click(hit, double);
            return self.on_grid(outcome);
        }
        match hit {
            TableHit::Reload => self.grid.reload(),
            TableHit::Filter => self.focus = Focus::Filter,
            TableHit::Order => self.focus = Focus::Order,
            hit => {
                self.focus = Focus::Grid;
                let outcome = self.grid.click(hit, double);
                return self.on_grid(outcome);
            }
        }
        SheetOutcome::None
    }
}

/// An order as typed: columns apart by commas, each with ASC or DESC
/// after it, if any. None where it says more.
fn parse_order(text: &str) -> Option<Vec<Order>> {
    let mut order = Vec::new();
    for term in text.split(',').map(str::trim).filter(|term| !term.is_empty()) {
        let mut words = term.split_whitespace();
        let column = words.next()?.trim_matches(['`', '"', '[', ']']);
        let descending = match words.next() {
            None => false,
            Some(way) if way.eq_ignore_ascii_case("asc") => false,
            Some(way) if way.eq_ignore_ascii_case("desc") => true,
            Some(_) => return None,
        };
        if words.next().is_some() || column.is_empty() {
            return None;
        }
        order.push(Order { column: column.to_owned(), descending });
    }
    Some(order)
}

/// An order as it is typed.
fn written(order: &[Order]) -> String {
    let terms: Vec<String> = order
        .iter()
        .map(|order| {
            let way = if order.descending { " DESC" } else { "" };
            format!("{}{way}", order.column)
        })
        .collect();
    terms.join(", ")
}

/// Draws the viewer in the tab card, in place of the terminals; returns
/// where the cursor is while a field has the keys.
pub fn render(
    viewer: &mut TableViewer,
    tab_card: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    let main = tab_sheet(tab_card, buf, ctx, hits)?;
    let toolbar = Rect { height: 1, ..main };
    let line_y = main.y + 1;
    // Inside the frame, which stays whole.
    for x in tab_card.x + 1..tab_card.right().saturating_sub(1) {
        buf[(x, line_y)].set_symbol("─").set_style(ctx.theme.border);
    }
    let footer = Rect { y: main.bottom() - 1, height: 1, ..main };
    let area = Rect {
        y: line_y + 1,
        height: footer.y.saturating_sub(line_y + 1),
        width: main.width.saturating_sub(1),
        ..main
    };
    let cursor = render_toolbar(viewer, toolbar, buf, ctx, hits);
    let keys: &[(&str, &str)] = match viewer.focus {
        Focus::Filter | Focus::Order => &[("Enter", "apply"), ("Tab", "next"), ("Esc", "back")],
        Focus::Grid => &[("Enter", "value"), ("/", "filter"), ("S", "sort"), ("C", "copy")],
    };
    grid::render(&mut viewer.grid, area, viewer.focus == Focus::Grid, buf, ctx, hits);
    let footer = super::database::footer_label(&viewer.database, footer, buf, ctx);
    grid::render_footer(&viewer.grid.position(), footer, keys, None, buf, ctx);
    if viewer.grid.showing_value() {
        return None;
    }
    cursor
}

/// Reload, then the filter and the order, side by side.
fn render_toolbar(
    viewer: &TableViewer,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    let icons = ctx.theme.icons;
    let right = area.right();
    let reload = Rect::new(area.x, area.y, 3, 1);
    let reload_hit = Hit::Table(TableHit::Reload);
    let style = if ctx.hovered(reload_hit) { ctx.theme.hover } else { ctx.theme.button };
    put(buf, reload.x, area.y, &format!(" {} ", icons.sync), style, reload.right());
    hits.add(reload, reload_hit);
    put(buf, reload.right() + 1, area.y, "│", ctx.theme.border, right);

    // The order takes two fifths, at least what it needs.
    let split = right.saturating_sub((area.width * 2 / 5).max(32));
    put(buf, split, area.y, "│", ctx.theme.border, right);
    let label = Style::new().add_modifier(Modifier::BOLD).patch(ctx.theme.secondary);

    let start = reload.right() + 3;
    let field_x = put(buf, start, area.y, icons.filter, ctx.theme.muted, split).right() + 1;
    let field_x = put(buf, field_x, area.y, "WHERE", label, split).right() + 2;
    let filter = Field {
        input: &viewer.filter,
        area: Rect::new(field_x, area.y, split.saturating_sub(field_x + 2), 1),
        focused: viewer.focus == Focus::Filter,
        applied: viewer.filter.value().trim() == viewer.applied_filter(),
    };
    hits.add(
        Rect::new(start, area.y, split.saturating_sub(start), 1),
        Hit::Table(TableHit::Filter),
    );

    let order_start = split + 2;
    let order_x =
        put(buf, order_start, area.y, icons.sort_down, ctx.theme.muted, right).right() + 1;
    let order_x = put(buf, order_x, area.y, "ORDER BY", label, right).right() + 2;
    let order = Field {
        input: &viewer.order_input,
        area: Rect::new(order_x, area.y, right.saturating_sub(order_x + 1), 1),
        focused: viewer.focus == Focus::Order,
        applied: parse_order(viewer.order_input.value()).as_deref() == Some(viewer.grid.order()),
    };
    hits.add(Rect::new(order_start, area.y, right - order_start, 1), Hit::Table(TableHit::Order));
    let filter_cursor = filter.render(buf, ctx);
    let order_cursor = order.render(buf, ctx);
    filter_cursor.or(order_cursor)
}

/// A field of the toolbar: its text, filled while it has the keys, and
/// marked while typed and not applied.
struct Field<'a> {
    input: &'a TextInput,
    area: Rect,
    focused: bool,
    applied: bool,
}

impl Field<'_> {
    /// Returns where the cursor is while it has the keys.
    fn render(&self, buf: &mut Buffer, ctx: &ViewContext<'_>) -> Option<Position> {
        if self.focused {
            buf.set_style(self.area, ctx.theme.field_focus);
            return Some(self.input.render(self.area, buf, ctx.theme.field_focus));
        }
        // Away from it, it shows from its start.
        let text = fit(self.input.value(), self.area.width);
        let style = if self.applied { Style::new() } else { Style::new().fg(ctx.theme.attention) };
        put(buf, self.area.x, self.area.y, &text, style, self.area.right());
        None
    }
}

#[cfg(test)]
mod tests {
    use protocol::DatabaseRequest;

    use super::*;

    fn viewer() -> TableViewer {
        let info = TableInfo { name: "users".into(), kind: TableKind::Table, rows: Some(1000) };
        let database = DatabaseConnection {
            id: "env".into(),
            name: "shop".into(),
            kind: protocol::DatabaseKind::MySql,
            source: protocol::ConnectionSource::Saved,
            target: String::new(),
            detail: ".env".into(),
        };
        TableViewer::new(ProjectId::new(), database, info)
    }

    #[test]
    fn a_filter_applies_on_enter() {
        let mut viewer = viewer();
        viewer.key(KeyEvent::from(KeyCode::Char('/')));
        assert_eq!(viewer.focus, Focus::Filter);
        for c in "id > 5".chars() {
            viewer.key(KeyEvent::from(KeyCode::Char(c)));
        }
        let before = viewer.grid.generation();
        viewer.key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(viewer.applied_filter(), "id > 5");
        assert!(viewer.grid.generation() > before);
        let asked = viewer.requests();
        let DatabaseRequest::Rows { query, .. } = &asked[0].request else { panic!() };
        assert_eq!(query.filter, "id > 5");
        assert_eq!(viewer.focus, Focus::Filter, "the field keeps the keys");
    }

    #[test]
    fn an_order_is_typed_as_in_sql() {
        let order = parse_order("name desc, `id` ASC,").unwrap();
        assert_eq!(written(&order), "name DESC, id");
        assert_eq!(parse_order(""), Some(Vec::new()));
        assert_eq!(parse_order("name downwards"), None);
        assert_eq!(parse_order("a b c"), None);
        let mut viewer = viewer();
        viewer.key(KeyEvent::from(KeyCode::Char('o')));
        for c in "name desc".chars() {
            viewer.key(KeyEvent::from(KeyCode::Char(c)));
        }
        viewer.key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(viewer.grid.order(), [Order { column: "name".into(), descending: true }]);
        assert_eq!(viewer.focus, Focus::Order, "the field keeps the keys");
    }
}
