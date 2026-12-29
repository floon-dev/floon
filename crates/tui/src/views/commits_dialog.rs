//! The commits dialog, like editors': the commits a push sends and where
//! the branch goes, or the history of a branch; and the files each commit
//! changed, whose changes open in the diff viewer. For a push, Enter
//! pushes and Esc cancels; a history only closes, and one of incoming
//! commits offers to update with them.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use protocol::{
    CommitInfo, DiffSource, Direction, FileStatus, GitRequest, History, PushPlan, change_place,
    count,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::{
    Row, ViewContext, ago, centered, files::status_style, fill_rounded, floating_card, lift_text,
    lines::rule, list_scrollbar, panel_title, placement::Offset, put, text_width, truncate, wrap,
};
use crate::{
    hit::{CommitsButton, CommitsList, Hit, HitMap, Movable},
    widgets::ListScroll,
};

/// The most marks of plugins beside a commit.
const MOST_MARKS: usize = 3;

/// Which list has the arrow keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Commits,
    Files,
}

/// The files of a commit: received, or why they are not.
type CommitFiles = Result<Vec<(PathBuf, FileStatus)>, String>;

/// The commits a dialog shows.
#[derive(Debug)]
pub enum Commits {
    /// Those a push sends.
    Push(PushPlan),
    /// Those of a branch.
    History(History),
}

impl Commits {
    #[must_use]
    pub fn repository(&self) -> &Path {
        match self {
            Self::Push(plan) => &plan.repository,
            Self::History(history) => &history.repository,
        }
    }

    fn list(&self) -> &[CommitInfo] {
        match self {
            Self::Push(plan) => &plan.commits,
            Self::History(history) => &history.commits,
        }
    }

    /// Rows before the commits: for a push, the branch.
    fn lead(&self) -> usize {
        match self {
            Self::Push(_) => 1,
            Self::History(_) => 0,
        }
    }
}

#[derive(Debug)]
pub struct CommitsDialog {
    pub of: Commits,
    /// The row selected in the list of commits, and the file selected in
    /// it. For a push, the first row is the branch, which stands for all
    /// the commits together; the commits follow.
    commit: usize,
    file: usize,
    focus: Focus,
    /// The files of each selection received.
    files: HashMap<Selection, CommitFiles>,
    /// Selections whose files were asked for.
    asked: HashSet<Selection>,
    commits_scroll: ListScroll,
    files_scroll: ListScroll,
    /// Where the files were listed in the last frame, for the wheel.
    files_area: Rect,
    /// The whole message of each commit received, by its id.
    messages: HashMap<String, String>,
    message_scroll: ListScroll,
    /// Where the message showed in the last frame, and in how many rows.
    message_area: Rect,
    message_rows: usize,
    /// How far it was dragged from the middle of the screen.
    pub offset: Offset,
}

/// What the files and diffs are of: a commit, or the commits from `since`
/// up to `commit` together.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Selection {
    commit: String,
    since: Option<String>,
}

/// What a key or click in the dialog asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitsOutcome {
    None,
    Push,
    /// Cancel the push, or close the history.
    Close,
    /// Update with the incoming commits shown.
    Update,
    /// Show the changes of the selected commit.
    Diff,
    /// Show more of what a plugin says of a commit: this mark.
    Mark(usize),
}

/// Changes to show in the diff viewer: a title, the files, the one first.
pub type DiffFiles = (String, Vec<(DiffSource, FileStatus)>, usize);

impl CommitsDialog {
    #[must_use]
    pub fn new(of: Commits) -> Self {
        Self {
            of,
            commit: 0,
            file: 0,
            focus: Focus::Commits,
            files: HashMap::new(),
            asked: HashSet::new(),
            commits_scroll: ListScroll::default(),
            files_scroll: ListScroll::default(),
            files_area: Rect::default(),
            messages: HashMap::new(),
            message_scroll: ListScroll::default(),
            message_area: Rect::default(),
            message_rows: 0,
            offset: Offset::default(),
        }
    }

    /// Whether it shows what a push to `repository` sends.
    #[must_use]
    pub fn pushes(&self, repository: &Path) -> bool {
        matches!(&self.of, Commits::Push(plan) if plan.repository == repository)
    }

    /// Rows of the list of commits: for a push the branch first, then
    /// each commit.
    fn rows(&self) -> usize {
        self.of.list().len() + self.of.lead()
    }

    /// The commit selected; none on a push's branch row.
    fn selected(&self) -> Option<&CommitInfo> {
        self.commit.checked_sub(self.of.lead()).and_then(|index| self.of.list().get(index))
    }

    /// What the selected row stands for: a commit, or on a push's branch
    /// row, all of them from the oldest (the list is newest first).
    fn selection(&self) -> Option<Selection> {
        if let Some(commit) = self.selected() {
            return Some(Selection { commit: commit.id.clone(), since: None });
        }
        let Commits::Push(plan) = &self.of else { return None };
        let (newest, oldest) = (plan.commits.first()?, plan.commits.last()?);
        let since = (newest.id != oldest.id).then(|| oldest.id.clone());
        Some(Selection { commit: newest.id.clone(), since })
    }

    /// The files of the selection, once received.
    fn commit_files(&self) -> Option<&CommitFiles> {
        self.selection().and_then(|selection| self.files.get(&selection))
    }

    /// The request for the files of the selection, the first time they
    /// are needed.
    pub fn request(&mut self) -> Option<GitRequest> {
        let selection = self.selection()?;
        if !self.asked.insert(selection.clone()) {
            return None;
        }
        let Selection { commit, since } = selection;
        let repository = self.of.repository().to_owned();
        Some(GitRequest::CommitFiles { repository, commit, since })
    }

    /// Takes the files of `commit`, or of the commits `since` it, and the
    /// message of a commit alone.
    pub fn answer(
        &mut self,
        repository: &Path,
        commit: String,
        since: Option<String>,
        files: CommitFiles,
        message: Option<String>,
    ) {
        if repository != self.of.repository() {
            return;
        }
        if let Some(message) = message {
            self.messages.insert(commit.clone(), message);
        }
        self.files.insert(Selection { commit, since }, files);
    }

    /// The whole message of the commit selected, once received.
    fn message(&self) -> Option<&str> {
        self.selected().and_then(|commit| self.messages.get(&commit.id)).map(String::as_str)
    }

    /// The changes of the selection, from its selected file.
    #[must_use]
    pub fn diff_files(&self) -> Option<DiffFiles> {
        let selection = self.selection()?;
        let Some(Ok(files)) = self.commit_files() else { return None };
        if files.is_empty() {
            return None;
        }
        let sources = files
            .iter()
            .map(|(path, status)| {
                let source = DiffSource::Commit {
                    repository: self.of.repository().to_owned(),
                    commit: selection.commit.clone(),
                    since: selection.since.clone(),
                    path: path.clone(),
                };
                (source, *status)
            })
            .collect();
        let title = match (self.selected(), &self.of) {
            (Some(commit), _) => format!("{} {}", commit.short_id(), commit.summary),
            (None, Commits::Push(plan)) => format!(
                "{} → {} : {} · {}",
                plan.branch,
                plan.remote,
                plan.remote_branch,
                count(plan.commits.len(), "commit")
            ),
            (None, Commits::History(_)) => return None,
        };
        Some((title, sources, self.file.min(files.len() - 1)))
    }

    fn select_commit(&mut self, index: usize) {
        if index < self.rows() && index != self.commit {
            self.commit = index;
            self.file = 0;
            self.files_scroll.reset();
            self.message_scroll.reset();
        }
        self.commits_scroll.reveal();
    }

    fn file_count(&self) -> usize {
        match self.commit_files() {
            Some(Ok(files)) => files.len(),
            _ => 0,
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> CommitsOutcome {
        if key.code == KeyCode::Char('d') && key.modifiers == KeyModifiers::CONTROL {
            return CommitsOutcome::Diff;
        }
        let step = match key.code {
            KeyCode::Up => -1,
            KeyCode::Down => 1,
            KeyCode::PageUp => -10,
            KeyCode::PageDown => 10,
            KeyCode::Enter => {
                return match self.of {
                    Commits::Push(_) => CommitsOutcome::Push,
                    Commits::History(_) => CommitsOutcome::Diff,
                };
            }
            KeyCode::Esc => return CommitsOutcome::Close,
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Left | KeyCode::Right => {
                self.focus = match (self.focus, key.code) {
                    (_, KeyCode::Left) => Focus::Commits,
                    (_, KeyCode::Right) | (Focus::Commits, _) => Focus::Files,
                    (Focus::Files, _) => Focus::Commits,
                };
                if self.file_count() == 0 {
                    self.focus = Focus::Commits;
                }
                return CommitsOutcome::None;
            }
            _ => return CommitsOutcome::None,
        };
        match self.focus {
            Focus::Commits => {
                let last = self.rows().saturating_sub(1);
                self.select_commit(self.commit.saturating_add_signed(step).min(last));
            }
            Focus::Files => {
                let last = self.file_count().saturating_sub(1);
                self.file = self.file.saturating_add_signed(step).min(last);
                self.files_scroll.reveal();
            }
        }
        CommitsOutcome::None
    }

    /// A click on an element of the dialog.
    pub fn click(&mut self, hit: Hit, double: bool) -> CommitsOutcome {
        match hit {
            Hit::CommitsRow(index) => {
                self.focus = Focus::Commits;
                self.select_commit(index);
                CommitsOutcome::None
            }
            Hit::CommitsFile(index) => {
                self.focus = Focus::Files;
                self.file = index;
                if double { CommitsOutcome::Diff } else { CommitsOutcome::None }
            }
            Hit::PluginMark(mark) => CommitsOutcome::Mark(mark),
            Hit::CommitsButton(CommitsButton::Push) => CommitsOutcome::Push,
            Hit::CommitsButton(CommitsButton::Close) => CommitsOutcome::Close,
            Hit::CommitsButton(CommitsButton::Update) => CommitsOutcome::Update,
            Hit::CommitsButton(CommitsButton::Diff) => CommitsOutcome::Diff,
            _ => CommitsOutcome::None,
        }
    }

    /// Scrolls the list under the pointer at `at`.
    pub fn scroll(&mut self, at: Position, delta: isize) {
        if self.message_area.contains(at) {
            self.message_scroll.by(delta);
        } else if self.files_area.contains(at) {
            self.files_scroll.by(delta);
        } else {
            self.commits_scroll.by(delta);
        }
    }

    fn list(&mut self, list: CommitsList) -> (&mut ListScroll, usize) {
        match list {
            CommitsList::Commits => {
                let total = self.rows();
                (&mut self.commits_scroll, total)
            }
            CommitsList::Files => {
                let total = self.file_count();
                (&mut self.files_scroll, total)
            }
            CommitsList::Message => (&mut self.message_scroll, self.message_rows),
        }
    }

    /// A press on a list's scrollbar at screen row `row`; returns where its
    /// thumb is held, for dragging.
    pub fn grab(&mut self, list: CommitsList, row: u16) -> Option<u16> {
        let (scroll, total) = self.list(list);
        scroll.grab(row, total)
    }

    pub fn drag(&mut self, list: CommitsList, row: u16, grab: u16) {
        let (scroll, total) = self.list(list);
        scroll.drag(row, grab, total);
    }

    /// Where it shows: in the middle, or where it was dragged.
    #[must_use]
    pub fn area(&self, screen: Rect) -> Rect {
        self.offset.place(Self::base_area(screen), screen)
    }

    /// Most of the screen unless dragged: commits and their files want
    /// room.
    #[must_use]
    pub fn base_area(screen: Rect) -> Rect {
        let width = (screen.width * 3 / 4).clamp(screen.width.min(60), 126);
        let height = (screen.height * 7 / 10).clamp(screen.height.min(16), 36);
        centered(screen, width, height)
    }
}

/// The frame, divided like the diff viewer's:
///
/// ```text
/// ╭ PUSH  to floon ──────────────────────────────────╮
/// │ main → origin : main   new branch                │
/// ├──────────────────────┬───────────────────────────┤
/// │ Commits 2            │ Files 62                  │
/// │ 9fb1a73 Git panel…   ┃ changes.rs  crates/tui/…  ┃
/// ├──────────────────────┴───────────────────────────┤
/// │ Enter push · Tab files    Show diff  Cancel  Push │
/// ╰──────────────────────────────────────────────────╯
/// ```
pub fn render(
    dialog: &mut CommitsDialog,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    hits.add(screen, Hit::Backdrop);
    let area = dialog.area(screen);
    let border = ctx.theme.float_border;
    floating_card(buf, area, ("", area.x, Style::new()), border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    hits.add(Rect { height: 1, ..area }, Hit::MoveHandle(Movable::Commits));
    let (left, right) = (area.x, area.right().saturating_sub(1));
    let (top, bottom) = (area.y, area.bottom().saturating_sub(1));
    let repository = dialog.of.repository().file_name().unwrap_or_default().to_string_lossy();
    let (title, detail) = match &dialog.of {
        Commits::Push(_) => (" Push ", format!(" to {repository} ")),
        Commits::History(history) => {
            let branch = history.branch.as_deref().unwrap_or("no branch");
            match &history.direction {
                Some(Direction::Incoming { upstream }) => {
                    (" Incoming ", format!(" {upstream} → {branch} · {repository} "))
                }
                Some(Direction::Outgoing { upstream: Some(upstream) }) => {
                    (" Outgoing ", format!(" {branch} → {upstream} · {repository} "))
                }
                Some(Direction::Outgoing { upstream: None }) => {
                    (" Outgoing ", format!(" {branch}, on no remote yet · {repository} "))
                }
                None => (" History ", format!(" {branch} · {repository} ")),
            }
        }
    };
    let drawn = put(buf, left + 2, top, title, panel_title(ctx), right);
    put(buf, drawn.right(), top, &detail, ctx.theme.secondary, right);
    if area.height < 10 || area.width < 30 {
        return;
    }
    let inner = |y: u16| Rect::new(left + 2, y, right - left - 3, 1);
    let footer = bottom - 1;
    let line = |buf: &mut Buffer, y: u16| {
        rule(buf, Position::new(left, y), Position::new(right, y), ctx.theme.border);
    };
    line(buf, footer - 1);

    // The commits, and the files of the one selected: side by side where
    // there is room, else one above the other; each under its heading and
    // a line, scrolled with a scrollbar on the line to its right.
    let lists = Rect::new(left + 1, top + 1, right - left - 1, footer - 1 - (top + 1));
    let (commits, files) = if lists.width >= 80 {
        let split = left + lists.width * 11 / 20;
        line(buf, top + 2);
        rule(buf, Position::new(split, top), Position::new(split, footer - 1), ctx.theme.border);
        (
            Rect { width: split - lists.x, ..lists },
            Rect { x: split + 1, width: right - split - 1, ..lists },
        )
    } else {
        let middle = lists.y + lists.height / 2;
        for y in [top + 2, middle, middle + 2] {
            line(buf, y);
        }
        (
            Rect { height: middle - lists.y, ..lists },
            Rect { y: middle + 1, height: lists.bottom() - middle - 1, ..lists },
        )
    };
    // A commit's message below its files, where there is room.
    let (files, message) = match dialog.message() {
        Some(_) if files.height >= 12 => {
            let height = (files.height * 2 / 5).max(5);
            let y = files.bottom() - height;
            let edges = (Position::new(files.x - 1, y), Position::new(files.right(), y));
            rule(buf, edges.0, edges.1, ctx.theme.border);
            let message = Rect { y: y + 1, height: height - 1, ..files };
            (Rect { height: y - files.y, ..files }, message)
        }
        _ => (files, Rect::default()),
    };
    dialog.files_area = files;
    dialog.message_area = message;
    render_commits(dialog, commits, buf, ctx, hits);
    render_files(dialog, files, buf, ctx, hits);
    render_message(dialog, message, buf, ctx, hits);
    render_footer(dialog, inner(footer), buf, ctx, hits);
}

/// "main → origin : main", where the branch goes.
fn render_target(plan: &PushPlan, inner: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let right = inner.right().saturating_sub(1);
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let remote = Style::new().fg(ctx.theme.accent);
    let parts = [
        (plan.branch.as_str(), bold),
        (" → ", ctx.theme.muted),
        (plan.remote.as_str(), remote),
        (" : ", ctx.theme.muted),
        (plan.remote_branch.as_str(), remote.add_modifier(Modifier::BOLD)),
    ];
    let mut x = inner.x;
    for (text, style) in parts {
        x = put(buf, x, inner.y, text, style, right).right();
    }
    if plan.new_branch {
        put(buf, x + 2, inner.y, "new branch", ctx.theme.tint(ctx.theme.busy), right);
    }
}

/// A heading of a list, e.g. "Commits 3".
fn heading(text: &str, detail: &str, area: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let right = area.right().saturating_sub(1);
    let drawn = put(buf, area.x + 1, area.y, text, ctx.theme.heading, right);
    put(buf, drawn.right() + 1, area.y, detail, ctx.theme.muted, right);
}

/// The rows of a list below its heading and the line under it, and the
/// track of its scrollbar on the line to its right.
fn list_rows(area: Rect) -> (Rect, Rect) {
    let rows = Rect { y: area.y + 2, height: area.height.saturating_sub(2), ..area };
    (rows, Rect { x: rows.right(), width: 1, ..rows })
}

fn render_commits(
    dialog: &mut CommitsDialog,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let commits = dialog.of.list();
    let lead = dialog.of.lead();
    let detail = match &dialog.of {
        Commits::Push(_) => commits.len().to_string(),
        Commits::History(history) => {
            let shown = if history.more {
                format!("latest {}", commits.len())
            } else {
                commits.len().to_string()
            };
            match history.unpushed.len() {
                0 => shown,
                n => format!("{shown} · ↑{n} not pushed"),
            }
        }
    };
    heading("Commits", &detail, area, buf, ctx);
    let (rows, track) = list_rows(area);
    let total = dialog.rows();
    let first = dialog.commits_scroll.layout(rows.height, track, total, Some(dialog.commit));
    let lit = dialog.focus == Focus::Commits;
    // Room for what plugins say of commits, once they say it of one here.
    let marked = |commit: &CommitInfo| ctx.plugins.commit_marks(&commit.id).count();
    let visible = commits.iter().skip(first.saturating_sub(lead)).take(rows.height.into());
    let marks = visible.map(marked).max().unwrap_or(0).min(MOST_MARKS);
    let marks = 2 * u16::try_from(marks).unwrap_or(0);
    for (y, index) in (rows.y..rows.bottom()).zip(first..total) {
        let line = Rect::new(rows.x, y, rows.width, 1);
        let hit = Hit::CommitsRow(index);
        highlight(line, index == dialog.commit, lit, hit, buf, ctx);
        hits.add(line, hit);
        // For a push, the branch first, standing for all the commits;
        // then each, indented below it.
        let Some(commit) = index.checked_sub(lead).and_then(|index| commits.get(index)) else {
            if let Commits::Push(plan) = &dialog.of {
                render_target(plan, Rect { x: line.x + 1, ..line }, buf, ctx);
            }
            continue;
        };
        // In a history, those not pushed yet are marked.
        if let Commits::History(history) = &dialog.of
            && history.is_unpushed(&commit.id)
        {
            let style = Style::new().fg(ctx.theme.accent);
            put(buf, line.x + 1, y, "↑", style, line.right());
        }
        let start = line.x + 11;
        let mut row = Row::new(line, start + marks, line.right().saturating_sub(1));
        let when = ago(ctx.now, u64::try_from(commit.time).unwrap_or(0));
        row.detail(buf, &when, ctx.theme.muted);
        row.detail_shortened(buf, &commit.author, ctx.theme.muted, 16);
        put(buf, line.x + 3, y, commit.short_id(), ctx.theme.muted, line.right());
        row.label(buf, &commit.summary, Style::new());
        ctx.commit_marks(&commit.id, false, start, y, start + marks, buf, hits);
    }
    lift_selected(rows, first, dialog.commit, lit, buf, ctx);
    if commits.is_empty() && rows.height > 1 {
        let (text, y) = match dialog.of {
            Commits::Push(_) => ("No new commits: only the branch is made on the remote", 1),
            Commits::History(History { direction: Some(Direction::Incoming { .. }), .. }) => {
                ("Up to date: nothing comes in", 0)
            }
            Commits::History(History { direction: Some(Direction::Outgoing { .. }), .. }) => {
                ("Nothing to push: every commit is pushed", 0)
            }
            Commits::History(_) => ("No commits yet", 0),
        };
        put(buf, rows.x + 3, rows.y + y, text, ctx.theme.muted, rows.right());
    }
    let hit = Hit::CommitsScrollbar(CommitsList::Commits);
    list_scrollbar(&dialog.commits_scroll, total, hit, buf, ctx, hits);
}

fn render_files(
    dialog: &mut CommitsDialog,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    // How many, and of which commit.
    let detail = match dialog.commit_files() {
        Some(Ok(files)) => {
            let of = dialog.selected().map_or("all commits", CommitInfo::short_id);
            format!("{} · {of}", files.len())
        }
        _ => String::new(),
    };
    heading("Files", &detail, area, buf, ctx);
    let (rows, track) = list_rows(area);
    let message = |text: &str, style: Style, buf: &mut Buffer| {
        put(buf, rows.x + 1, rows.y, text, style, rows.right());
    };
    let files = match dialog.commit_files() {
        None if dialog.of.list().is_empty() => return,
        None => {
            message("Loading…", ctx.theme.muted, buf);
            return;
        }
        Some(Err(err)) => {
            message(err, Style::new().fg(ctx.theme.danger), buf);
            return;
        }
        Some(Ok(files)) => files.clone(),
    };
    let first = dialog.files_scroll.layout(rows.height, track, files.len(), Some(dialog.file));
    let lit = dialog.focus == Focus::Files;
    for (y, (index, (path, status))) in
        (rows.y..rows.bottom()).zip(files.iter().enumerate().skip(first))
    {
        let line = Rect::new(rows.x, y, rows.width, 1);
        let hit = Hit::CommitsFile(index);
        highlight(line, index == dialog.file, lit, hit, buf, ctx);
        hits.add(line, hit);
        // Long names and places end in an ellipsis rather than cut off.
        let right = line.right().saturating_sub(1);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = truncate(&name, usize::from(right.saturating_sub(line.x + 1)));
        let drawn = put(buf, line.x + 1, y, &name, status_style(*status, ctx), right);
        let x = drawn.right() + 2;
        if x + 3 < right {
            let place = change_place(dialog.of.repository(), path);
            let place = truncate(&place, usize::from(right - x));
            put(buf, x, y, &place, ctx.theme.muted, right);
        }
    }
    lift_selected(rows, first, dialog.file, lit, buf, ctx);
    let hit = Hit::CommitsScrollbar(CommitsList::Files);
    list_scrollbar(&dialog.files_scroll, files.len(), hit, buf, ctx, hits);
}

/// The whole message of the commit selected, wrapped, its summary in
/// bold, scrolled with a scrollbar on the line to its right.
fn render_message(
    dialog: &mut CommitsDialog,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some(message) = dialog.message().filter(|_| !area.is_empty()) else {
        dialog.message_rows = 0;
        return;
    };
    let width = usize::from(area.width.saturating_sub(2));
    let mut rows: Vec<(String, Style)> = Vec::new();
    for (at, line) in message.lines().enumerate() {
        let style = if at == 0 { Style::new().add_modifier(Modifier::BOLD) } else { Style::new() };
        rows.extend(wrap(line, width).into_iter().map(|row| (row, style)));
    }
    let track = Rect { x: area.right(), width: 1, ..area };
    let first = dialog.message_scroll.layout(area.height, track, rows.len(), None);
    for (y, (text, style)) in (area.y..area.bottom()).zip(rows.iter().skip(first)) {
        put(buf, area.x + 1, y, text, *style, area.right().saturating_sub(1));
    }
    dialog.message_rows = rows.len();
    let hit = Hit::CommitsScrollbar(CommitsList::Message);
    list_scrollbar(&dialog.message_scroll, rows.len(), hit, buf, ctx, hits);
}

/// The text of the selected row, of those from `first` in `rows`, in the
/// highlight's colour while its list has the keys.
fn lift_selected(
    rows: Rect,
    first: usize,
    selected: usize,
    lit: bool,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let Some(offset) = selected.checked_sub(first).and_then(|at| u16::try_from(at).ok()) else {
        return;
    };
    if lit && offset < rows.height {
        lift_text(buf, Rect { y: rows.y + offset, height: 1, ..rows }, ctx.theme.highlight);
    }
}

/// Lights the selected row, more while its list has the keys, and the
/// hovered one.
fn highlight(
    line: Rect,
    selected: bool,
    lit: bool,
    hit: Hit,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let outside = ctx.theme.surface_color();
    if selected {
        let fill = if lit { ctx.theme.highlight } else { ctx.theme.highlight_dim };
        fill_rounded(buf, line, fill, outside);
    } else if ctx.hovered(hit) {
        fill_rounded(buf, line, ctx.theme.hover, outside);
    }
}

/// Keys on the left, buttons on the right: [Show diff] [Cancel] [Push],
/// or for a history [Show diff] [Close].
fn render_footer(
    dialog: &CommitsDialog,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let can_diff = dialog.diff_files().is_some();
    let (mut buttons, keys) = match dialog.of {
        Commits::Push(_) => (
            vec![(CommitsButton::Push, " Push "), (CommitsButton::Close, " Cancel ")],
            "Enter push · Tab files · Ctrl+D diff · Esc cancel",
        ),
        // Incoming commits can be updated with right here, and outgoing
        // ones pushed, once the push is checked.
        Commits::History(History {
            direction: Some(Direction::Incoming { .. }),
            ref commits,
            ..
        }) if !commits.is_empty() => (
            vec![(CommitsButton::Update, " Update "), (CommitsButton::Close, " Close ")],
            "Enter diff · Tab files · Esc close",
        ),
        Commits::History(History {
            direction: Some(Direction::Outgoing { .. }),
            ref commits,
            ..
        }) if !commits.is_empty() => (
            vec![(CommitsButton::Push, " Push… "), (CommitsButton::Close, " Close ")],
            "Enter diff · Tab files · Esc close",
        ),
        Commits::History(_) => {
            (vec![(CommitsButton::Close, " Close ")], "Enter diff · Tab files · Esc close")
        }
    };
    if can_diff {
        buttons.push((CommitsButton::Diff, " Show diff "));
    }
    let mut x = row.right();
    for (button, label) in buttons {
        let hit = Hit::CommitsButton(button);
        x = x.saturating_sub(text_width(label));
        let style = match (button, ctx.hovered(hit)) {
            (CommitsButton::Push | CommitsButton::Update, true) => {
                ctx.theme.filled_hover(ctx.theme.accent)
            }
            (CommitsButton::Push | CommitsButton::Update, false) => ctx.theme.selected,
            (_, true) => ctx.theme.hover,
            (_, false) => ctx.theme.button,
        };
        let drawn = put(buf, x, row.y, label, style, row.right());
        hits.add(drawn, hit);
        x = x.saturating_sub(2);
    }
    if text_width(keys) + 2 < x.saturating_sub(row.x) {
        put(buf, row.x, row.y, keys, ctx.theme.muted, x);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(id: &str) -> CommitInfo {
        CommitInfo { id: id.into(), summary: String::new(), author: String::new(), time: 0 }
    }

    #[test]
    fn the_branch_row_stands_for_all_commits_together() {
        let plan = PushPlan {
            repository: "/r".into(),
            branch: "main".into(),
            remote: "origin".into(),
            remote_branch: "main".into(),
            new_branch: false,
            head: "c".into(),
            commits: vec![commit("c"), commit("b"), commit("a")],
        };
        let mut dialog = CommitsDialog::new(Commits::Push(plan));
        // The branch is selected first: newest to oldest, together.
        let all = GitRequest::CommitFiles {
            repository: "/r".into(),
            commit: "c".into(),
            since: Some("a".into()),
        };
        assert_eq!(dialog.request(), Some(all));
        dialog.answer(Path::new("/r"), "c".into(), Some("a".into()), Ok(vec![]), None);
        assert!(dialog.commit_files().is_some());
        assert_eq!(dialog.message(), None);
        // Down to the newest commit alone.
        dialog.key(KeyEvent::from(KeyCode::Down));
        let one =
            GitRequest::CommitFiles { repository: "/r".into(), commit: "c".into(), since: None };
        assert_eq!(dialog.request(), Some(one));
        // Its whole message comes along, and shows while it is selected.
        let message = Some("Subject\n\nBody".to_owned());
        dialog.answer(Path::new("/r"), "c".into(), None, Ok(vec![]), message);
        assert_eq!(dialog.message(), Some("Subject\n\nBody"));
        dialog.key(KeyEvent::from(KeyCode::Up));
        assert_eq!(dialog.message(), None);
    }

    #[test]
    fn a_history_lists_only_commits_and_enter_shows_the_diff() {
        let history = History {
            repository: "/r".into(),
            branch: Some("main".into()),
            commits: vec![commit("b"), commit("a")],
            unpushed: vec!["b".into()],
            more: false,
            direction: None,
        };
        let mut dialog = CommitsDialog::new(Commits::History(history));
        assert!(!dialog.pushes(Path::new("/r")));
        // No branch row: the newest commit first, alone.
        let newest =
            GitRequest::CommitFiles { repository: "/r".into(), commit: "b".into(), since: None };
        assert_eq!(dialog.request(), Some(newest));
        assert_eq!(dialog.key(KeyEvent::from(KeyCode::Enter)), CommitsOutcome::Diff);
        assert_eq!(dialog.key(KeyEvent::from(KeyCode::Esc)), CommitsOutcome::Close);
        dialog.key(KeyEvent::from(KeyCode::Down));
        assert_eq!(dialog.selected().map(|c| c.id.as_str()), Some("a"));
    }

    #[test]
    fn outgoing_commits_only_show_until_push_is_asked() {
        let history = History {
            repository: "/r".into(),
            branch: Some("main".into()),
            commits: vec![commit("b")],
            unpushed: vec![],
            more: false,
            direction: Some(Direction::Outgoing { upstream: Some("origin/main".into()) }),
        };
        let mut dialog = CommitsDialog::new(Commits::History(history));
        // Enter looks at the changes; only the button asks to push.
        assert!(!dialog.pushes(Path::new("/r")));
        assert_eq!(dialog.key(KeyEvent::from(KeyCode::Enter)), CommitsOutcome::Diff);
        let push = Hit::CommitsButton(CommitsButton::Push);
        assert_eq!(dialog.click(push, false), CommitsOutcome::Push);
    }
}
