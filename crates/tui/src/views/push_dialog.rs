//! The push dialog, like editors': where the branch goes, the commits it
//! sends, and the files each changed, whose changes open in the diff
//! viewer. Enter pushes, Esc cancels.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use protocol::{CommitInfo, DiffSource, FileStatus, GitRequest, PushPlan, change_place, count};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Rect},
    style::{Modifier, Style},
};

use super::{
    Row, ViewContext, ago, centered, files::status_style, fill_rounded, floating_card, put,
    text_width,
};
use crate::{
    hit::{Hit, HitMap, PushButton},
    widgets::ListScroll,
};

/// Which list has the arrow keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Commits,
    Files,
}

/// The files of a commit: received, or why they are not.
type CommitFiles = Result<Vec<(PathBuf, FileStatus)>, String>;

#[derive(Debug)]
pub struct PushDialog {
    pub plan: PushPlan,
    /// The commit selected, and the file selected in it.
    commit: usize,
    file: usize,
    focus: Focus,
    /// The files of each commit received, by commit.
    files: HashMap<String, CommitFiles>,
    /// Commits whose files were asked for.
    asked: HashSet<String>,
    commits_scroll: ListScroll,
    files_scroll: ListScroll,
}

/// What a key or click in the dialog asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushOutcome {
    None,
    Push,
    Cancel,
    /// Show the changes of the selected commit.
    Diff,
}

/// Changes to show in the diff viewer: a title, the files, the one first.
pub type DiffFiles = (String, Vec<(DiffSource, FileStatus)>, usize);

impl PushDialog {
    #[must_use]
    pub fn new(plan: PushPlan) -> Self {
        Self {
            plan,
            commit: 0,
            file: 0,
            focus: Focus::Commits,
            files: HashMap::new(),
            asked: HashSet::new(),
            commits_scroll: ListScroll::default(),
            files_scroll: ListScroll::default(),
        }
    }

    fn selected(&self) -> Option<&CommitInfo> {
        self.plan.commits.get(self.commit)
    }

    /// The files of the selected commit, once received.
    fn commit_files(&self) -> Option<&CommitFiles> {
        self.selected().and_then(|commit| self.files.get(&commit.id))
    }

    /// The request for the files of the selected commit, the first time
    /// they are needed.
    pub fn request(&mut self) -> Option<GitRequest> {
        let commit = self.selected()?.id.clone();
        if !self.asked.insert(commit.clone()) {
            return None;
        }
        Some(GitRequest::CommitFiles { repository: self.plan.repository.clone(), commit })
    }

    /// Takes the files of `commit`.
    pub fn answer(&mut self, repository: &Path, commit: String, files: CommitFiles) {
        if repository == self.plan.repository {
            self.files.insert(commit, files);
        }
    }

    /// The changes of the selected commit, from its selected file.
    #[must_use]
    pub fn diff_files(&self) -> Option<DiffFiles> {
        let commit = self.selected()?;
        let Some(Ok(files)) = self.commit_files() else { return None };
        if files.is_empty() {
            return None;
        }
        let sources = files
            .iter()
            .map(|(path, status)| {
                let source = DiffSource::Commit {
                    repository: self.plan.repository.clone(),
                    commit: commit.id.clone(),
                    path: path.clone(),
                };
                (source, *status)
            })
            .collect();
        let title = format!("{} {}", commit.short_id(), commit.summary);
        Some((title, sources, self.file.min(files.len() - 1)))
    }

    fn select_commit(&mut self, index: usize) {
        if index < self.plan.commits.len() && index != self.commit {
            self.commit = index;
            self.file = 0;
            self.files_scroll.reset();
        }
        self.commits_scroll.reveal();
    }

    fn file_count(&self) -> usize {
        match self.commit_files() {
            Some(Ok(files)) => files.len(),
            _ => 0,
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> PushOutcome {
        if key.code == KeyCode::Char('d') && key.modifiers == KeyModifiers::CONTROL {
            return PushOutcome::Diff;
        }
        let step = match key.code {
            KeyCode::Up => -1,
            KeyCode::Down => 1,
            KeyCode::PageUp => -10,
            KeyCode::PageDown => 10,
            KeyCode::Enter => return PushOutcome::Push,
            KeyCode::Esc => return PushOutcome::Cancel,
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Left | KeyCode::Right => {
                self.focus = match (self.focus, key.code) {
                    (_, KeyCode::Left) => Focus::Commits,
                    (_, KeyCode::Right) | (Focus::Commits, _) => Focus::Files,
                    (Focus::Files, _) => Focus::Commits,
                };
                if self.file_count() == 0 {
                    self.focus = Focus::Commits;
                }
                return PushOutcome::None;
            }
            _ => return PushOutcome::None,
        };
        match self.focus {
            Focus::Commits => {
                let last = self.plan.commits.len().saturating_sub(1);
                self.select_commit(self.commit.saturating_add_signed(step).min(last));
            }
            Focus::Files => {
                let last = self.file_count().saturating_sub(1);
                self.file = self.file.saturating_add_signed(step).min(last);
                self.files_scroll.reveal();
            }
        }
        PushOutcome::None
    }

    /// A click on an element of the dialog.
    pub fn click(&mut self, hit: Hit, double: bool) -> PushOutcome {
        match hit {
            Hit::PushCommit(index) => {
                self.focus = Focus::Commits;
                self.select_commit(index);
                PushOutcome::None
            }
            Hit::PushFile(index) => {
                self.focus = Focus::Files;
                self.file = index;
                if double { PushOutcome::Diff } else { PushOutcome::None }
            }
            Hit::PushButton(PushButton::Push) => PushOutcome::Push,
            Hit::PushButton(PushButton::Cancel) => PushOutcome::Cancel,
            Hit::PushButton(PushButton::Diff) => PushOutcome::Diff,
            _ => PushOutcome::None,
        }
    }

    /// Scrolls the list under the pointer at `row`.
    pub fn scroll(&mut self, row: u16, delta: isize) {
        let files = self.files_scroll.track;
        if files.height > 0 && (files.y..files.bottom()).contains(&row) {
            self.files_scroll.by(delta);
        } else {
            self.commits_scroll.by(delta);
        }
    }

    #[must_use]
    pub fn area(screen: Rect) -> Rect {
        let width = screen.width.saturating_sub(4).min(104);
        let height = screen.height.saturating_sub(2).min(26);
        centered(screen, width, height)
    }
}

pub fn render(
    dialog: &mut PushDialog,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    hits.add(screen, Hit::Backdrop);
    let area = PushDialog::area(screen);
    let repository = dialog.plan.repository.file_name().unwrap_or_default().to_string_lossy();
    let title = format!("Push commits to {repository}");
    let inner = area.inner(Margin::new(3, 1));
    let bold = Style::new().add_modifier(Modifier::BOLD);
    floating_card(buf, area, (&title, inner.x, bold), ctx.theme.border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    if inner.height < 6 || inner.width < 20 {
        return;
    }
    render_target(&dialog.plan, inner, buf, ctx);

    // The commits, and the files of the one selected: side by side where
    // there is room, else one above the other.
    let lists = Rect { y: inner.y + 2, height: inner.height - 4, ..inner };
    let (commits, files) = if lists.width >= 72 {
        let left = lists.width * 11 / 20;
        (
            Rect { width: left, ..lists },
            Rect { x: lists.x + left + 2, width: lists.width - left - 2, ..lists },
        )
    } else {
        let top = lists.height / 2;
        (
            Rect { height: top, ..lists },
            Rect { y: lists.y + top + 1, height: lists.height - top - 1, ..lists },
        )
    };
    render_commits(dialog, commits, buf, ctx, hits);
    render_files(dialog, files, buf, ctx, hits);
    render_footer(dialog, Rect { y: inner.bottom() - 1, height: 1, ..inner }, buf, ctx, hits);
}

/// "main → origin : main", where the branch goes.
fn render_target(plan: &PushPlan, inner: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let right = inner.right();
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
    let drawn = put(buf, area.x, area.y, text, ctx.theme.heading, area.right());
    put(buf, drawn.right() + 1, area.y, detail, ctx.theme.muted, area.right());
}

fn render_commits(
    dialog: &mut PushDialog,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let commits = &dialog.plan.commits;
    heading("COMMITS", &commits.len().to_string(), area, buf, ctx);
    let rows = Rect { y: area.y + 1, height: area.height.saturating_sub(1), ..area };
    if commits.is_empty() {
        let text = "None new: the branch is made on the remote";
        put(buf, rows.x, rows.y, text, ctx.theme.muted, rows.right());
        return;
    }
    let track = Rect { x: rows.right(), width: 0, ..rows };
    let first =
        dialog.commits_scroll.layout(rows.height, track, commits.len(), Some(dialog.commit));
    let lit = dialog.focus == Focus::Commits;
    for (y, (index, commit)) in (rows.y..rows.bottom()).zip(commits.iter().enumerate().skip(first))
    {
        let line = Rect::new(rows.x, y, rows.width, 1);
        let hit = Hit::PushCommit(index);
        highlight(line, index == dialog.commit, lit, hit, buf, ctx);
        hits.add(line, hit);
        let mut row = Row::new(line, line.x + 9, line.right().saturating_sub(1));
        let when = ago(ctx.now, u64::try_from(commit.time).unwrap_or(0));
        row.detail(buf, &when, ctx.theme.muted);
        row.detail_shortened(buf, &commit.author, ctx.theme.muted, 16);
        put(buf, line.x + 1, y, commit.short_id(), ctx.theme.muted, line.right());
        row.label(buf, &commit.summary, Style::new());
    }
}

fn render_files(
    dialog: &mut PushDialog,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let detail = match dialog.commit_files() {
        Some(Ok(files)) => count(files.len(), "file"),
        _ => String::new(),
    };
    heading("FILES", &detail, area, buf, ctx);
    let rows = Rect { y: area.y + 1, height: area.height.saturating_sub(1), ..area };
    dialog.files_scroll.track = rows;
    let files = match dialog.commit_files() {
        None if dialog.plan.commits.is_empty() => return,
        None => {
            put(buf, rows.x, rows.y, "Loading…", ctx.theme.muted, rows.right());
            return;
        }
        Some(Err(err)) => {
            put(buf, rows.x, rows.y, err, Style::new().fg(ctx.theme.danger), rows.right());
            return;
        }
        Some(Ok(files)) => files.clone(),
    };
    let track = rows;
    let first = dialog.files_scroll.layout(rows.height, track, files.len(), Some(dialog.file));
    let lit = dialog.focus == Focus::Files;
    for (y, (index, (path, status))) in
        (rows.y..rows.bottom()).zip(files.iter().enumerate().skip(first))
    {
        let line = Rect::new(rows.x, y, rows.width, 1);
        let hit = Hit::PushFile(index);
        highlight(line, index == dialog.file, lit, hit, buf, ctx);
        hits.add(line, hit);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let drawn = put(buf, line.x + 1, y, &name, status_style(*status, ctx), line.right());
        let place = change_place(&dialog.plan.repository, path);
        put(buf, drawn.right() + 2, y, &place, ctx.theme.muted, line.right().saturating_sub(1));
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
        let fill = if lit { ctx.theme.active } else { ctx.theme.group };
        fill_rounded(buf, line, fill, outside);
    } else if ctx.hovered(hit) {
        fill_rounded(buf, line, ctx.theme.hover, outside);
    }
}

/// Keys on the left, buttons on the right: [Show diff] [Cancel] [Push].
fn render_footer(
    dialog: &PushDialog,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let can_diff = dialog.diff_files().is_some();
    let mut buttons = vec![(PushButton::Push, " Push "), (PushButton::Cancel, " Cancel ")];
    if can_diff {
        buttons.push((PushButton::Diff, " Show diff "));
    }
    let mut x = row.right();
    for (button, label) in buttons {
        let hit = Hit::PushButton(button);
        x = x.saturating_sub(text_width(label));
        let style = match (button, ctx.hovered(hit)) {
            (PushButton::Push, true) => Style::new().bg(ctx.theme.accent).fg(ctx.theme.ink()),
            (PushButton::Push, false) => ctx.theme.selected,
            (_, true) => ctx.theme.hover,
            (_, false) => ctx.theme.button,
        };
        let drawn = put(buf, x, row.y, label, style, row.right());
        hits.add(drawn, hit);
        x = x.saturating_sub(2);
    }
    let keys = "Enter push · Tab files · Ctrl+D diff · Esc cancel";
    if text_width(keys) + 2 < x.saturating_sub(row.x) {
        put(buf, row.x, row.y, keys, ctx.theme.muted, x);
    }
}
