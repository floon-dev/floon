//! A database's query console, in a tab of the middle area, as an IDE has
//! it: statements written above, what the one at the cursor gives below.
//!
//! ```text
//! ╭────────╯ ⌨ shop × ╰───────────────────────────────────────────────╮
//! │ ▶ Run │ ⚿ Read only                                               │
//! │───────────────────────────────────────────────────────────────────│
//! │  1 ▎SELECT id, email FROM users WHERE id < 10;   ✓ 4 ms           │
//! │  2  SHOW TABLES;                                                  │
//! │───────────────────────────────────────────────────────────────────│
//! │    │ ⚷ id │ email               │                                 │
//! │  1 │    1 │ user1@example.com   │                                 │
//! │ Alt+Enter run   1–9 of 9   ✓ 4 ms   ◎ MariaDB · shop 127.0.0.1 │
//! ╰───────────────────────────────────────────────────────────────────╯
//! ```
//!
//! Only statements that read run: the database refuses the others, and
//! the console says so. Its text is kept on this computer, per database.

use std::{ops::Range, time::Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use model::{ProjectColor, ProjectId};
use protocol::{
    Access, DatabaseConnection, DatabaseKind, DatabaseReply, DatabaseRequest, Statement,
    StatementResult,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};
use sql::{Dialect, TokenKind};

use super::{
    ViewContext,
    grid::{self, ChunkRequest, Grid, Source, Want, grouped, wrap},
    put, tab_sheet,
    table_view::SheetOutcome,
};
use crate::{
    hit::{Hit, HitMap, TableHit},
    widgets::{CodeEditor, Decoration, EditorOutcome, EditorStyle},
};

/// Fewest rows the editor and the results each keep.
const LEAST: u16 = 3;

/// How often, at most, the text is saved while typed.
const SAVE_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

/// What has the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Editor,
    Results,
}

/// The last statement run, and how it went.
#[derive(Debug)]
struct Run {
    sql: String,
    /// Where it was in the text, as it was then.
    range: Range<usize>,
    /// The text's version then: while it is the same, `range` holds.
    version: u64,
    state: RunState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RunState {
    Running(Instant),
    Rows { millis: u64 },
    Done { changed: u64, millis: u64 },
    Failed(String),
}

#[derive(Debug)]
pub struct Console {
    project: ProjectId,
    connection: String,
    /// The database, as listed.
    database: DatabaseConnection,
    editor: CodeEditor,
    /// What the last statement with rows gave.
    grid: Option<Grid>,
    run: Option<Run>,
    focus: Focus,
    /// Rows the editor takes, once dragged.
    editor_rows: Option<u16>,
    /// The text as kept arrived, or the user wrote before it did.
    loaded: bool,
    /// The version of the text last saved, and when.
    saved: (u64, Instant),
    /// A statement to add once the text arrives.
    prefill: Option<String>,
    /// Where the line between the editor and the results was drawn, and
    /// the area they share.
    split: Option<(u16, Rect)>,
}

impl Console {
    #[must_use]
    pub fn new(project: ProjectId, database: DatabaseConnection) -> Self {
        Self {
            project,
            connection: database.id.clone(),
            database,
            editor: CodeEditor::default(),
            grid: None,
            run: None,
            focus: Focus::Editor,
            editor_rows: None,
            loaded: false,
            saved: (0, Instant::now()),
            prefill: None,
            split: None,
        }
    }

    /// The database as listed again: its name or where it is may have
    /// changed.
    pub fn listed(&mut self, database: &DatabaseConnection) {
        if database.id == self.connection {
            self.database = database.clone();
        }
    }

    #[must_use]
    pub fn grid_mut(&mut self) -> Option<&mut Grid> {
        if !self.shows_rows() {
            return None;
        }
        self.grid.as_mut()
    }

    fn dialect(&self) -> Dialect {
        match self.database.kind {
            DatabaseKind::MySql | DatabaseKind::MariaDb => Dialect::MySql,
            DatabaseKind::Postgres => Dialect::Postgres,
            DatabaseKind::Sqlite => Dialect::Sqlite,
        }
    }

    /// The request for the text as kept.
    #[must_use]
    pub fn text_request(&self) -> DatabaseRequest {
        DatabaseRequest::Console { project: self.project, connection: self.connection.clone() }
    }

    /// The text as kept arrived: shown, unless the user wrote meanwhile.
    pub fn loaded(&mut self, text: Option<String>) {
        if !self.loaded {
            self.loaded = true;
            if let Some(text) = text.filter(|_| self.editor.version() == 0) {
                self.editor.set_text(&text);
                self.saved.0 = self.editor.version();
            }
        }
        if let Some(statement) = self.prefill.take() {
            self.add(&statement);
        }
    }

    /// Adds `statement` on a line of its own at the end, and puts the
    /// cursor on it; if the text has it already, the cursor goes there.
    pub fn add(&mut self, statement: &str) {
        if !self.loaded {
            self.prefill = Some(statement.to_owned());
            return;
        }
        let text = self.editor.text();
        if let Some(at) = text.find(statement) {
            self.editor.place_at(at);
        } else {
            let gap = match text.trim_end().len() {
                0 => "",
                _ if text.ends_with("\n\n") => "",
                _ if text.ends_with('\n') => "\n",
                _ => "\n\n",
            };
            self.editor.place_at(text.len());
            self.editor.insert(&format!("{gap}{statement}"));
            let end = self.editor.cursor();
            self.editor.place_at(end - statement.len());
        }
        self.focus = Focus::Editor;
    }

    /// The request that keeps the text, if it changed since it was last
    /// kept: at once with `now`, else at most every second.
    pub fn save(&mut self, now: bool) -> Option<DatabaseRequest> {
        let version = self.editor.version();
        if !self.loaded || version == self.saved.0 || (!now && self.saved.1.elapsed() < SAVE_EVERY)
        {
            return None;
        }
        self.saved = (version, Instant::now());
        Some(DatabaseRequest::SaveConsole {
            project: self.project,
            connection: self.connection.clone(),
            text: self.editor.text(),
        })
    }

    pub fn paste(&mut self, text: &str) {
        self.focus = Focus::Editor;
        self.loaded = true;
        self.editor.insert(text);
    }

    /// The statement to run: the selection, if any, else the one at the
    /// cursor.
    fn chosen(&self) -> Option<(String, Range<usize>)> {
        let text = self.editor.text();
        if let Some(range) = self.editor.selection() {
            let chosen = &text[range.clone()];
            let start = range.start + (chosen.len() - chosen.trim_start().len());
            let trimmed = chosen.trim().trim_end_matches(';').trim_end();
            if !trimmed.is_empty() {
                return Some((trimmed.to_owned(), start..start + trimmed.len()));
            }
        }
        let statement = sql::statement_at(&text, self.editor.cursor(), self.dialect())?;
        Some((text[statement.range.clone()].to_owned(), statement.range))
    }

    /// Runs the statement chosen.
    fn run(&mut self) {
        let Some((sql, range)) = self.chosen() else {
            self.run = None;
            return;
        };
        let statement = Statement { sql: sql.clone(), access: Access::ReadOnly };
        let source = Source::Statement { statement, cursor: None };
        match &mut self.grid {
            Some(grid) => grid.set_source(source),
            None => {
                self.grid = Some(Grid::new(self.project, self.connection.clone(), source));
            }
        }
        let state = RunState::Running(Instant::now());
        self.run = Some(Run { sql, range, version: self.editor.version(), state });
    }

    /// Empties the text, undoably, and the results.
    fn clear(&mut self) {
        self.loaded = true;
        self.editor.clear();
        self.run = None;
        if let Some(grid) = &mut self.grid {
            grid.release();
        }
        self.focus = Focus::Editor;
    }

    /// Whether the results show rows.
    fn shows_rows(&self) -> bool {
        matches!(&self.run, Some(Run { state: RunState::Rows { .. }, .. }))
    }

    pub fn requests(&mut self) -> Vec<ChunkRequest> {
        self.grid.as_mut().map(Grid::requests).unwrap_or_default()
    }

    pub fn answer(&mut self, generation: u64, want: Want, reply: &DatabaseReply) {
        let Some(grid) = &mut self.grid else { return };
        let first = want == Want::Chunk(0) && generation == grid.generation();
        grid.answer(generation, want, reply);
        let Some(run) = self.run.as_mut().filter(|_| first) else { return };
        run.state = match reply {
            DatabaseReply::Ran { result, millis, .. } => match &**result {
                StatementResult::Rows { .. } => RunState::Rows { millis: *millis },
                StatementResult::Done { changed } => {
                    RunState::Done { changed: *changed, millis: *millis }
                }
            },
            DatabaseReply::Failed { message } => RunState::Failed(message.clone()),
            _ => return,
        };
    }

    /// Lets go of what the database holds for it.
    pub fn close(&mut self) -> Vec<ChunkRequest> {
        let Some(grid) = &mut self.grid else { return Vec::new() };
        grid.release();
        grid.requests().into_iter().filter(|request| request.want == Want::Release).collect()
    }

    fn is_run_key(key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::F(5) => true,
            KeyCode::Enter => ctrl || alt,
            KeyCode::Char('j') => ctrl,
            _ => false,
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> SheetOutcome {
        if let Some(grid) = self.grid_mut().filter(|grid| grid.showing_value()) {
            return outcome(grid.key(key));
        }
        if Self::is_run_key(key) {
            self.run();
            return SheetOutcome::None;
        }
        if key.code == KeyCode::Esc {
            self.focus = match self.focus {
                Focus::Editor if self.shows_rows() => Focus::Results,
                _ => Focus::Editor,
            };
            return SheetOutcome::None;
        }
        match self.focus {
            Focus::Editor => {
                self.loaded = true;
                match self.editor.key(key) {
                    EditorOutcome::Copy(text) => SheetOutcome::Copy(text),
                    EditorOutcome::Handled | EditorOutcome::Ignored => SheetOutcome::None,
                }
            }
            Focus::Results => match self.grid_mut() {
                Some(grid) => outcome(grid.key(key)),
                None => SheetOutcome::None,
            },
        }
    }

    /// A press at `at`; `extend` as with Shift held.
    pub fn click(&mut self, hit: Hit, double: bool, at: Position, extend: bool) -> SheetOutcome {
        let Hit::Table(hit) = hit else {
            if let Some(grid) = &mut self.grid {
                grid.close_value();
            }
            return SheetOutcome::None;
        };
        if let Some(grid) = self.grid_mut().filter(|grid| grid.showing_value()) {
            return outcome(grid.click(hit, double));
        }
        match hit {
            TableHit::Run => self.run(),
            TableHit::Clear => self.clear(),
            TableHit::Editor => {
                self.focus = Focus::Editor;
                if double {
                    self.editor.select_word(at.x, at.y);
                } else {
                    self.editor.press(at.x, at.y, extend);
                }
            }
            TableHit::Split | TableHit::Access => {}
            hit => {
                if self.shows_rows() {
                    self.focus = Focus::Results;
                }
                if let Some(grid) = self.grid_mut() {
                    return outcome(grid.click(hit, double));
                }
            }
        }
        SheetOutcome::None
    }

    /// The mouse, held down on the text, moved to `at`.
    pub fn drag_text(&mut self, at: Position) {
        self.editor.drag(at.x, at.y);
    }

    /// The wheel turned over the text.
    pub fn scroll_text(&mut self, lines: isize) {
        self.editor.scroll(lines);
    }

    /// The line between the text and the results, dragged to row `y`.
    pub fn resize(&mut self, y: u16) {
        let Some((_, area)) = self.split else { return };
        let most = area.height.saturating_sub(LEAST + 1);
        self.editor_rows = Some(y.saturating_sub(area.y).clamp(LEAST, most.max(LEAST)));
    }
}

fn outcome(outcome: grid::GridOutcome) -> SheetOutcome {
    match outcome {
        grid::GridOutcome::Copy(text) => SheetOutcome::Copy(text),
        grid::GridOutcome::None | grid::GridOutcome::Sorted => SheetOutcome::None,
    }
}

/// A duration, short: "36 ms", "1.2 s".
fn took(millis: u64) -> String {
    if millis < 1000 {
        format!("{millis} ms")
    } else {
        #[expect(clippy::cast_precision_loss, reason = "a time, shown short")]
        let seconds = millis as f64 / 1000.0;
        format!("{seconds:.1} s")
    }
}

/// Draws the console in the tab card, in place of the terminals; returns
/// where the cursor is while the text has the keys.
pub fn render(
    console: &mut Console,
    tab_card: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    let main = tab_sheet(tab_card, buf, ctx, hits)?;
    let line = |buf: &mut Buffer, y: u16, style: Style| {
        for x in tab_card.x + 1..tab_card.right().saturating_sub(1) {
            buf[(x, y)].set_symbol("─").set_style(style);
        }
    };
    render_toolbar(Rect { height: 1, ..main }, buf, ctx, hits);
    line(buf, main.y + 1, ctx.theme.border);
    let footer = Rect { y: main.bottom() - 1, height: 1, ..main };
    // The text and the results share what is between.
    let shared = Rect {
        y: main.y + 2,
        height: footer.y.saturating_sub(main.y + 2),
        width: main.width.saturating_sub(1),
        ..main
    };
    let most = shared.height.saturating_sub(LEAST + 1).max(LEAST);
    let rows = console.editor_rows.unwrap_or(shared.height * 2 / 5).clamp(LEAST, most);
    let split_y = shared.y + rows;
    console.split = Some((split_y, shared));
    let split_hit = Hit::Table(TableHit::Split);
    let split_style =
        if ctx.hovered(split_hit) { ctx.theme.border_active } else { ctx.theme.border };
    line(buf, split_y, split_style);
    hits.add(Rect::new(tab_card.x + 1, split_y, tab_card.width.saturating_sub(2), 1), split_hit);

    let text_area = Rect { height: rows, ..shared };
    let results =
        Rect { y: split_y + 1, height: shared.bottom().saturating_sub(split_y + 1), ..shared };
    let cursor = render_text(console, text_area, buf, ctx, hits);
    render_results(console, results, buf, ctx, hits);
    render_footer(console, footer, buf, ctx);
    let value = console.grid.as_ref().is_some_and(Grid::showing_value);
    cursor.filter(|_| console.focus == Focus::Editor && !value)
}

/// Run, Clear, and the access the console has.
fn render_toolbar(area: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>, hits: &mut HitMap) {
    let icons = ctx.theme.icons;
    let run_hit = Hit::Table(TableHit::Run);
    let green = ctx.theme.project_color(ProjectColor::Green);
    let label = format!(" {} Run ", icons.run);
    let run = put(buf, area.x, area.y, &label, Style::new().fg(green), area.right());
    if ctx.hovered(run_hit) {
        buf.set_style(run, ctx.theme.hover);
    }
    hits.add(run, run_hit);
    let clear_hit = Hit::Table(TableHit::Clear);
    let clear_style = if ctx.hovered(clear_hit) { ctx.theme.hover } else { ctx.theme.secondary };
    let clear = put(buf, run.right() + 1, area.y, " Clear ", clear_style, area.right());
    hits.add(clear, clear_hit);
    let x = put(buf, clear.right() + 1, area.y, "│", ctx.theme.border, area.right()).right() + 1;
    let access = format!("{} Read only", icons.lock);
    let access = put(buf, x, area.y, &access, ctx.theme.muted, area.right());
    hits.add(access, Hit::Table(TableHit::Access));
}

/// The text, coloured, the statement to run marked in the gutter and the
/// last run's outcome after it.
fn render_text(
    console: &mut Console,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    hits.add(area, Hit::Table(TableHit::Editor));
    let text = console.editor.text();
    let dialect = console.dialect();
    let colour = |color| Style::new().fg(ctx.theme.project_color(color));
    let styles: Vec<(Range<usize>, Style)> = sql::tokens(&text, dialect)
        .into_iter()
        .filter_map(|token| {
            let style = match token.kind {
                TokenKind::Keyword => colour(ProjectColor::Orange),
                TokenKind::Text => colour(ProjectColor::Green),
                TokenKind::Number => colour(ProjectColor::Cyan),
                TokenKind::Parameter | TokenKind::Quoted => colour(ProjectColor::Violet),
                TokenKind::Comment => ctx.theme.muted.add_modifier(Modifier::ITALIC),
                TokenKind::Word | TokenKind::Semicolon | TokenKind::Symbol => return None,
            };
            Some((token.range, style))
        })
        .collect();
    let marked = console.chosen().map(|(_, range)| (range, Style::new().fg(ctx.theme.accent)));
    // The outcome, after the statement it was of, while it is there.
    let note = console.run.as_ref().and_then(|run| {
        let end = if run.version == console.editor.version() {
            run.range.end
        } else {
            text.find(&run.sql)? + run.sql.len()
        };
        let (mark, style) = match &run.state {
            RunState::Running(_) => ("…".to_owned(), ctx.theme.muted),
            RunState::Rows { millis } | RunState::Done { millis, .. } => {
                (format!("✓ {}", took(*millis)), colour(ProjectColor::Green))
            }
            RunState::Failed(_) => ("✗ failed".to_owned(), Style::new().fg(ctx.theme.danger)),
        };
        Some((end, mark, style))
    });
    let decoration = Decoration {
        styles: &styles,
        marked,
        note: note.as_ref().map(|(end, mark, style)| (*end, mark.as_str(), *style)),
    };
    let style = EditorStyle {
        text: Style::new(),
        gutter: ctx.theme.muted,
        current_number: ctx.theme.secondary,
        selection: ctx.theme.selection,
        current_line: Style::new(),
    };
    let cursor = console.editor.render(area, buf, &style, &decoration);
    if console.editor.is_empty() && console.loaded {
        let x = area.x + 5;
        let hint = "Write SQL here; Alt+Enter runs the statement at the cursor.";
        put(buf, x, area.y, hint, ctx.theme.muted, area.right());
    }
    cursor
}

/// What the last run gave: its rows, how many it changed, or what went
/// wrong; before any, how to run one.
fn render_results(
    console: &mut Console,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let focused = console.focus == Focus::Results;
    let lines = |buf: &mut Buffer, lines: &[String], style: Style| {
        let width = usize::from(area.width.saturating_sub(4));
        let wrapped: Vec<String> = lines.iter().flat_map(|line| wrap(line, width)).collect();
        for (y, line) in (area.y + 1..area.bottom()).zip(&wrapped) {
            put(buf, area.x + 2, y, line, style, area.right());
        }
    };
    match console.run.as_ref().map(|run| &run.state) {
        None => {
            let hint = "Read only: statements that would change the database are refused.";
            lines(buf, &[hint.to_owned()], ctx.theme.muted);
        }
        Some(RunState::Running(_)) => lines(buf, &["Running…".to_owned()], ctx.theme.muted),
        Some(RunState::Done { changed, millis }) => {
            let rows = match changed {
                0 => "Done".to_owned(),
                1 => "1 row changed".to_owned(),
                n => format!("{} rows changed", grouped(*n)),
            };
            lines(buf, &[format!("{rows}, in {}.", took(*millis))], ctx.theme.secondary);
        }
        Some(RunState::Failed(message)) => {
            lines(buf, std::slice::from_ref(message), Style::new().fg(ctx.theme.danger));
        }
        Some(RunState::Rows { .. }) => {
            if let Some(grid) = &mut console.grid {
                grid::render(grid, area, focused, buf, ctx, hits);
            }
        }
    }
}

fn render_footer(console: &Console, area: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let keys: &[(&str, &str)] = match console.focus {
        Focus::Editor if console.shows_rows() => {
            &[("Alt+Enter", "run"), ("Ctrl+/", "comment"), ("Esc", "results")]
        }
        Focus::Editor => &[("Alt+Enter", "run"), ("Ctrl+/", "comment")],
        Focus::Results => &[("Enter", "value"), ("C", "copy"), ("Esc", "editor")],
    };
    let status = console.run.as_ref().and_then(|run| match &run.state {
        RunState::Rows { millis } | RunState::Done { millis, .. } => Some(took(*millis)),
        _ => None,
    });
    let position = match &console.grid {
        Some(grid) if console.shows_rows() => grid.position(),
        _ => String::new(),
    };
    let status = status.as_deref().map(|text| (text, ctx.theme.muted));
    let area = super::database::footer_label(&console.database, area, buf, ctx);
    grid::render_footer(&position, area, keys, status, buf, ctx);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use protocol::{Cell, ColumnInfo, Page};

    use super::*;

    fn database() -> DatabaseConnection {
        DatabaseConnection {
            id: "env".into(),
            name: "shop".into(),
            kind: DatabaseKind::MySql,
            source: protocol::ConnectionSource::Saved,
            target: String::new(),
            detail: ".env".into(),
        }
    }

    fn console() -> Console {
        let mut console = Console::new(ProjectId::new(), database());
        console.loaded(Some("select 1;\n\nselect id from users;".into()));
        console
    }

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn runs_the_statement_at_the_cursor_and_shows_its_rows() {
        let mut console = console();
        console.key(key(KeyCode::Enter, KeyModifiers::ALT));
        let asked = console.requests();
        let DatabaseRequest::Run { statement, cursor: None, .. } = &asked[0].request else {
            panic!("{asked:?}")
        };
        assert_eq!(statement.sql, "select id from users");
        let page = Page {
            columns: vec![ColumnInfo {
                name: "id".into(),
                type_name: "int".into(),
                nullable: true,
                key: false,
                numeric: true,
                binary: false,
                default: None,
            }],
            key: Vec::new(),
            rows: vec![vec![Cell::Number("1".into())]],
            offset: 0,
            more: false,
            writable: false,
        };
        let reply = DatabaseReply::Ran {
            cursor: Some(3),
            result: Arc::new(StatementResult::Rows { page }),
            millis: 4,
        };
        console.answer(asked[0].generation, asked[0].want, &reply);
        assert_eq!(console.run.as_ref().unwrap().state, RunState::Rows { millis: 4 });
        // Esc goes to the rows, and back.
        console.key(key(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(console.focus, Focus::Results);
        let copied = console.key(key(KeyCode::Char('c'), KeyModifiers::NONE));
        assert_eq!(copied, SheetOutcome::Copy("1".into()));
        console.key(key(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(console.focus, Focus::Editor);
        // Closed: the cursor is let go.
        let closing = console.close();
        assert_eq!(
            closing[0].request,
            DatabaseRequest::Release { project: console.project, cursor: 3 }
        );
    }

    #[test]
    fn runs_the_selection_and_says_what_failed() {
        let mut console = console();
        console.editor.select(0..9);
        console.key(key(KeyCode::F(5), KeyModifiers::NONE));
        let asked = console.requests();
        let DatabaseRequest::Run { statement, .. } = &asked[0].request else { panic!() };
        assert_eq!(statement.sql, "select 1");
        let failed = DatabaseReply::Failed { message: "Read only.".into() };
        console.answer(asked[0].generation, asked[0].want, &failed);
        assert_eq!(console.run.as_ref().unwrap().state, RunState::Failed("Read only.".into()));
        assert!(console.grid_mut().is_none());
    }

    #[test]
    fn keeps_the_text_and_adds_a_statement_once() {
        let mut console = Console::new(ProjectId::new(), database());
        console.add("SELECT * FROM `users`;");
        assert_eq!(console.editor.text(), "", "waits for the text kept");
        console.loaded(Some("select 1;".into()));
        assert_eq!(console.editor.text(), "select 1;\n\nSELECT * FROM `users`;");
        console.add("SELECT * FROM `users`;");
        assert_eq!(console.editor.text(), "select 1;\n\nSELECT * FROM `users`;");
        assert_eq!(console.editor.cursor(), 11);
        let Some(DatabaseRequest::SaveConsole { text, .. }) = console.save(true) else { panic!() };
        assert_eq!(text, "select 1;\n\nSELECT * FROM `users`;");
        assert_eq!(console.save(true), None, "saved already");
        // Clear empties it, and Ctrl+Z brings it back.
        console.click(Hit::Table(TableHit::Clear), false, Position::default(), false);
        assert_eq!(console.editor.text(), "");
        let Some(DatabaseRequest::SaveConsole { text, .. }) = console.save(true) else { panic!() };
        assert_eq!(text, "");
        console.key(key(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert_eq!(console.editor.text(), "select 1;\n\nSELECT * FROM `users`;");
    }
}
