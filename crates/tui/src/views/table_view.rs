//! A table's rows in a tab of the middle area, as an IDE shows them: a
//! filter and an order above the [grid](super::grid), and, once its
//! database allows changes, its rows edited in place: the changes are
//! held, and made together when submitted, or none.
//!
//! ```text
//! ╭────────╯ ▦ users × ╰─────────────────────────────────────────────╮
//! │ ↻ │ ✎ Changes allowed │ + − │ ▿ WHERE  status = 'paid' │ ⇅ ORDER BY │
//! │──────────────────────────────────────────────────────────────────│
//! │    │ ⚷ id ↓ │ name       │ email               │ bio              │
//! │  + │        │ Ann        │ <null>              │ <null>           │
//! │  1 │      1 │ User 1     │ user1@example.com   │ Bio of user 1…   ┃
//! │ ● 2 rows changed          Preview   Revert   Submit              │
//! │ Enter edit  Ins add   1–37 of ~190,480   ◎ MySQL · shop .env     │
//! ╰──────────────────────────────────────────────────────────────────╯
//! ```

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use model::{ProjectId, TabId};
use protocol::{
    DatabaseConnection, DatabaseReply, DatabaseRequest, Order, TableInfo, TableKind,
    edits::{Edits, RowId},
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::{
    ViewContext, buttons_ending, fit,
    grid::{self, Grid, GridOutcome, GridRequest, Source, Want},
    put,
    sheet::{self, SheetOutcome},
    took, wrap,
};
use crate::actions::SheetAction;
use crate::{
    hit::{Hit, HitMap, SheetHit},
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

/// Why the changes submitted were not made.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Failure {
    message: String,
    /// The statement that failed, as written, if one did.
    statement: Option<String>,
    /// Whether the statement shows.
    details: bool,
    /// The row it was of, if it shows.
    row: Option<RowId>,
}

/// Where submitting the changes is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Submitting {
    No,
    /// To send: confirmed, or only previewed.
    Wanted {
        confirmed: bool,
        preview: bool,
    },
    /// Sent, and not answered yet.
    Sent {
        preview: bool,
    },
    /// The database asked first: once agreed, they are sent again.
    Asked,
}

#[derive(Debug)]
pub struct TableViewer {
    project: ProjectId,
    /// The tab it shows in, by which floon holds its changes.
    tab: TabId,
    /// Its database, as listed.
    database: DatabaseConnection,
    /// The table, as its database listed it.
    info: TableInfo,
    filter: TextInput,
    /// The order typed.
    order_input: TextInput,
    grid: Grid,
    focus: Focus,
    submitting: Submitting,
    /// Edits floon was asked for and has not answered yet: until then the
    /// changes it tells of are older than those shown.
    unanswered: usize,
    failure: Option<Failure>,
}

impl TableViewer {
    #[must_use]
    pub fn new(
        project: ProjectId,
        tab: TabId,
        database: DatabaseConnection,
        info: TableInfo,
    ) -> Self {
        let source = Source::Table {
            table: info.name.clone(),
            filter: String::new(),
            order: Vec::new(),
            estimate: info.rows.filter(|_| info.kind == TableKind::Table),
        };
        let mut grid = Grid::new(project, database.id.clone(), source);
        grid.set_editable(info.kind, database.writable);
        Self {
            project,
            tab,
            grid,
            database,
            info,
            filter: TextInput::default(),
            order_input: TextInput::default(),
            focus: Focus::Grid,
            submitting: Submitting::No,
            unanswered: 0,
            failure: None,
        }
    }

    /// Its database as listed again: its name or where it is may have
    /// changed, and whether it may be changed.
    pub fn listed(&mut self, database: &DatabaseConnection) {
        if database.id == self.database.id {
            self.database = database.clone();
            self.grid.set_editable(self.info.kind, database.writable);
        }
    }

    /// Shows the rows where `filter` holds.
    pub fn filter_by(&mut self, filter: &str) {
        self.filter = TextInput::new(filter);
        self.apply_filter();
        self.focus = Focus::Grid;
    }

    #[must_use]
    pub fn grid_mut(&mut self) -> &mut Grid {
        &mut self.grid
    }

    #[must_use]
    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    /// Pastes into the value being edited, else into the field with the
    /// keys, else into the filter.
    pub fn paste(&mut self, text: &str) {
        if self.focus == Focus::Grid && self.grid.paste(text) {
            return;
        }
        if self.focus == Focus::Order {
            self.order_input.insert(text);
        } else {
            self.focus = Focus::Filter;
            self.filter.insert(text);
        }
    }

    pub fn requests(&mut self) -> Vec<GridRequest> {
        let mut requests = self.grid.requests();
        let submit = self.submit_request();
        requests.extend(self.edit_requests());
        requests.extend(submit);
        requests
    }

    /// What is to be asked for even while its tab is not shown.
    pub fn releases(&mut self) -> Vec<GridRequest> {
        let mut requests = self.grid.releases();
        requests.extend(self.edit_requests());
        requests
    }

    /// Asks floon to hold the edits made here.
    fn edit_requests(&mut self) -> Vec<GridRequest> {
        let (project, tab, generation) = (self.project, self.tab, self.grid.generation());
        let edits = self.grid.take_unsent();
        self.unanswered += edits.len();
        edits
            .into_iter()
            .map(|edit| {
                let request = DatabaseRequest::Hold { project, tab, edit };
                GridRequest { generation, want: Want::Hold, request }
            })
            .collect()
    }

    /// Shows the changes floon holds, unless edits made since are on their
    /// way to it: its answer to them comes.
    pub fn show_held(&mut self, held: &Edits) {
        if self.unanswered == 0 {
            self.grid.show_held(held);
        }
    }

    /// Asks to make the changes held, or to preview them, once wanted.
    fn submit_request(&mut self) -> Option<GridRequest> {
        let Submitting::Wanted { confirmed, preview } = self.submitting else { return None };
        if !self.grid.ready_to_submit() {
            self.submitting = Submitting::No;
            return None;
        }
        self.submitting = Submitting::Sent { preview };
        self.grid.set_sent(true);
        let (project, tab) = (self.project, self.tab);
        let request = DatabaseRequest::Submit { project, tab, confirmed, preview };
        let want = if preview { Want::Preview } else { Want::Edit };
        Some(GridRequest { generation: self.grid.generation(), want, request })
    }

    /// Submits the changes held, or shows what would run first.
    fn submit(&mut self, preview: bool) -> SheetOutcome {
        if matches!(self.submitting, Submitting::Sent { .. }) {
            return SheetOutcome::None;
        }
        if self.grid.edits().is_none_or(Edits::is_empty) && !self.grid.is_editing() {
            return SheetOutcome::Note("No changes to submit.".into());
        }
        self.failure = None;
        self.grid.dismiss_failure();
        self.submitting = Submitting::Wanted { confirmed: false, preview };
        SheetOutcome::None
    }

    /// What the user agreed to, asked in a dialog.
    pub fn act(&mut self, action: SheetAction) -> SheetOutcome {
        match action {
            SheetAction::Submit => self.submit(false),
            SheetAction::Confirmed if self.submitting == Submitting::Asked => {
                self.submitting = Submitting::Wanted { confirmed: true, preview: false };
                SheetOutcome::None
            }
            SheetAction::Confirmed => SheetOutcome::None,
            SheetAction::Follow => {
                let outcome = self.grid.follow();
                self.on_grid(outcome)
            }
            SheetAction::Edit => {
                self.focus = Focus::Grid;
                let outcome = self.grid.edit_selected();
                self.on_grid(outcome)
            }
            SheetAction::SetNull => {
                let outcome = self.grid.null_selected();
                self.on_grid(outcome)
            }
        }
    }

    pub fn answer(&mut self, generation: u64, want: Want, reply: &DatabaseReply) -> SheetOutcome {
        if want == Want::Hold {
            self.unanswered = self.unanswered.saturating_sub(1);
            if let DatabaseReply::Held { edits } = reply {
                self.show_held(edits);
            }
            return SheetOutcome::None;
        }
        if !matches!(want, Want::Edit | Want::Preview) {
            self.grid.answer(generation, want, reply);
            return SheetOutcome::None;
        }
        let Submitting::Sent { preview } = std::mem::replace(&mut self.submitting, Submitting::No)
        else {
            return SheetOutcome::None;
        };
        self.grid.set_sent(false);
        match reply {
            DatabaseReply::Edited { statements, .. } if preview => {
                let dialect = self.database.kind.dialect();
                SheetOutcome::Preview { statements: statements.clone(), dialect }
            }
            DatabaseReply::Edited { statements, millis } => {
                self.grid.submitted();
                let changes = match statements.len() {
                    1 => "1 change".to_owned(),
                    n => format!("{n} changes"),
                };
                SheetOutcome::Note(format!("Saved {changes} in {}.", took(*millis)))
            }
            DatabaseReply::Confirm { message } => {
                self.submitting = Submitting::Asked;
                SheetOutcome::Confirm(message.clone())
            }
            DatabaseReply::EditFailed { message, statement, row, .. } => {
                if let Some(row) = row {
                    self.grid.failed_at(row, message.clone());
                }
                let statement = Some(statement.clone()).filter(|statement| !statement.is_empty());
                self.failure = Some(Failure {
                    message: message.clone(),
                    statement,
                    details: false,
                    row: row.clone(),
                });
                SheetOutcome::None
            }
            DatabaseReply::Failed { message } => {
                self.failure = Some(Failure {
                    message: message.clone(),
                    statement: None,
                    details: false,
                    row: None,
                });
                SheetOutcome::None
            }
            _ => SheetOutcome::None,
        }
    }

    /// Whether changes are held: the tab asks before it closes.
    #[must_use]
    pub fn has_changes(&self) -> bool {
        self.grid.edits().is_some_and(|edits| !edits.is_empty())
    }

    /// How many rows the changes held are of, in words.
    #[must_use]
    pub fn changes(&self) -> String {
        match self.grid.edits().map_or(0, Edits::rows) {
            1 => "1 row changed".to_owned(),
            n => format!("{n} rows changed"),
        }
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
            GridOutcome::Sorted => {
                self.order_input = TextInput::new(&written(self.grid.order()));
                SheetOutcome::None
            }
            GridOutcome::Submit => self.submit(false),
            GridOutcome::Follow { table, column, value, number } => {
                let dialect = self.database.kind.dialect();
                let value = if number { value } else { dialect.literal(&value) };
                SheetOutcome::Follow {
                    table,
                    filter: format!("{} = {value}", dialect.name(&column)),
                }
            }
            outcome => outcome.into(),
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
            // Where rows can be edited, typing edits: the fields are
            // Ctrl+F's.
            Focus::Grid => match key.code {
                KeyCode::Char('/' | 'f') if !ctrl && !self.editable() => {
                    self.focus = Focus::Filter;
                }
                KeyCode::Char('f') if ctrl && !self.grid.is_editing() => self.focus = Focus::Filter,
                KeyCode::Char('o') if !ctrl && !self.editable() => self.focus = Focus::Order,
                KeyCode::Esc if self.failure.is_some() && !self.grid.is_editing() => {
                    self.failure = None;
                    self.grid.dismiss_failure();
                }
                _ => {
                    let outcome = self.grid.key(key);
                    return self.on_grid(outcome);
                }
            },
        }
        SheetOutcome::None
    }

    pub fn click(&mut self, hit: SheetHit, double: bool) -> SheetOutcome {
        if self.grid.showing_value() {
            let outcome = self.grid.click(hit, double);
            return self.on_grid(outcome);
        }
        match hit {
            SheetHit::Reload => self.grid.reload(),
            SheetHit::Filter => self.focus = Focus::Filter,
            SheetHit::Order => self.focus = Focus::Order,
            SheetHit::Access => return SheetOutcome::SetWritable(!self.database.writable),
            SheetHit::Submit => return self.submit(false),
            SheetHit::Preview => return self.submit(true),
            SheetHit::Revert if matches!(self.submitting, Submitting::Sent { .. }) => {}
            SheetHit::Revert => {
                self.failure = None;
                self.grid.revert();
            }
            SheetHit::AddRow => {
                self.focus = Focus::Grid;
                let outcome = self.grid.key(KeyEvent::from(KeyCode::Insert));
                return self.on_grid(outcome);
            }
            SheetHit::DeleteRow => {
                self.focus = Focus::Grid;
                let outcome = self.grid.key(KeyEvent::from(KeyCode::Delete));
                return self.on_grid(outcome);
            }
            SheetHit::FocusFailed => {
                self.focus = Focus::Grid;
                self.grid.focus_failed();
            }
            SheetHit::FailedDetails => {
                if let Some(failure) = &mut self.failure {
                    failure.details = !failure.details;
                }
            }
            SheetHit::DismissFailed => {
                self.failure = None;
                self.grid.dismiss_failure();
            }
            hit => {
                self.focus = Focus::Grid;
                let outcome = self.grid.click(hit, double);
                return self.on_grid(outcome);
            }
        }
        SheetOutcome::None
    }
}

impl TableViewer {
    /// Whether its rows can be edited now: its database allows it, and
    /// it is a table with a primary key.
    fn editable(&self) -> bool {
        self.grid.can_edit()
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
/// where the cursor is while a field or a value has the keys.
pub fn render(
    viewer: &mut TableViewer,
    tab_card: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    let frame = sheet::frame(tab_card, buf, ctx, hits)?;
    let cursor = render_toolbar(viewer, frame.toolbar, buf, ctx, hits);
    let changed = viewer.has_changes();
    // NULL only where the selected column takes it.
    let null = viewer.grid.selected_nullable().then_some(("Ctrl+Alt+N", "NULL"));
    let keys: Vec<(&str, &str)> = match viewer.focus {
        Focus::Filter | Focus::Order => vec![("Enter", "apply"), ("Tab", "next"), ("Esc", "back")],
        // The larger editor has its keys on its buttons.
        Focus::Grid if viewer.grid.editing_full() => Vec::new(),
        Focus::Grid if viewer.grid.is_editing() => [("Enter", "set"), ("Shift+F2", "larger")]
            .into_iter()
            .chain(null)
            .chain([("Esc", "cancel")])
            .collect(),
        Focus::Grid if changed => vec![
            ("Alt+Enter", "submit"),
            ("Ctrl+Z", "undo"),
            ("Enter", "edit"),
            ("Ins", "add row"),
            ("Del", "delete"),
        ],
        Focus::Grid if viewer.editable() => [("Enter", "edit")]
            .into_iter()
            .chain(null)
            .chain([("Ins", "add row"), ("Del", "delete"), ("Ctrl+F", "filter")])
            .collect(),
        Focus::Grid => vec![("Enter", "value"), ("/", "filter"), ("S", "sort"), ("C", "copy")],
    };
    // Below the rows: the changes held, and why they were not made.
    let mut body = frame.body;
    let failure_rows = viewer
        .failure
        .as_ref()
        .map_or(0, |failure| 1 + u16::try_from(details(failure, body.width).len()).unwrap_or(0));
    let bar_rows = u16::from(changed) + failure_rows;
    body.height = body.height.saturating_sub(bar_rows);
    let grid_cursor =
        grid::render(&mut viewer.grid, body, viewer.focus == Focus::Grid, buf, ctx, hits);
    let mut y = body.bottom();
    if let Some(failure) = &viewer.failure {
        y = render_failure(failure, Rect::new(body.x, y, body.width, failure_rows), buf, ctx, hits);
    }
    if bar_rows > failure_rows {
        render_changes(viewer, Rect::new(body.x, y, body.width, 1), buf, ctx, hits);
    }
    let position = viewer.grid.position();
    let shown = sheet::footer(&viewer.database, &position, &keys, None, frame.footer, buf, ctx);
    if viewer.grid.can_count() {
        hits.add(shown, Hit::Sheet(SheetHit::Count));
    }
    if viewer.grid.showing_value() {
        return None;
    }
    grid_cursor.or(cursor)
}

/// The changes held: how many, and the buttons that submit them, show
/// what would run, or let go of them.
fn render_changes(
    viewer: &TableViewer,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    buf.set_style(area, ctx.theme.wash(ctx.theme.accent, 0.12));
    let text = match &viewer.submitting {
        Submitting::Sent { preview: false, .. } | Submitting::Wanted { preview: false, .. } => {
            "Submitting…".to_owned()
        }
        // Asked, it shows them too: the dialog may be declined.
        _ => viewer.changes(),
    };
    let dot = put(buf, area.x + 1, area.y, "●", Style::new().fg(ctx.theme.accent), area.right());
    let end = put(buf, dot.right() + 1, area.y, &text, ctx.theme.secondary, area.right()).right();
    let buttons = [
        (Hit::Sheet(SheetHit::Preview), "Preview", false),
        (Hit::Sheet(SheetHit::Revert), "Revert", false),
        (Hit::Sheet(SheetHit::Submit), "Submit", true),
    ];
    let right = area.right().saturating_sub(1);
    if right > end + 32 {
        buttons_ending(&buttons, (right, area.y), 2, buf, ctx, hits);
    }
}

/// Why the changes were not made, and its statement if asked; returns
/// the row below it.
fn render_failure(
    failure: &Failure,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> u16 {
    buf.set_style(area, ctx.theme.wash(ctx.theme.danger, 0.16));
    let red = Style::new().fg(ctx.theme.danger);
    let mark = put(buf, area.x + 1, area.y, "✗", red, area.right());
    let mut buttons = Vec::new();
    if failure.row.is_some() {
        buttons.push((Hit::Sheet(SheetHit::FocusFailed), "Show row", false));
    }
    let label = if failure.details { "Hide" } else { "Details" };
    buttons.push((Hit::Sheet(SheetHit::FailedDetails), label, false));
    buttons.push((Hit::Sheet(SheetHit::DismissFailed), "×", false));
    let right = area.right().saturating_sub(1);
    let start = buttons_ending(&buttons, (right, area.y), 2, buf, ctx, hits);
    let message = fit(&failure.message, start.saturating_sub(mark.right() + 3));
    put(buf, mark.right() + 1, area.y, &message, Style::new(), start.saturating_sub(2));
    let mut y = area.y + 1;
    for (line, style) in details(failure, area.width) {
        if y >= area.bottom() {
            break;
        }
        put(buf, area.x + 3, y, &line, style.unwrap_or(ctx.theme.muted), area.right());
        y += 1;
    }
    y
}

/// What the failure's details show, wrapped to `width`: the whole
/// message, then the statement that failed, muted.
fn details(failure: &Failure, width: u16) -> Vec<(String, Option<Style>)> {
    if !failure.details {
        return Vec::new();
    }
    let width = usize::from(width.saturating_sub(4));
    let message = wrap(&failure.message, width).into_iter().map(|line| (line, Some(Style::new())));
    let statement =
        failure.statement.iter().flat_map(|sql| wrap(sql, width)).map(|line| (line, None));
    message.chain(statement).take(8).collect()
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
    let reload_hit = Hit::Sheet(SheetHit::Reload);
    let style = if ctx.hovered(reload_hit) { ctx.theme.hover } else { ctx.theme.button };
    put(buf, reload.x, area.y, &format!(" {} ", icons.sync), style, reload.right());
    hits.add(reload, reload_hit);
    put(buf, reload.right() + 1, area.y, "│", ctx.theme.border, right);
    // Whether the rows may be changed, and where they can be, the
    // buttons that add a row and delete one.
    let access =
        sheet::access(&viewer.database, (reload.right() + 2, area.y), right, false, buf, ctx, hits);
    let mut end = access.right();
    if viewer.editable() {
        for (label, hit) in [(icons.add, SheetHit::AddRow), ("−", SheetHit::DeleteRow)] {
            let hit = Hit::Sheet(hit);
            let style = if ctx.hovered(hit) { ctx.theme.hover } else { ctx.theme.button };
            let button = put(buf, end + 1, area.y, &format!(" {label} "), style, right);
            hits.add(button, hit);
            end = button.right();
        }
    }
    put(buf, end + 1, area.y, "│", ctx.theme.border, right);
    let reload = Rect { width: end.saturating_sub(area.x), ..reload };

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
        Hit::Sheet(SheetHit::Filter),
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
    hits.add(Rect::new(order_start, area.y, right - order_start, 1), Hit::Sheet(SheetHit::Order));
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
    use std::sync::Arc;

    use protocol::{
        Cell, ColumnChange, ColumnInfo, ForeignKey, Page, RowChange, Value, edits::RowEdit,
    };

    use super::*;
    use crate::views::grid::CellChoices;

    fn viewer() -> TableViewer {
        let mut viewer = editable();
        viewer.listed(&DatabaseConnection { writable: false, ..viewer.database.clone() });
        viewer
    }

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    fn typed(viewer: &mut TableViewer, text: &str) {
        for c in text.chars() {
            viewer.key(KeyEvent::from(KeyCode::Char(c)));
        }
    }

    /// A viewer of `users` whose database allows changes, its first rows
    /// read: id, name (NOT NULL), bio, and `group_id` that refers to
    /// groups.id.
    fn with_rows() -> TableViewer {
        let mut viewer = editable();
        let column = |name: &str, nullable: bool| ColumnInfo {
            name: name.into(),
            type_name: "varchar(20)".into(),
            nullable,
            ..ColumnInfo::default()
        };
        let columns = vec![
            ColumnInfo { key: true, numeric: true, auto: true, ..column("id", false) },
            column("name", false),
            column("bio", true),
            ColumnInfo {
                refers: Some(ForeignKey { table: "groups".into(), column: "id".into() }),
                numeric: true,
                ..column("group_id", true)
            },
        ];
        let rows = (1..=3)
            .map(|n| {
                vec![
                    Cell::Number(n.to_string()),
                    Cell::Text(format!("User {n}")),
                    Cell::Null,
                    Cell::Number("7".into()),
                ]
            })
            .collect();
        let page = Page { columns, key: vec![0], rows, offset: 0, more: false };
        let asked = viewer.requests();
        let reply = DatabaseReply::Rows { page: Arc::new(page) };
        viewer.answer(asked[0].generation, asked[0].want, &reply);
        viewer
    }

    /// The request to submit the changes, and those floon would then make:
    /// it was asked before to hold each edit, in order.
    fn sent(viewer: &mut TableViewer) -> (GridRequest, Vec<RowChange>) {
        let mut asked = viewer.requests();
        let submit = asked.pop().expect("sent");
        assert!(matches!(submit.want, Want::Edit | Want::Preview), "last: {submit:?}");
        let mut held = Edits::default();
        for asked in asked {
            if let DatabaseRequest::Hold { edit, .. } = asked.request {
                held.apply(edit);
            }
        }
        (submit, held.changes().into_iter().map(|(_, change)| change).collect())
    }

    #[test]
    fn a_value_typed_is_held_and_made_on_submit() {
        let mut viewer = with_rows();
        // Row 1, name.
        viewer.key(KeyEvent::from(KeyCode::Right));
        typed(&mut viewer, "Ann");
        assert!(viewer.grid.is_editing(), "typing edits");
        viewer.key(KeyEvent::from(KeyCode::Enter));
        assert!(viewer.has_changes());
        assert_eq!(viewer.grid.shown_cell(0, 1), Some(Cell::Text("Ann".into())));
        viewer.key(KeyEvent::from(KeyCode::Down));
        viewer.key(KeyEvent::from(KeyCode::Down));
        viewer.key(key(KeyCode::Enter, KeyModifiers::CONTROL));
        let (asked, changes) = sent(&mut viewer);
        let submit = DatabaseRequest::Submit {
            project: viewer.project,
            tab: viewer.tab,
            confirmed: false,
            preview: false,
        };
        assert_eq!(asked.request, submit);
        let set = vec![ColumnChange {
            column: "name".into(),
            value: Value::Text("Ann".into()),
            was: Some(Value::Text("User 1".into())),
        }];
        assert_eq!(changes, [RowChange::Update { key: vec![("id".into(), "1".into())], set }]);
        // Sent once, however often asked.
        assert!(viewer.requests().iter().all(|asked| asked.want != Want::Edit));
        let before = viewer.grid.generation();
        let made = DatabaseReply::Edited { statements: vec!["UPDATE …".into()], millis: 4 };
        let outcome = viewer.answer(asked.generation, asked.want, &made);
        assert_eq!(outcome, SheetOutcome::Note("Saved 1 change in 4 ms.".into()));
        assert!(!viewer.has_changes());
        assert!(viewer.grid.generation() > before, "read again");
        assert_eq!(viewer.grid.selected(), (2, 1), "where it was");
    }

    #[test]
    fn a_cells_menu_offers_what_its_column_allows() {
        let mut viewer = with_rows();
        let choices = |viewer: &mut TableViewer, row, column| viewer.grid.cell_choices(row, column);
        // A key that refers, NULL allowed: to go to, edit, NULL.
        let refers = CellChoices { follows: Some("groups".into()), edit: true, null: true };
        assert_eq!(choices(&mut viewer, 0, 3), refers);
        // NOT NULL: no NULL.
        let name = CellChoices { follows: None, edit: true, null: false };
        assert_eq!(choices(&mut viewer, 1, 1), name);
        assert_eq!(viewer.grid.selected(), (1, 1), "it selects the cell");
        // Read only: only going.
        viewer.listed(&DatabaseConnection { writable: false, ..viewer.database.clone() });
        let only_going = CellChoices { follows: Some("groups".into()), edit: false, null: false };
        assert_eq!(choices(&mut viewer, 0, 3), only_going);
    }

    #[test]
    fn the_menus_actions_go_to_edit_and_set_null() {
        let mut viewer = with_rows();
        viewer.grid.cell_choices(0, 3);
        let SheetOutcome::Follow { table, .. } = viewer.act(SheetAction::Follow) else { panic!() };
        assert_eq!(table, "groups");
        viewer.act(SheetAction::Edit);
        assert!(viewer.grid.editing_full(), "the larger editor");
        viewer.key(KeyEvent::from(KeyCode::Esc));
        assert!(!viewer.grid.editing_full());
        viewer.act(SheetAction::SetNull);
        assert_eq!(viewer.grid.shown_cell(0, 3), Some(Cell::Null));
        assert!(viewer.has_changes());
    }

    #[test]
    fn rows_are_added_and_deleted_and_null_is_set() {
        let mut viewer = with_rows();
        // NULL where the column takes it, and not where it does not.
        viewer.key(KeyEvent::from(KeyCode::Right));
        let null = key(KeyCode::Char('n'), KeyModifiers::CONTROL | KeyModifiers::ALT);
        assert_eq!(viewer.key(null), SheetOutcome::Note("name is NOT NULL.".into()));
        viewer.key(KeyEvent::from(KeyCode::Right));
        viewer.key(KeyEvent::from(KeyCode::Down));
        viewer.key(null);
        assert_eq!(viewer.grid.shown_cell(1, 2), Some(Cell::Null));
        // The bio of row 2 was NULL already: nothing is held.
        assert!(!viewer.has_changes());
        // Row 3 to delete; a row added, at the top, its name typed.
        viewer.key(KeyEvent::from(KeyCode::Down));
        viewer.key(KeyEvent::from(KeyCode::Delete));
        viewer.key(KeyEvent::from(KeyCode::Insert));
        assert_eq!(viewer.grid.selected().0, 0);
        typed(&mut viewer, "New");
        viewer.key(KeyEvent::from(KeyCode::Enter));
        viewer.click(SheetHit::Submit, false);
        let (asked, changes) = sent(&mut viewer);
        assert_eq!(
            changes,
            [
                RowChange::Delete {
                    key: vec![("id".into(), "3".into())],
                    // Only while as read.
                    was: vec![
                        ("id".into(), Value::Text("3".into())),
                        ("name".into(), Value::Text("User 3".into())),
                        ("bio".into(), Value::Null),
                        ("group_id".into(), Value::Text("7".into())),
                    ],
                },
                RowChange::Insert { values: vec![("name".into(), Value::Text("New".into()))] },
            ]
        );
        // The insert failed: its row shows why.
        let failed = DatabaseReply::EditFailed {
            change: 1,
            message: "Field 'x' has no default.".into(),
            statement: "INSERT INTO users …".into(),
            row: Some(RowId::New(1)),
        };
        viewer.answer(asked.generation, asked.want, &failed);
        let failure = viewer.failure.clone().expect("failure");
        assert_eq!(failure.row, Some(RowId::New(1)));
        assert!(viewer.has_changes(), "the changes stay");
        // Undone, one after the other.
        viewer.key(key(KeyCode::Char('z'), KeyModifiers::CONTROL));
        viewer.key(key(KeyCode::Char('z'), KeyModifiers::CONTROL));
        viewer.key(key(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert!(!viewer.has_changes());
    }

    #[test]
    fn the_database_asks_first_and_submit_waits_for_the_user() {
        let mut viewer = with_rows();
        viewer.key(KeyEvent::from(KeyCode::Delete));
        viewer.click(SheetHit::Preview, false);
        let (asked, _) = sent(&mut viewer);
        assert!(matches!(asked.request, DatabaseRequest::Submit { preview: true, .. }));
        let shown = DatabaseReply::Edited { statements: vec!["DELETE …".into()], millis: 0 };
        let outcome = viewer.answer(asked.generation, asked.want, &shown);
        let statements = vec!["DELETE …".into()];
        assert_eq!(outcome, SheetOutcome::Preview { statements, dialect: sql::Dialect::MySql });
        assert!(viewer.has_changes(), "previewed, nothing made");
        viewer.act(SheetAction::Submit);
        let (asked, _) = sent(&mut viewer);
        let ask = DatabaseReply::Confirm { message: "This project runs in production.".into() };
        let outcome = viewer.answer(asked.generation, asked.want, &ask);
        assert_eq!(outcome, SheetOutcome::Confirm("This project runs in production.".into()));
        assert!(viewer.requests().iter().all(|asked| asked.want != Want::Edit), "waits");
        viewer.act(SheetAction::Confirmed);
        let (asked, _) = sent(&mut viewer);
        assert!(matches!(asked.request, DatabaseRequest::Submit { confirmed: true, .. }));
    }

    #[test]
    fn what_floon_holds_counts_once_it_has_every_edit() {
        let mut viewer = with_rows();
        viewer.key(KeyEvent::from(KeyCode::Insert));
        viewer.key(KeyEvent::from(KeyCode::Insert));
        let asked: Vec<_> =
            viewer.requests().into_iter().filter(|asked| asked.want == Want::Hold).collect();
        assert_eq!(asked.len(), 2);
        // The first answer is older than what shows, as is what another
        // interface did before floon had the second.
        let mut held = Edits::default();
        held.apply(RowEdit::Add);
        let answer = |edits: &Edits| DatabaseReply::Held { edits: Arc::new(edits.clone()) };
        viewer.answer(asked[0].generation, Want::Hold, &answer(&held));
        viewer.show_held(&held);
        assert_eq!(viewer.changes(), "2 rows changed");
        // The last counts: another interface added one more meanwhile.
        held.apply(RowEdit::Add);
        held.apply(RowEdit::Add);
        viewer.answer(asked[1].generation, Want::Hold, &answer(&held));
        assert_eq!(viewer.changes(), "3 rows changed");
        // Submitted by the other: gone, and the selection stays on a row.
        viewer.grid.cell_choices(5, 0);
        viewer.show_held(&Edits::default());
        assert!(!viewer.has_changes());
        assert_eq!(viewer.grid.selected().0, 2);
        assert!(viewer.requests().iter().all(|asked| asked.want != Want::Hold), "told, not asked");
    }

    #[test]
    fn a_boolean_is_toggled_in_the_way_its_database_keeps_it() {
        for (numeric, yes) in [(true, "1"), (false, "true")] {
            let mut viewer = with_rows();
            let generation = viewer.grid.generation();
            let mut columns = viewer.grid.columns().to_vec();
            columns[1] = ColumnInfo { type_name: "boolean".into(), numeric, ..columns[1].clone() };
            let row = vec![Cell::Number("1".into()), Cell::Null, Cell::Null, Cell::Null];
            let page = Page { columns, key: vec![0], rows: vec![row], offset: 0, more: false };
            let reply = DatabaseReply::Rows { page: Arc::new(page) };
            viewer.answer(generation, Want::Chunk(0), &reply);
            viewer.key(KeyEvent::from(KeyCode::Right));
            viewer.key(KeyEvent::from(KeyCode::Char(' ')));
            let shown = viewer.grid.shown_cell(0, 1).unwrap();
            assert_eq!(shown.text(), Some(yes));
        }
    }

    #[test]
    fn a_value_only_looked_at_is_not_changed() {
        let mut viewer = with_rows();
        // The bio of row 1 is NULL: opened and closed, it stays so.
        viewer.key(KeyEvent::from(KeyCode::Right));
        viewer.key(KeyEvent::from(KeyCode::Right));
        viewer.key(KeyEvent::from(KeyCode::Enter));
        assert!(viewer.grid.is_editing());
        viewer.key(KeyEvent::from(KeyCode::Enter));
        assert!(!viewer.grid.is_editing());
        assert!(!viewer.has_changes());
        // Typed and deleted again, it is the empty text.
        viewer.key(KeyEvent::from(KeyCode::Char('x')));
        viewer.key(KeyEvent::from(KeyCode::Backspace));
        viewer.key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(viewer.grid.shown_cell(0, 2), Some(Cell::Text(String::new())));
    }

    /// `with_rows`, the bio of row 1 long: its editor open, the value
    /// whole asked for.
    fn with_a_long_value() -> (TableViewer, GridRequest) {
        let mut viewer = with_rows();
        let generation = viewer.grid.generation();
        let columns = viewer.grid.columns().to_vec();
        let bio = Cell::Cut { start: "The start".into(), chars: 5000 };
        let row = vec![Cell::Number("1".into()), Cell::Text("A".into()), bio, Cell::Null];
        let page = Page { columns, key: vec![0], rows: vec![row], offset: 0, more: false };
        viewer.answer(generation, Want::Chunk(0), &DatabaseReply::Rows { page: Arc::new(page) });
        viewer.key(KeyEvent::from(KeyCode::Right));
        viewer.key(KeyEvent::from(KeyCode::Right));
        viewer.key(KeyEvent::from(KeyCode::Enter));
        let asked = viewer.requests().into_iter().find(|asked| asked.want == Want::Value(0, 2));
        (viewer, asked.expect("asks for the whole"))
    }

    #[test]
    fn the_start_of_a_long_value_is_never_set_for_all_of_it() {
        let enter = key(KeyCode::Enter, KeyModifiers::CONTROL);
        let gone = DatabaseReply::Failed { message: "The row is gone.".into() };
        let cell = Cell::Cut { start: "The start".into(), chars: 2_000_000 };
        for reply in [gone, DatabaseReply::Value { cell, cursor: None }] {
            let (mut viewer, asked) = with_a_long_value();
            viewer.key(enter);
            assert!(viewer.grid.is_editing(), "waits for it");
            viewer.answer(asked.generation, asked.want, &reply);
            typed(&mut viewer, "x");
            viewer.paste("y");
            viewer.click(SheetHit::EditorApply, false);
            assert!(!viewer.has_changes(), "{reply:?}");
        }
        // Whole, it is edited to the last tab and line end.
        let (mut viewer, asked) = with_a_long_value();
        let whole = "a\tb\r\nc";
        let reply = DatabaseReply::Value { cell: Cell::Text(whole.into()), cursor: None };
        viewer.answer(asked.generation, asked.want, &reply);
        typed(&mut viewer, "!");
        viewer.key(enter);
        assert_eq!(viewer.grid.shown_cell(0, 2), Some(Cell::Text(format!("{whole}!"))));
    }

    #[test]
    fn json_is_edited_laid_out_and_set_on_one_line() {
        let (mut viewer, asked) = with_a_long_value();
        let stored = r#"[{"cols": 2, "rows": 1}, {"cols": 3}]"#;
        let reply = DatabaseReply::Value { cell: Cell::Text(stored.into()), cursor: None };
        viewer.answer(asked.generation, asked.want, &reply);
        // Looked at, it is no change.
        viewer.key(key(KeyCode::Enter, KeyModifiers::ALT));
        assert!(!viewer.has_changes());
        // The cursor starts at the top: `"cols": 2` is on the third line.
        viewer.key(KeyEvent::from(KeyCode::Enter));
        let asked = viewer.requests().into_iter().find(|asked| asked.want == Want::Value(0, 2));
        let asked = asked.expect("asks for the whole");
        viewer.answer(asked.generation, asked.want, &reply);
        for code in [KeyCode::Down, KeyCode::Down, KeyCode::End, KeyCode::Left] {
            viewer.key(KeyEvent::from(code));
        }
        typed(&mut viewer, "4");
        viewer.key(key(KeyCode::Enter, KeyModifiers::ALT));
        let set = r#"[{"cols": 24, "rows": 1}, {"cols": 3}]"#;
        assert_eq!(viewer.grid.shown_cell(0, 2), Some(Cell::Text(set.into())));
        // Short enough for its cell, it is laid out all the same.
        viewer.key(KeyEvent::from(KeyCode::Enter));
        assert!(viewer.grid.editing_full());
    }

    #[test]
    fn the_keys_that_reach_it_in_any_terminal_submit_and_open_the_larger_editor() {
        // Typed, then Alt+Enter: set, and submitted at once.
        let mut viewer = with_rows();
        viewer.key(KeyEvent::from(KeyCode::Right));
        typed(&mut viewer, "Ann");
        viewer.key(key(KeyCode::Enter, KeyModifiers::ALT));
        assert!(!viewer.grid.is_editing());
        let (asked, _) = sent(&mut viewer);
        assert!(matches!(asked.request, DatabaseRequest::Submit { .. }));
        // Held, then Alt+Enter in the grid.
        let mut viewer = with_rows();
        viewer.key(KeyEvent::from(KeyCode::Right));
        typed(&mut viewer, "Ann");
        viewer.key(KeyEvent::from(KeyCode::Enter));
        viewer.key(key(KeyCode::Enter, KeyModifiers::ALT));
        sent(&mut viewer);
        // Shift+F2 opens the larger editor; Alt+Enter sets its value.
        let mut viewer = with_rows();
        viewer.key(KeyEvent::from(KeyCode::Right));
        viewer.key(key(KeyCode::F(2), KeyModifiers::SHIFT));
        assert!(viewer.grid.editing_full());
        typed(&mut viewer, "!");
        viewer.key(key(KeyCode::Enter, KeyModifiers::ALT));
        assert!(!viewer.grid.is_editing());
        assert_eq!(viewer.grid.shown_cell(0, 1), Some(Cell::Text("User 1!".into())));
    }

    #[test]
    fn a_long_value_typed_over_is_read_whole_first_and_set_only_while_as_read() {
        let (mut viewer, _) = with_a_long_value();
        viewer.key(KeyEvent::from(KeyCode::Esc));
        // Typed over: what it was is read before it is set; typing goes on
        // meanwhile.
        typed(&mut viewer, "N");
        typed(&mut viewer, "ew");
        let asked = viewer.requests().into_iter().find(|asked| asked.want == Want::Value(0, 2));
        let asked = asked.expect("asks for the whole");
        viewer.key(key(KeyCode::Enter, KeyModifiers::CONTROL));
        assert!(viewer.grid.is_editing(), "waits for it");
        let reply = DatabaseReply::Value { cell: Cell::Text("All of it".into()), cursor: None };
        viewer.answer(asked.generation, asked.want, &reply);
        viewer.key(key(KeyCode::Enter, KeyModifiers::CONTROL));
        assert_eq!(viewer.grid.shown_cell(0, 2), Some(Cell::Text("New".into())), "typed, kept");
        viewer.click(SheetHit::Submit, false);
        let (_, changes) = sent(&mut viewer);
        let RowChange::Update { set, .. } = &changes[0] else { panic!("{changes:?}") };
        assert_eq!(set[0].was, Some(Value::Text("All of it".into())));
    }

    #[test]
    fn nothing_is_changed_while_the_changes_are_made() {
        let mut viewer = with_rows();
        viewer.key(KeyEvent::from(KeyCode::Delete));
        viewer.click(SheetHit::Submit, false);
        let (asked, _) = sent(&mut viewer);
        for code in [KeyCode::Insert, KeyCode::Delete, KeyCode::Char('x'), KeyCode::Enter] {
            let outcome = viewer.key(KeyEvent::from(code));
            let wait = "Wait: the changes are being submitted.";
            assert_eq!(outcome, SheetOutcome::Note(wait.into()), "{code:?}");
        }
        viewer.click(SheetHit::Revert, false);
        viewer.key(key(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert_eq!(viewer.changes(), "1 row changed");
        viewer.answer(asked.generation, asked.want, &DatabaseReply::Failed { message: "x".into() });
        viewer.click(SheetHit::Revert, false);
        assert!(!viewer.has_changes() && viewer.failure.is_none());
    }

    #[test]
    fn text_that_looks_like_a_number_is_followed_as_text() {
        let mut viewer = with_rows();
        let generation = viewer.grid.generation();
        let mut columns = viewer.grid.columns().to_vec();
        columns[3].numeric = false;
        let row =
            [Cell::Number("1".into()), Cell::Text("A".into()), Cell::Null, Cell::Null].to_vec();
        let mut follow = |value: &str| {
            let mut row = row.clone();
            row[3] = Cell::Text(value.into());
            let columns = columns.clone();
            let page = Page { columns, key: vec![0], rows: vec![row], offset: 0, more: false };
            let reply = DatabaseReply::Rows { page: Arc::new(page) };
            viewer.answer(generation, Want::Chunk(0), &reply);
            viewer.key(KeyEvent::from(KeyCode::End));
            let outcome = viewer.key(key(KeyCode::Char('b'), KeyModifiers::CONTROL));
            let SheetOutcome::Follow { filter, .. } = outcome else { panic!("{outcome:?}") };
            filter
        };
        assert_eq!(follow("007"), "id = '007'");
        // MySQL reads a backslash in a literal: it can't end it.
        assert_eq!(follow("\\' OR 1=1 -- "), "id = '\\\\'' OR 1=1 -- '");
    }

    #[test]
    fn a_read_only_table_shows_values_and_says_why_it_is_not_edited() {
        let mut viewer = with_rows();
        viewer.listed(&DatabaseConnection { writable: false, ..viewer.database.clone() });
        viewer.key(KeyEvent::from(KeyCode::Enter));
        assert!(viewer.grid.showing_value(), "Enter shows the value");
        viewer.key(KeyEvent::from(KeyCode::Esc));
        let outcome = viewer.key(KeyEvent::from(KeyCode::F(2)));
        assert_eq!(outcome, SheetOutcome::Note("Read only: allow changes to edit.".into()));
        assert_eq!(viewer.click(SheetHit::Access, false), SheetOutcome::SetWritable(true));
    }

    #[test]
    fn a_foreign_key_opens_the_row_it_refers_to() {
        let mut viewer = with_rows();
        for _ in 0..3 {
            viewer.key(KeyEvent::from(KeyCode::Right));
        }
        let outcome = viewer.key(key(KeyCode::Char('b'), KeyModifiers::CONTROL));
        assert_eq!(
            outcome,
            SheetOutcome::Follow { table: "groups".into(), filter: "id = 7".into() }
        );
        assert!(viewer.grid.column_hint(3).is_some_and(|hint| hint.contains("→ groups.id")));
    }

    fn editable() -> TableViewer {
        let info = TableInfo { name: "users".into(), kind: TableKind::Table, rows: Some(1000) };
        let database = DatabaseConnection {
            id: "env".into(),
            name: "shop".into(),
            kind: protocol::DatabaseKind::MySql,
            source: protocol::ConnectionSource::Saved,
            target: String::new(),
            detail: ".env".into(),
            writable: true,
            production: false,
        };
        TableViewer::new(ProjectId::new(), TabId::new(), database, info)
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
