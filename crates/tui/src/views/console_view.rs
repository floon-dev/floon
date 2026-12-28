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
//! While its database is read only, only statements that read run: the
//! others are refused, and the console says so. Once changes are allowed,
//! every statement runs, and those that destroy data ask first. Several
//! statements selected run one after the other, until one fails; what ran
//! is logged in the Output, the rows of the last in the Result. In a
//! manual transaction, nothing is kept until committed. Its text is kept
//! on this computer, per database.

use std::{collections::VecDeque, ops::Range, time::Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use model::{ProjectColor, ProjectId};
use protocol::{
    Access, DatabaseConnection, DatabaseReply, DatabaseRequest, Statement, StatementResult,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
};
use sql::{Dialect, StatementKind};

use super::{
    ViewContext,
    grid::{self, Grid, GridRequest, Source, Want},
    grouped, put,
    sheet::{self, SheetOutcome},
    text_width, took, truncate, wrap,
};
use crate::actions::SheetAction;
use crate::{
    hit::{Hit, HitMap, SheetHit},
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

/// A line of the Output: what ran, or what was done, and how it went.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Logged {
    sql: String,
    state: RunState,
}

/// What the results show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Output,
    Rows,
}

/// How statements are committed: each as it runs, or together by the
/// user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Auto,
    Manual,
}

/// Lines of the Output kept.
const LOGGED: usize = 200;

#[derive(Debug)]
pub struct Console {
    project: ProjectId,
    /// The database, as listed.
    database: DatabaseConnection,
    editor: CodeEditor,
    /// The text's tokens, of the version they are of: coloured anew
    /// only once it changes.
    tokens: (u64, Vec<sql::Token>),
    /// The statement chosen, of the text's version and the cursor and
    /// selection then.
    chosen: Option<(Chosen, Option<Choice>)>,
    /// What the last statement with rows gave.
    grid: Option<Grid>,
    /// Requests that close the cursors of results let go.
    released: Vec<GridRequest>,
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
    /// Statements to run once the one running is done, in order.
    queue: VecDeque<Choice>,
    /// What ran, the last last.
    log: Vec<Logged>,
    shown: Shown,
    mode: Mode,
    /// The manual transaction, once begun.
    transaction: Option<u64>,
    /// Rows changed in it.
    uncommitted: u64,
    /// A statement ran in it: until one does, it holds nothing to commit.
    holds: bool,
    /// Beginning one, to run the statements queued once it is.
    beginning: bool,
    /// Ending it: committing if true, else rolling back.
    ending: Option<bool>,
    /// Requests of its own to send: to begin a transaction or end it.
    pending: Vec<GridRequest>,
    /// Asked of the database's transactions, to tell apart old answers.
    generation: u64,
}

/// What decides the statement chosen: the text's version, the cursor and
/// the selection.
type Chosen = (u64, usize, Option<Range<usize>>);

/// A statement chosen, and where it is in the text.
type Choice = (String, Range<usize>);

impl Console {
    #[must_use]
    pub fn new(project: ProjectId, database: DatabaseConnection) -> Self {
        Self {
            project,
            database,
            editor: CodeEditor::default(),
            tokens: (u64::MAX, Vec::new()),
            chosen: None,
            grid: None,
            released: Vec::new(),
            run: None,
            focus: Focus::Editor,
            editor_rows: None,
            loaded: false,
            saved: (0, Instant::now()),
            prefill: None,
            split: None,
            queue: VecDeque::new(),
            log: Vec::new(),
            shown: Shown::Output,
            mode: Mode::Manual,
            transaction: None,
            uncommitted: 0,
            holds: false,
            beginning: false,
            ending: None,
            pending: Vec::new(),
            generation: 0,
        }
    }

    /// The database as listed again: its name or where it is may have
    /// changed.
    pub fn listed(&mut self, database: &DatabaseConnection) {
        if database.id == self.database.id {
            self.database = database.clone();
            // Read only from now on, the engine rolled it back.
            if !database.writable && self.transaction.is_some() {
                let message = "Read only: the transaction was rolled back.";
                self.log("ROLLBACK".into(), RunState::Failed(message.into()));
                self.transaction_over();
            }
        }
    }

    #[must_use]
    pub fn grid(&self) -> Option<&Grid> {
        self.grid.as_ref().filter(|_| self.shows_rows())
    }

    #[must_use]
    pub fn grid_mut(&mut self) -> Option<&mut Grid> {
        if !self.shows_rows() {
            return None;
        }
        self.grid.as_mut()
    }

    fn dialect(&self) -> Dialect {
        self.database.kind.dialect()
    }

    /// The request for the text as kept.
    #[must_use]
    pub fn text_request(&self) -> DatabaseRequest {
        DatabaseRequest::Console { project: self.project, connection: self.database.id.clone() }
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
            connection: self.database.id.clone(),
            text: self.editor.text(),
        })
    }

    pub fn paste(&mut self, text: &str) {
        self.focus = Focus::Editor;
        self.loaded = true;
        self.editor.insert(text);
    }

    /// The statement to run: the selection, if any, else the one at the
    /// cursor; found again only once the text, the cursor or the
    /// selection changed.
    fn chosen(&mut self) -> Option<Choice> {
        let now = (self.editor.version(), self.editor.cursor(), self.editor.selection());
        match &self.chosen {
            Some((then, chosen)) if *then == now => chosen.clone(),
            _ => {
                let chosen = self.find_chosen();
                self.chosen = Some((now, chosen.clone()));
                chosen
            }
        }
    }

    /// The statements to run: each of those selected, else the one at
    /// the cursor.
    fn chosen_all(&mut self) -> Vec<Choice> {
        let text = self.editor.text();
        if let Some(range) = self.editor.selection() {
            let selected = &text[range.clone()];
            let statements: Vec<Choice> = sql::statements(selected, self.dialect())
                .into_iter()
                .map(|statement| {
                    let at = range.start + statement.range.start..range.start + statement.range.end;
                    (text[at.clone()].to_owned(), at)
                })
                .collect();
            if statements.len() > 1 {
                return statements;
            }
        }
        self.chosen().into_iter().collect()
    }

    fn find_chosen(&self) -> Option<Choice> {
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

    /// Runs the statements chosen, one after the other.
    fn run(&mut self) {
        let chosen = self.chosen_all();
        if chosen.is_empty() {
            self.drop_results();
            return;
        }
        if self.beginning || self.ending.is_some() || self.is_running() {
            return;
        }
        self.decline();
        self.queue = chosen.into();
        self.run_next();
    }

    /// Whether a statement runs.
    fn is_running(&self) -> bool {
        matches!(self.run.as_ref().map(|run| &run.state), Some(RunState::Running(_)))
    }

    /// The statement that waits to be confirmed, if one does, is not run,
    /// nor those after it: something else was asked for since.
    fn decline(&mut self) {
        if matches!(self.run.as_ref().map(|run| &run.state), Some(RunState::Confirm(_))) {
            self.set_state(RunState::Failed("Not run.".into()));
            self.queue.clear();
        }
    }

    /// Runs the next statement queued; in a manual transaction not begun
    /// yet, begins it first.
    fn run_next(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        // A manual transaction begins with the first statement that may
        // change something; what only reads before it runs as in Auto.
        let writes = self.queue.front().is_some_and(|(sql, _)| self.writes(sql));
        if self.mode == Mode::Manual && self.transaction.is_none() && writes {
            self.begin();
            return;
        }
        let Some((sql, range)) = self.queue.pop_front() else { return };
        self.run_one(sql, range, false);
    }

    /// Whether `sql` may change something: it does not only read.
    fn writes(&self, sql: &str) -> bool {
        sql::statements(sql, self.dialect())
            .iter()
            .any(|statement| statement.kind != StatementKind::Read)
    }

    /// Runs `sql`, at `range` of the text; `confirmed` once the user
    /// agreed to what the database asked.
    fn run_one(&mut self, sql: String, range: Range<usize>, confirmed: bool) {
        // The engine decides what may run: while the database is read
        // only, it refuses what writes, and says how to allow it.
        let statement = Statement {
            sql: sql.clone(),
            access: Access::ReadWrite,
            confirmed,
            transaction: self.transaction,
        };
        let once = self.writes(&sql);
        let source = Source::Statement { statement, cursor: None, once };
        match &mut self.grid {
            Some(grid) => grid.set_source(source),
            None => {
                self.grid = Some(Grid::new(self.project, self.database.id.clone(), source));
            }
        }
        let state = RunState::Running(Instant::now());
        if !confirmed {
            self.log(sql.clone(), state.clone());
        } else if let Some(last) = self.log.last_mut() {
            last.state = state.clone();
        }
        self.run = Some(Run { sql, range, version: self.editor.version(), state });
    }

    fn log(&mut self, sql: String, state: RunState) {
        if self.log.len() >= LOGGED {
            self.log.remove(0);
        }
        self.log.push(Logged { sql, state });
    }

    /// The transaction is no longer open.
    fn transaction_over(&mut self) {
        // It was to run in it.
        self.decline();
        self.transaction = None;
        self.uncommitted = 0;
        self.ending = None;
    }

    /// The rows changed and not committed, in words, while a transaction
    /// is open.
    #[must_use]
    pub fn uncommitted(&self) -> Option<String> {
        self.transaction?;
        Some(match self.uncommitted {
            1 => "1 row not committed".to_owned(),
            n => format!("{n} rows not committed"),
        })
    }

    /// Whether it is the console of database `connection` of `project`.
    #[must_use]
    pub fn is_of(&self, project: ProjectId, connection: &str) -> bool {
        self.project == project && self.database.id == connection
    }

    /// A request of the console's own, for its transaction.
    fn own(&mut self, want: Want, request: DatabaseRequest) {
        self.generation += 1;
        self.pending.push(GridRequest { generation: self.generation, want, request });
    }

    fn begin(&mut self) {
        self.beginning = true;
        let request =
            DatabaseRequest::Begin { project: self.project, connection: self.database.id.clone() };
        self.own(Want::Begin, request);
    }

    /// Commits the transaction, or rolls it back.
    fn end(&mut self, commit: bool) {
        let Some(transaction) = self.transaction.filter(|_| self.ending.is_none()) else { return };
        if self.is_running() {
            return;
        }
        self.decline();
        self.ending = Some(commit);
        let project = self.project;
        let request = if commit {
            DatabaseRequest::Commit { project, transaction }
        } else {
            DatabaseRequest::Rollback { project, transaction }
        };
        self.own(Want::End, request);
    }

    /// Statements commit as they run, or once committed; while a
    /// transaction is open, it stays.
    fn switch_mode(&mut self) -> SheetOutcome {
        if self.transaction.is_some() {
            return SheetOutcome::Note("Commit or roll back first.".into());
        }
        self.decline();
        self.mode = match self.mode {
            Mode::Auto => Mode::Manual,
            Mode::Manual => Mode::Auto,
        };
        SheetOutcome::None
    }

    /// What the user agreed to, asked in a dialog.
    pub fn act(&mut self, action: SheetAction) {
        if action != SheetAction::Confirmed {
            return;
        }
        if let Some(run) = &self.run
            && let RunState::Confirm(_) = run.state
        {
            let (sql, range) = (run.sql.clone(), run.range.clone());
            self.run_one(sql, range, true);
        }
    }

    /// Empties the text, undoably, and the results.
    fn clear(&mut self) {
        self.loaded = true;
        self.editor.clear();
        self.drop_results();
        self.focus = Focus::Editor;
    }

    /// Lets go of the last run and its rows, and of what is logged.
    fn drop_results(&mut self) {
        if self.is_running() {
            return;
        }
        self.run = None;
        self.queue.clear();
        self.log.clear();
        self.shown = Shown::Output;
        if let Some(mut grid) = self.grid.take() {
            self.released.extend(grid.close());
        }
    }

    /// Whether the results show rows.
    fn shows_rows(&self) -> bool {
        self.shown == Shown::Rows && self.has_rows()
    }

    /// Whether the last statement gave rows.
    fn has_rows(&self) -> bool {
        matches!(&self.run, Some(Run { state: RunState::Rows { .. }, .. }))
    }

    /// What to ask for: the cursors let go of, and while a statement runs
    /// or shows rows, its rows.
    pub fn requests(&mut self) -> Vec<GridRequest> {
        let mut wanted = std::mem::take(&mut self.released);
        wanted.append(&mut self.pending);
        let reading = matches!(
            self.run.as_ref().map(|run| &run.state),
            Some(RunState::Running(_) | RunState::Rows { .. })
        );
        if let Some(grid) = &mut self.grid {
            wanted.extend(if reading { grid.requests() } else { grid.releases() });
        }
        wanted
    }

    pub fn answer(&mut self, generation: u64, want: Want, reply: &DatabaseReply) -> SheetOutcome {
        match want {
            Want::Begin | Want::End if generation == self.generation => {
                self.transaction_answer(want, reply);
                return SheetOutcome::None;
            }
            Want::Begin | Want::End => return SheetOutcome::None,
            _ => {}
        }
        let Some(grid) = &mut self.grid else { return SheetOutcome::None };
        let first = want == Want::Chunk(0) && generation == grid.generation();
        if !first {
            grid.answer(generation, want, reply);
            return SheetOutcome::None;
        }
        // Asked first: not the grid's to show.
        if let DatabaseReply::Confirm { message } = reply {
            self.set_state(RunState::Confirm(message.clone()));
            self.shown = Shown::Output;
            return SheetOutcome::Confirm(message.clone());
        }
        // Ended by the statement, or before it: what follows is not run,
        // as it would be in none.
        if let DatabaseReply::TransactionOver { message } = reply {
            self.set_state(RunState::Failed(message.clone()));
            self.transaction_over();
            self.queue.clear();
            self.shown = Shown::Output;
            return SheetOutcome::None;
        }
        grid.answer(generation, want, reply);
        let state = match reply {
            DatabaseReply::Ran { result, millis, .. } => match &**result {
                StatementResult::Rows { .. } => RunState::Rows { millis: *millis },
                StatementResult::Done { changed } => {
                    RunState::Done { changed: *changed, millis: *millis }
                }
            },
            DatabaseReply::Failed { message } => RunState::Failed(message.clone()),
            _ => return SheetOutcome::None,
        };
        match &state {
            RunState::Rows { .. } => self.shown = Shown::Rows,
            RunState::Done { changed, .. } => {
                self.shown = Shown::Output;
                if self.transaction.is_some() {
                    self.uncommitted += changed;
                }
            }
            _ => {
                self.shown = Shown::Output;
                self.queue.clear();
            }
        }
        let failed = matches!(state, RunState::Failed(_));
        self.set_state(state);
        if !failed {
            self.holds = self.transaction.is_some();
            self.run_next();
        } else if self.transaction.is_some() && !self.holds {
            // Begun for a statement that failed: there is nothing in it.
            self.end(false);
        }
        SheetOutcome::None
    }

    /// The state of the statement running, and of its line in the Output.
    fn set_state(&mut self, state: RunState) {
        if let Some(last) = self.log.last_mut() {
            last.state = state.clone();
        }
        if let Some(run) = &mut self.run {
            run.state = state;
        }
    }

    /// The transaction begun, or ended; or why not.
    fn transaction_answer(&mut self, want: Want, reply: &DatabaseReply) {
        match (want, reply) {
            (Want::Begin, DatabaseReply::Began { transaction }) => {
                self.beginning = false;
                self.transaction = Some(*transaction);
                self.uncommitted = 0;
                self.holds = false;
                self.log("BEGIN".into(), RunState::Done { changed: 0, millis: 0 });
                self.run_next();
            }
            (Want::End, DatabaseReply::Done) => {
                let sql = if self.ending == Some(true) { "COMMIT" } else { "ROLLBACK" };
                self.log(sql.into(), RunState::Done { changed: 0, millis: 0 });
                self.transaction_over();
            }
            (_, reply) => {
                let message = match reply {
                    DatabaseReply::Failed { message }
                    | DatabaseReply::TransactionOver { message } => message.clone(),
                    _ => "The database answered something else.".into(),
                };
                let sql = match (want, self.ending) {
                    (Want::Begin, _) => "BEGIN",
                    (_, Some(true)) => "COMMIT",
                    _ => "ROLLBACK",
                };
                self.log(sql.into(), RunState::Failed(message));
                self.shown = Shown::Output;
                self.queue.clear();
                self.beginning = false;
                // Not ended, it is rolled back all the same.
                if want == Want::End {
                    self.transaction_over();
                }
            }
        }
    }

    /// The requests that close cursors no longer read.
    pub fn releases(&mut self) -> Vec<GridRequest> {
        let mut released = std::mem::take(&mut self.released);
        released.extend(self.grid.as_mut().map(Grid::releases).unwrap_or_default());
        released
    }

    /// Lets go of what the database holds for it: an open transaction
    /// is rolled back.
    pub fn close(&mut self) -> Vec<GridRequest> {
        if let Some(transaction) = self.transaction.take() {
            let request = DatabaseRequest::Rollback { project: self.project, transaction };
            self.released.push(GridRequest { generation: 0, want: Want::Release, request });
        }
        self.run = None;
        if let Some(mut grid) = self.grid.take() {
            self.released.extend(grid.close());
        }
        std::mem::take(&mut self.released)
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
            return grid.key(key).into();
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
            Focus::Results => {
                self.grid_mut().map_or(SheetOutcome::None, |grid| grid.key(key).into())
            }
        }
    }

    /// A press at `at`; `extend` as with Shift held.
    pub fn click(
        &mut self,
        hit: SheetHit,
        double: bool,
        at: Position,
        extend: bool,
    ) -> SheetOutcome {
        if let Some(grid) = self.grid_mut().filter(|grid| grid.showing_value()) {
            return grid.click(hit, double).into();
        }
        match hit {
            SheetHit::Run => self.run(),
            SheetHit::Clear => self.clear(),
            // Not while it runs: its answer goes to the line it logged.
            SheetHit::ClearOutput if !self.is_running() => self.log.clear(),
            SheetHit::Access => return SheetOutcome::SetWritable(!self.database.writable),
            SheetHit::Transaction => return self.switch_mode(),
            SheetHit::Commit => self.end(true),
            SheetHit::Rollback => self.end(false),
            SheetHit::Confirm => self.act(SheetAction::Confirmed),
            SheetHit::Output => self.shown = Shown::Output,
            SheetHit::Result if self.has_rows() => self.shown = Shown::Rows,
            SheetHit::Editor => {
                self.focus = Focus::Editor;
                if double {
                    self.editor.select_word(at.x, at.y);
                } else {
                    self.editor.press(at.x, at.y, extend);
                }
            }
            SheetHit::Split | SheetHit::Result => {}
            hit => {
                if self.shows_rows() {
                    self.focus = Focus::Results;
                }
                if let Some(grid) = self.grid_mut() {
                    return grid.click(hit, double).into();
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

/// Draws the console in the tab card, in place of the terminals; returns
/// where the cursor is while the text has the keys.
pub fn render(
    console: &mut Console,
    tab_card: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    let frame = sheet::frame(tab_card, buf, ctx, hits)?;
    render_toolbar(console, frame.toolbar, buf, ctx, hits);
    // The text and the results share what is between.
    let shared = frame.body;
    let most = shared.height.saturating_sub(LEAST + 1).max(LEAST);
    let rows = console.editor_rows.unwrap_or(shared.height * 2 / 5).clamp(LEAST, most);
    let split_y = shared.y + rows;
    console.split = Some((split_y, shared));
    let split_hit = Hit::Sheet(SheetHit::Split);
    let split_style =
        if ctx.hovered(split_hit) { ctx.theme.border_active } else { ctx.theme.border };
    sheet::rule(tab_card, split_y, split_style, buf);
    hits.add(Rect::new(tab_card.x + 1, split_y, tab_card.width.saturating_sub(2), 1), split_hit);

    let text_area = Rect { height: rows, ..shared };
    let results =
        Rect { y: split_y + 1, height: shared.bottom().saturating_sub(split_y + 1), ..shared };
    let cursor = render_text(console, text_area, buf, ctx, hits);
    render_results(console, results, buf, ctx, hits);
    render_footer(console, frame.footer, buf, ctx, hits);
    let value = console.grid.as_ref().is_some_and(Grid::showing_value);
    cursor.filter(|_| console.focus == Focus::Editor && !value)
}

/// Run, Clear, whether the database may be changed, and how statements
/// are committed: with a manual transaction open, its buttons and the
/// rows it changed.
fn render_toolbar(
    console: &Console,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let icons = ctx.theme.icons;
    let right = area.right();
    let button =
        |label: &str, hit: SheetHit, style: Style, x: u16, buf: &mut Buffer, hits: &mut HitMap| {
            let hit = Hit::Sheet(hit);
            let style = if ctx.hovered(hit) { ctx.theme.hover } else { style };
            let area = put(buf, x, area.y, label, style, right);
            hits.add(area, hit);
            area
        };
    let green = Style::new().fg(ctx.theme.project_color(ProjectColor::Green));
    let run = button(&format!(" {} Run ", icons.run), SheetHit::Run, green, area.x, buf, hits);
    let clear = button(" Clear ", SheetHit::Clear, ctx.theme.secondary, run.right() + 1, buf, hits);
    let x = put(buf, clear.right() + 1, area.y, "│", ctx.theme.border, right).right();
    let access = sheet::access(&console.database, (x, area.y), right, buf, ctx, hits);
    let x = put(buf, access.right(), area.y, "│", ctx.theme.border, right).right();
    let mode = match console.mode {
        Mode::Auto => " Tx: Auto ",
        Mode::Manual => " Tx: Manual ",
    };
    let mode = button(mode, SheetHit::Transaction, ctx.theme.secondary, x, buf, hits);
    if console.transaction.is_some() {
        let commit = button(" Commit ", SheetHit::Commit, green, mode.right() + 1, buf, hits);
        let red = Style::new().fg(ctx.theme.danger);
        let rollback = button(" Rollback ", SheetHit::Rollback, red, commit.right() + 1, buf, hits);
        let pending = match console.uncommitted {
            0 => "Nothing changed yet".to_owned(),
            1 => "1 row not committed".to_owned(),
            n => format!("{} rows not committed", grouped(n)),
        };
        let style = Style::new().fg(ctx.theme.attention);
        put(buf, rollback.right() + 2, area.y, &pending, style, right);
    }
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
    hits.add(area, Hit::Sheet(SheetHit::Editor));
    let version = console.editor.version();
    if console.tokens.0 != version {
        console.tokens = (version, sql::tokens(&console.editor.text(), console.dialect()));
    }
    let colour = |color| Style::new().fg(ctx.theme.project_color(color));
    let styles: Vec<(Range<usize>, Style)> = console
        .tokens
        .1
        .iter()
        .filter_map(|token| Some((token.range.clone(), sheet::sql_style(token.kind, ctx)?)))
        .collect();
    let marked = console.chosen().map(|(_, range)| (range, Style::new().fg(ctx.theme.accent)));
    // The outcome, after the statement it was of, while it is there.
    let note = console.run.as_ref().and_then(|run| {
        let end = if run.version == version {
            run.range.end
        } else {
            console.editor.text().find(&run.sql)? + run.sql.len()
        };
        let (mark, style) = match &run.state {
            RunState::Running(_) => ("…".to_owned(), ctx.theme.muted),
            RunState::Rows { millis } | RunState::Done { millis, .. } => {
                (format!("✓ {}", took(*millis)), colour(ProjectColor::Green))
            }
            RunState::Failed(_) => ("✗ failed".to_owned(), Style::new().fg(ctx.theme.danger)),
            RunState::Confirm(_) => {
                ("? asks first".to_owned(), Style::new().fg(ctx.theme.attention))
            }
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
        let hint = "Write SQL here; Alt+Enter runs the statement at the cursor, or those selected.";
        put(buf, x, area.y, hint, ctx.theme.muted, area.right());
    }
    cursor
}

/// The Output and, once a statement gave rows, the Result, as tabs:
/// what ran, each with how it went, the last at the bottom; or the rows.
fn render_results(
    console: &mut Console,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    if area.height < 2 {
        return;
    }
    let mut x = area.x + 1;
    let tabs = [
        (" Output ", SheetHit::Output, Shown::Output),
        (" Result ", SheetHit::Result, Shown::Rows),
    ];
    for (label, hit, shown) in tabs {
        if shown == Shown::Rows && !console.has_rows() {
            continue;
        }
        let hit = Hit::Sheet(hit);
        let style = match (console.shown == shown, ctx.hovered(hit)) {
            (true, _) => ctx.theme.active,
            (false, true) => ctx.theme.hover,
            (false, false) => ctx.theme.muted,
        };
        let tab = put(buf, x, area.y, label, style, area.right());
        hits.add(tab, hit);
        x = tab.right() + 1;
    }
    if console.shown == Shown::Output && !console.log.is_empty() {
        let hit = Hit::Sheet(SheetHit::ClearOutput);
        let style = if ctx.hovered(hit) { ctx.theme.hover } else { ctx.theme.secondary };
        let label = " Clear ";
        let x = area.right().saturating_sub(text_width(label) + 1);
        let clear = put(buf, x, area.y, label, style, area.right());
        hits.add(clear, hit);
    }
    let body = Rect { y: area.y + 1, height: area.height - 1, ..area };
    if console.shows_rows() {
        let focused = console.focus == Focus::Results;
        if let Some(grid) = &mut console.grid {
            grid::render(grid, body, focused, buf, ctx, hits);
        }
        return;
    }
    render_output(console, body, buf, ctx, hits);
}

/// What ran, the last lines that fit; before anything, what may run.
fn render_output(
    console: &Console,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let width = usize::from(area.width.saturating_sub(4));
    if console.log.is_empty() {
        let hint = if console.database.writable {
            "Changes are allowed: statements that destroy data ask first."
        } else {
            "Read only: statements that would change the database are refused."
        };
        for (y, line) in (area.y..area.bottom()).zip(wrap(hint, width)) {
            put(buf, area.x + 2, y, &line, ctx.theme.muted, area.right());
        }
        return;
    }
    let prompt = format!("{}> ", console.database.name);
    let accent = Style::new().fg(ctx.theme.accent);
    // Each statement on its line, how it went on the next.
    let mut lines: Vec<OutputLine> = Vec::new();
    for logged in &console.log {
        let sql = one_line(&logged.sql);
        let room = width.saturating_sub(text_width(&prompt).into());
        lines.push((vec![(prompt.clone(), accent), (truncate(&sql, room), Style::new())], None));
        let green = Style::new().fg(ctx.theme.project_color(ProjectColor::Green));
        let red = Style::new().fg(ctx.theme.danger);
        let (outcome, style, hit) = match &logged.state {
            RunState::Running(_) => ("Running…".to_owned(), ctx.theme.muted, None),
            RunState::Rows { millis } => {
                (format!("✓ Rows in Result · {}", took(*millis)), green, None)
            }
            RunState::Done { changed, millis } => {
                let what = match changed {
                    0 if *millis == 0 => "✓ Done".to_owned(),
                    0 => format!("✓ Done · {}", took(*millis)),
                    1 => format!("✓ 1 row changed · {}", took(*millis)),
                    n => format!("✓ {} rows changed · {}", grouped(*n), took(*millis)),
                };
                (what, green, None)
            }
            RunState::Failed(message) => (format!("✗ {message}"), red, None),
            RunState::Confirm(message) => {
                let style = Style::new().fg(ctx.theme.attention);
                (format!("? {message}"), style, Some(Hit::Sheet(SheetHit::Confirm)))
            }
        };
        for (index, line) in wrap(&outcome, width.saturating_sub(10)).into_iter().enumerate() {
            let hit = hit.filter(|_| index == 0);
            lines.push((vec![(format!("  {line}"), style)], hit));
        }
    }
    let rows = usize::from(area.height);
    let first = lines.len().saturating_sub(rows);
    for (y, (pieces, hit)) in (area.y..area.bottom()).zip(lines.iter().skip(first)) {
        let mut x = area.x + 2;
        for (text, style) in pieces {
            x = put(buf, x, y, text, *style, area.right()).right();
        }
        // The one asked about runs once agreed.
        if let Some(hit) = hit {
            let style = if ctx.hovered(*hit) { ctx.theme.hover } else { ctx.theme.button };
            let button = put(buf, x + 2, y, " Run anyway ", style, area.right());
            hits.add(button, *hit);
        }
    }
}

/// A line of the Output: its pieces, and what a button on it does.
type OutputLine = (Vec<(String, Style)>, Option<Hit>);

/// A statement on one line: its lines joined by spaces.
fn one_line(sql: &str) -> String {
    sql.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn render_footer(
    console: &Console,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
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
    let shown = sheet::footer(&console.database, &position, keys, status, area, buf, ctx);
    if console.shows_rows() && console.grid.as_ref().is_some_and(Grid::can_count) {
        hits.add(shown, Hit::Sheet(SheetHit::Count));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use protocol::{Cell, ColumnInfo, DatabaseKind, Page};

    use super::*;

    fn database() -> DatabaseConnection {
        DatabaseConnection {
            id: "env".into(),
            name: "shop".into(),
            kind: DatabaseKind::MySql,
            source: protocol::ConnectionSource::Saved,
            target: String::new(),
            detail: ".env".into(),
            writable: false,
            production: false,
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
                ..ColumnInfo::default()
            }],
            key: Vec::new(),
            rows: vec![vec![Cell::Number("1".into())]],
            offset: 0,
            more: false,
        };
        let reply = DatabaseReply::Ran {
            cursor: Some(3),
            result: Arc::new(StatementResult::Rows { page, cut: false }),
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
        console.click(SheetHit::Clear, false, Position::default(), false);
        assert_eq!(console.editor.text(), "");
        let Some(DatabaseRequest::SaveConsole { text, .. }) = console.save(true) else { panic!() };
        assert_eq!(text, "");
        console.key(key(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert_eq!(console.editor.text(), "select 1;\n\nSELECT * FROM `users`;");
    }

    fn writable() -> Console {
        let database = DatabaseConnection { writable: true, ..database() };
        let mut console = Console::new(ProjectId::new(), database);
        console.loaded(Some("delete from logs;\nupdate users set a = 1 where id = 1;".into()));
        // Each statement committed as it runs: the tests of manual
        // transactions switch.
        console.mode = Mode::Auto;
        console
    }

    #[test]
    fn a_transaction_whose_first_statement_failed_is_rolled_back() {
        let mut console = writable();
        console.mode = Mode::Manual;
        console.editor.set_text("selec * from users;");
        console.key(key(KeyCode::Enter, KeyModifiers::ALT));
        let asked = console.requests();
        console.answer(asked[0].generation, Want::Begin, &DatabaseReply::Began { transaction: 4 });
        let (asked, _) = running(&mut console);
        let failed = DatabaseReply::Failed { message: "Syntax.".into() };
        console.answer(asked.generation, asked.want, &failed);
        let asked = console.requests();
        let end = asked.iter().find(|asked| asked.want == Want::End).expect("rolled back");
        let rollback = DatabaseRequest::Rollback { project: console.project, transaction: 4 };
        assert_eq!(end.request, rollback);
        console.answer(end.generation, Want::End, &DatabaseReply::Done);
        assert_eq!(console.uncommitted(), None);
        // One that ran something stays open after a failure.
        console.editor.set_text("update users set a = 1 where id = 1;\nselec;");
        console.editor.select(0..console.editor.text().len());
        console.key(key(KeyCode::Enter, KeyModifiers::ALT));
        let asked = console.requests();
        console.answer(asked[0].generation, Want::Begin, &DatabaseReply::Began { transaction: 5 });
        let (asked, _) = running(&mut console);
        console.answer(asked.generation, asked.want, &done(1));
        let (asked, _) = running(&mut console);
        console.answer(asked.generation, asked.want, &failed);
        assert!(console.requests().iter().all(|asked| asked.want != Want::End));
        assert_eq!(console.uncommitted().as_deref(), Some("1 row not committed"));
    }

    #[test]
    fn a_console_commits_only_when_told() {
        let database = DatabaseConnection { writable: true, ..database() };
        assert_eq!(Console::new(ProjectId::new(), database).mode, Mode::Manual);
    }

    fn done(changed: u64) -> DatabaseReply {
        DatabaseReply::Ran {
            cursor: None,
            result: Arc::new(StatementResult::Done { changed }),
            millis: 2,
        }
    }

    /// The statement the console runs now.
    fn running(console: &mut Console) -> (GridRequest, Statement) {
        let asked = console.requests();
        let run =
            asked.into_iter().find(|asked| matches!(asked.request, DatabaseRequest::Run { .. }));
        let run = run.expect("runs");
        let DatabaseRequest::Run { statement, .. } = &run.request else { unreachable!() };
        let statement = statement.clone();
        (run, statement)
    }

    #[test]
    fn writes_run_once_allowed_and_what_destroys_asks_first() {
        let mut console = writable();
        console.editor.place_at(0);
        console.key(key(KeyCode::Enter, KeyModifiers::ALT));
        let (asked, statement) = running(&mut console);
        assert_eq!(statement.access, Access::ReadWrite);
        assert!(!statement.confirmed);
        let ask = DatabaseReply::Confirm { message: "It deletes every row of logs.".into() };
        let outcome = console.answer(asked.generation, asked.want, &ask);
        assert_eq!(outcome, SheetOutcome::Confirm("It deletes every row of logs.".into()));
        console.act(SheetAction::Confirmed);
        let (asked, statement) = running(&mut console);
        assert!(statement.confirmed);
        console.answer(asked.generation, asked.want, &done(3));
        assert_eq!(console.log.len(), 1, "one line, confirmed or not");
        assert_eq!(console.log[0].state, RunState::Done { changed: 3, millis: 2 });
    }

    #[test]
    fn a_statement_not_confirmed_does_not_hold_up_the_next() {
        let mut console = writable();
        console.editor.place_at(0);
        console.key(key(KeyCode::F(5), KeyModifiers::NONE));
        let (asked, _) = running(&mut console);
        let ask = DatabaseReply::Confirm { message: "It deletes every row.".into() };
        console.answer(asked.generation, asked.want, &ask);
        // The dialog was closed; another statement runs.
        console.editor.place_at(console.editor.text().len());
        console.key(key(KeyCode::F(5), KeyModifiers::NONE));
        let (_, statement) = running(&mut console);
        assert!(statement.sql.starts_with("update users"), "{statement:?}");
        assert_eq!(console.log[0].state, RunState::Failed("Not run.".into()));
        // Agreed to late, the first is not run any more.
        console.act(SheetAction::Confirmed);
        assert_eq!(console.log.len(), 2);
        assert_eq!(console.requests(), Vec::new());
    }

    #[test]
    fn statements_selected_run_in_turn_until_one_fails() {
        let mut console = writable();
        console.loaded(None);
        console
            .editor
            .set_text("update a set x = 1 where id = 1;\nbad;\nupdate b set y = 2 where id = 2;");
        console.editor.select(0..console.editor.text().len());
        console.key(key(KeyCode::F(5), KeyModifiers::NONE));
        let (asked, statement) = running(&mut console);
        assert_eq!(statement.sql, "update a set x = 1 where id = 1");
        console.answer(asked.generation, asked.want, &done(1));
        let (asked, statement) = running(&mut console);
        assert_eq!(statement.sql, "bad");
        let failed = DatabaseReply::Failed { message: "Syntax error.".into() };
        console.answer(asked.generation, asked.want, &failed);
        assert!(console.queue.is_empty(), "the rest does not run");
        assert_eq!(console.log.len(), 2);
        assert_eq!(console.shown, Shown::Output);
    }

    #[test]
    fn a_manual_transaction_begins_with_what_changes_and_not_with_what_reads() {
        let mut console = writable();
        console.click(SheetHit::Transaction, false, Position::default(), false);
        console.editor.set_text("select 1;\nupdate users set a = 1 where id = 1;");
        console.editor.place_at(0);
        console.key(key(KeyCode::Enter, KeyModifiers::ALT));
        // It reads: no transaction, nothing to commit.
        let (asked, statement) = running(&mut console);
        assert_eq!(statement.transaction, None);
        assert_eq!(console.uncommitted(), None);
        console.answer(asked.generation, asked.want, &done(0));
        // It changes: one begins first.
        console.editor.place_at(console.editor.text().len());
        console.key(key(KeyCode::Enter, KeyModifiers::ALT));
        let asked = console.requests();
        assert!(matches!(asked[0].request, DatabaseRequest::Begin { .. }), "{asked:?}");
    }

    #[test]
    fn what_ran_is_cleared_and_the_text_stays() {
        let mut console = writable();
        console.editor.place_at(console.editor.text().len());
        console.key(key(KeyCode::Enter, KeyModifiers::ALT));
        let (asked, _) = running(&mut console);
        console.click(SheetHit::ClearOutput, false, Position::default(), false);
        assert_eq!(console.log.len(), 1, "not while it runs");
        console.answer(asked.generation, asked.want, &done(1));
        console.click(SheetHit::ClearOutput, false, Position::default(), false);
        assert_eq!(console.log.len(), 0);
        assert!(console.editor.text().contains("update users"));
    }

    #[test]
    fn a_manual_transaction_begins_first_and_is_committed_or_rolled_back() {
        let mut console = writable();
        console.click(SheetHit::Transaction, false, Position::default(), false);
        assert_eq!(console.mode, Mode::Manual);
        console.editor.place_at(console.editor.text().len());
        console.key(key(KeyCode::Enter, KeyModifiers::ALT));
        let asked = console.requests();
        assert!(matches!(asked[0].request, DatabaseRequest::Begin { .. }), "{asked:?}");
        console.answer(asked[0].generation, Want::Begin, &DatabaseReply::Began { transaction: 9 });
        let (asked, statement) = running(&mut console);
        assert_eq!(statement.transaction, Some(9));
        console.answer(asked.generation, asked.want, &done(1));
        assert_eq!(console.uncommitted, 1);
        // Open, it stays manual.
        let outcome = console.click(SheetHit::Transaction, false, Position::default(), false);
        assert_eq!(outcome, SheetOutcome::Note("Commit or roll back first.".into()));
        console.click(SheetHit::Commit, false, Position::default(), false);
        let asked = console.requests();
        let commit = asked.iter().find(|asked| asked.want == Want::End).expect("commit");
        assert_eq!(
            commit.request,
            DatabaseRequest::Commit { project: console.project, transaction: 9 }
        );
        console.answer(commit.generation, Want::End, &DatabaseReply::Done);
        assert_eq!(console.transaction, None);
        assert_eq!(console.log.last().map(|logged| logged.sql.as_str()), Some("COMMIT"));
        // One the server ended is no longer there to commit.
        console.key(key(KeyCode::Enter, KeyModifiers::ALT));
        let asked = console.requests();
        console.answer(asked[0].generation, Want::Begin, &DatabaseReply::Began { transaction: 5 });
        assert_eq!(console.uncommitted().as_deref(), Some("0 rows not committed"));
        let (asked, _) = running(&mut console);
        let over = DatabaseReply::TransactionOver { message: "Rolled back.".into() };
        console.answer(asked.generation, asked.want, &over);
        assert_eq!(console.uncommitted(), None);
        assert_eq!(console.run.as_ref().unwrap().state, RunState::Failed("Rolled back.".into()));
        // Closed with one open, it is rolled back.
        console.key(key(KeyCode::Enter, KeyModifiers::ALT));
        let asked = console.requests();
        console.answer(asked[0].generation, Want::Begin, &DatabaseReply::Began { transaction: 10 });
        let closing = console.close();
        assert!(closing.iter().any(|asked| asked.request
            == DatabaseRequest::Rollback { project: console.project, transaction: 10 }));
    }
}
