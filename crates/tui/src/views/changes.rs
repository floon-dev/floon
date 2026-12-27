//! The git panel: what changed in the repositories of the active tab's
//! folders, like editors' commit panel. On top the branch, how it stands
//! against its upstream and the buttons to update and push; then the
//! groups of changed files (merge conflicts, changes, unversioned files),
//! listed plainly or in their folders, each file ticked to go into the
//! next commit; below, the commit message and the buttons to commit.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use protocol::{
    ChangeList, ChangeRow, ChangeRowKind, Changes, Check, EntryKind, FileStatus, Folds, GitAction,
    GitRequest, GitStatus, Inclusion, RowKey, change_place,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::{
    Button, ViewContext, commit_box, file_icons, files::status_style, fill_rounded, lift_text,
    list_scrollbar, put, text_width,
};
use crate::{
    hit::{GitButton, GitCount, Hit, HitMap},
    widgets::{ListScroll, TextArea},
};

/// Columns each level is indented by.
const INDENT: u16 = 2;

/// Which part of the panel has the keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    List,
    Message,
}

#[derive(Debug, Default)]
pub struct ChangesView {
    /// The changes received, of the repositories shown.
    changes: Changes,
    pub list: ChangeList,
    /// Groups and folders folded by the user.
    folds: Folds,
    /// Whether files are listed in their folders.
    by_folder: bool,
    /// Which files go into the next commit.
    pub inclusion: Inclusion,
    pub selected: Option<RowKey>,
    pub scroll: ListScroll,
    /// Whether keys go to the panel instead of the terminal.
    pub focused: bool,
    pub part: Part,
    pub message: TextArea,
    /// Why committing could not start, shown below the message.
    pub error: Option<String>,
    /// Operations running, by repository, as the engine tells.
    pub running: BTreeMap<PathBuf, GitAction>,
    /// Operations this interface asked for, until their reply: the
    /// engine's word that they run may still be on its way.
    pub asked: BTreeMap<PathBuf, GitAction>,
    /// A commit of those started together was not made: the message
    /// stays, for the files still ticked.
    pub commit_missed: bool,
    /// Where the message's cursor was drawn.
    pub cursor: Option<Position>,
}

/// What a key or click asks for, beyond moving the selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeOutcome {
    None,
    /// Open the file in the editor.
    Open(PathBuf),
    /// Show the file's changes.
    Diff(PathBuf),
    /// Commit the ticked files; then push, if asked.
    Commit {
        push: bool,
    },
    /// Give the keyboard back to the terminal.
    Leave,
}

impl ChangesView {
    /// Rebuilds the list from the repositories' `changes`; the selection
    /// stays on its row, or where it was if that is gone.
    pub fn rebuild(&mut self, changes: &Changes) {
        changes.clone_into(&mut self.changes);
        self.inclusion.prune(&self.changes);
        // What runs stays known while another tab shows: its reply ends it.
        self.refresh();
    }

    /// Lists files in their folders, or plainly.
    pub fn set_by_folder(&mut self, by_folder: bool) {
        if self.by_folder != by_folder {
            self.by_folder = by_folder;
            self.refresh();
        }
    }

    #[must_use]
    pub fn by_folder(&self) -> bool {
        self.by_folder
    }

    fn refresh(&mut self) {
        let before = self.selected_index();
        let folds = &self.folds;
        self.list = ChangeList::build(
            &self.changes,
            |key| folds.contains(key),
            &self.inclusion,
            self.by_folder,
        );
        if self.selected_index().is_none() {
            self.selected = None;
            if let Some(before) = before {
                self.select(before.min(self.list.rows.len().saturating_sub(1)));
            }
        }
    }

    fn selected_index(&self) -> Option<usize> {
        self.selected.as_ref().and_then(|key| self.list.position(key))
    }

    /// The selected row.
    #[must_use]
    pub fn current(&self) -> Option<&ChangeRow> {
        self.selected_index().and_then(|index| self.list.rows.get(index))
    }

    /// The repository the buttons act on: the selected row's, or the
    /// first.
    #[must_use]
    pub fn repository(&self) -> Option<&Path> {
        self.current()
            .map(|row| row.repository.as_path())
            .or_else(|| self.list.repositories.first().map(|(path, _)| path.as_path()))
    }

    /// What git says of `repository`.
    #[must_use]
    pub fn status(&self, repository: &Path) -> Option<&GitStatus> {
        self.changes.get(repository).map(AsRef::as_ref)
    }

    /// The commits to update with and to push, `(behind, ahead)`, over
    /// all repositories shown.
    #[must_use]
    pub fn commits_to_sync(&self) -> (usize, usize) {
        self.list
            .repositories
            .iter()
            .filter_map(|(path, _)| self.status(path))
            .map(GitStatus::commits_to_sync)
            .fold((0, 0), |(behind, ahead), (b, a)| (behind + b, ahead + a))
    }

    /// Whether any git operation runs, for the spinner.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        !self.running.is_empty() || !self.asked.is_empty()
    }

    /// The git operation that runs in `repository`, if one.
    #[must_use]
    pub fn busy(&self, repository: &Path) -> Option<GitAction> {
        self.asked.get(repository).or_else(|| self.running.get(repository)).copied()
    }

    /// Whether an operation `action` runs in any repository.
    #[must_use]
    pub fn runs(&self, action: GitAction) -> bool {
        self.asked.values().chain(self.running.values()).any(|running| *running == action)
    }

    pub fn select(&mut self, index: usize) {
        if let Some(row) = self.list.rows.get(index) {
            self.selected = Some(row.key());
            self.scroll.reveal();
        }
    }

    fn step(&mut self, delta: isize) {
        let last = self.list.rows.len().saturating_sub(1);
        let target = match self.selected_index() {
            Some(index) => index.saturating_add_signed(delta).min(last),
            None if delta > 0 => 0,
            None => last,
        };
        self.select(target);
    }

    /// Folds or unfolds a group or folder.
    fn fold(&mut self, key: RowKey, expanded: bool) {
        self.folds.set(key, expanded);
        self.refresh();
    }

    /// Whether any group or folder is unfolded.
    #[must_use]
    pub fn any_expanded(&self) -> bool {
        self.list.any_expanded()
    }

    /// Unfolds or folds every group and folder.
    pub fn set_all_expanded(&mut self, expanded: bool) {
        let all = ChangeList::build(&self.changes, |_| false, &self.inclusion, self.by_folder);
        self.folds.set_all(&all, expanded);
        self.refresh();
    }

    /// Ticks or unticks the row at `index` for the next commit: a file,
    /// or every file of a group.
    pub fn toggle(&mut self, index: usize) {
        let Some(row) = self.list.rows.get(index).cloned() else { return };
        match row.kind {
            ChangeRowKind::File { path, included, .. } => {
                self.inclusion.set(&path, !included);
            }
            ChangeRowKind::Group { group, check, .. } if check != Check::Disabled => {
                let tick = check != Check::All;
                for (path, _) in ChangeList::group_files(&self.changes, &row.repository, group) {
                    self.inclusion.set(&path, tick);
                }
            }
            ChangeRowKind::Folder { group, path: folder, check, .. }
                if check != Check::Disabled =>
            {
                let tick = check != Check::All;
                let files = ChangeList::group_files(&self.changes, &row.repository, group);
                for (path, _) in files.into_iter().filter(|(path, _)| path.starts_with(&folder)) {
                    self.inclusion.set(&path, tick);
                }
            }
            _ => return,
        }
        self.error = None;
        self.refresh();
    }

    /// The commits to make of the ticked files, one per repository, with
    /// the message typed; or why there is none.
    pub fn commits(&self) -> Result<Vec<GitRequest>, String> {
        let files = self.inclusion.files(&self.changes);
        if files.is_empty() {
            return Err("Tick the files to commit".into());
        }
        if self.message.is_empty() {
            return Err("Enter a commit message".into());
        }
        if files.keys().any(|repository| self.busy(repository).is_some()) {
            return Err("Wait for git to finish".into());
        }
        let message = self.message.value().trim().to_owned();
        Ok(files
            .into_iter()
            .map(|(repository, files)| GitRequest::Commit {
                repository,
                files,
                message: message.clone(),
            })
            .collect())
    }

    /// How many files are ticked.
    #[must_use]
    pub fn ticked(&self) -> usize {
        self.inclusion.files(&self.changes).values().map(Vec::len).sum()
    }

    /// Every changed file, as the list orders them with all groups open:
    /// what the diff viewer steps through.
    #[must_use]
    pub fn files(&self) -> Vec<(PathBuf, PathBuf, FileStatus)> {
        let list = ChangeList::build(&self.changes, |_| false, &self.inclusion, self.by_folder);
        list.rows
            .into_iter()
            .filter_map(|row| match row.kind {
                ChangeRowKind::File { path, status, .. } => Some((row.repository, path, status)),
                _ => None,
            })
            .collect()
    }

    /// What opening `row` does: a file shows its changes; a group or
    /// folder folds or unfolds.
    fn activate(&mut self, row: &ChangeRow) -> ChangeOutcome {
        match (&row.kind, row.expanded()) {
            (ChangeRowKind::File { path, .. }, _) => ChangeOutcome::Diff(path.clone()),
            (_, Some(expanded)) => {
                self.fold(row.key(), !expanded);
                ChangeOutcome::None
            }
            _ => ChangeOutcome::None,
        }
    }

    /// A click on the row at `index`: it takes the keyboard and the
    /// selection; a group folds or unfolds, a double click shows a file's
    /// changes.
    pub fn click(&mut self, index: usize, double: bool) -> ChangeOutcome {
        self.focused = true;
        self.part = Part::List;
        let Some(row) = self.list.rows.get(index).cloned() else { return ChangeOutcome::None };
        self.select(index);
        match row.kind {
            ChangeRowKind::Group { .. } | ChangeRowKind::Folder { .. } => self.activate(&row),
            ChangeRowKind::File { .. } if double => self.activate(&row),
            _ => ChangeOutcome::None,
        }
    }

    /// What a key does while the panel has the keyboard; `None` where the
    /// panel does not take it.
    pub fn key(&mut self, key: KeyEvent) -> Option<ChangeOutcome> {
        if self.part == Part::Message {
            return Some(self.message_key(key));
        }
        let plain = key.modifiers.difference(KeyModifiers::SHIFT).is_empty();
        let ctrl_d = key.code == KeyCode::Char('d') && key.modifiers == KeyModifiers::CONTROL;
        if !plain && !ctrl_d {
            return None;
        }
        let page = self.scroll.page().cast_signed();
        let current = self.current().cloned();
        match (key.code, &current) {
            (KeyCode::Esc, _) => return Some(ChangeOutcome::Leave),
            (KeyCode::Tab, _) => {
                self.part = Part::Message;
                return Some(ChangeOutcome::None);
            }
            (KeyCode::Up, _) => self.step(-1),
            // Without a selection, the other keys start at the top.
            (KeyCode::Down, _)
            | (
                KeyCode::PageUp
                | KeyCode::PageDown
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::Enter
                | KeyCode::Left
                | KeyCode::Right
                | KeyCode::Char(' ')
                | KeyCode::F(4),
                None,
            ) => self.step(1),
            (KeyCode::PageUp, _) => self.step(-page),
            (KeyCode::PageDown, _) => self.step(page),
            (KeyCode::Home, _) => self.step(isize::MIN / 2),
            (KeyCode::End, _) => self.step(isize::MAX / 2),
            (KeyCode::Char(' '), Some(_)) => {
                if let Some(index) = self.selected_index() {
                    self.toggle(index);
                }
            }
            (KeyCode::Char('d'), Some(row)) if ctrl_d => {
                return Some(
                    row.file()
                        .map_or(ChangeOutcome::None, |file| ChangeOutcome::Diff(file.to_owned())),
                );
            }
            (KeyCode::F(4), Some(row)) => {
                return Some(match &row.kind {
                    ChangeRowKind::File { path, status, .. } if *status != FileStatus::Deleted => {
                        ChangeOutcome::Open(path.clone())
                    }
                    _ => ChangeOutcome::None,
                });
            }
            (KeyCode::Enter, Some(row)) => return Some(self.activate(row)),
            (KeyCode::Left | KeyCode::Right, Some(row)) => {
                let unfold = key.code == KeyCode::Right;
                match (row.expanded(), &row.kind) {
                    (Some(expanded), _) if expanded != unfold => self.fold(row.key(), unfold),
                    // Left from a file or folded folder goes up to where it is.
                    (_, ChangeRowKind::File { .. } | ChangeRowKind::Folder { .. }) if !unfold => {
                        self.select_parent();
                    }
                    _ => {}
                }
            }
            _ => return None,
        }
        Some(ChangeOutcome::None)
    }

    /// Selects the group or folder the selected row is in.
    fn select_parent(&mut self) {
        let Some(index) = self.selected_index() else { return };
        let level = self.list.rows[index].level();
        let parent = self.list.rows[..index].iter().rposition(|row| row.level() < level);
        if let Some(parent) = parent {
            self.select(parent);
        }
    }

    /// Keys while the commit message has them: they edit it; Alt+Enter
    /// (or Ctrl+Enter, where the terminal tells it) commits, Tab and Esc
    /// go back to the list.
    fn message_key(&mut self, key: KeyEvent) -> ChangeOutcome {
        let send = key.code == KeyCode::Enter
            && key.modifiers.intersects(KeyModifiers::ALT | KeyModifiers::CONTROL);
        if send {
            return ChangeOutcome::Commit { push: false };
        }
        match key.code {
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Esc => self.part = Part::List,
            _ => {
                if self.message.handle_key(key) {
                    self.error = None;
                }
            }
        }
        ChangeOutcome::None
    }

    /// Where the text cursor shows: in the message, while it has the keys.
    #[must_use]
    pub fn text_cursor(&self) -> Option<Position> {
        self.cursor.filter(|_| self.focused && self.part == Part::Message)
    }
}

/// Draws the summary at the top of `area`, the changes below it with their
/// scrollbar in `track` while they do not fit, and the commit box at the
/// bottom.
pub fn render(
    view: &mut ChangesView,
    area: Rect,
    track: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    view.cursor = None;
    if area.height < 2 {
        return;
    }
    render_summary(view, Rect { height: 1, ..area }, buf, ctx, hits);
    let mut list = Rect { y: area.y + 1, height: area.height - 1, ..area };
    let mut track = Rect { y: track.y + 1, height: track.height.saturating_sub(1), ..track };
    // The commit box, below the list, while there is something to commit
    // and room for both.
    if view.list.files > 0 && list.height >= commit_box::MIN_HEIGHT + 3 {
        let height = commit_box::height(view, list);
        list.height -= height;
        track.height = track.height.saturating_sub(height);
        let bottom = Rect { y: list.bottom(), height, ..list };
        commit_box::render(view, bottom, buf, ctx, hits);
    }
    render_list(view, list, track, buf, ctx, hits);
}

fn render_list(
    view: &mut ChangesView,
    area: Rect,
    track: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let total = view.list.rows.len();
    let selected = view.selected_index();
    let first = view.scroll.layout(area.height, track, total, selected);
    hits.add(area, Hit::ChangesArea);
    if view.list.repositories.is_empty() {
        put(buf, area.x + 1, area.y + 1, "No git repository here", ctx.theme.muted, area.right());
        return;
    }
    if total == 0 {
        put(buf, area.x + 1, area.y + 1, "No changes", ctx.theme.muted, area.right());
        return;
    }
    let several = view.list.repositories.len() > 1;
    let outside = ctx.theme.bar_color();
    let lit = view.focused && view.part == Part::List;
    for (y, (index, row)) in
        (area.y..area.bottom()).zip(view.list.rows.iter().enumerate().skip(first))
    {
        let line = Rect::new(area.x, y, area.width, 1);
        let hit = Hit::ChangeRow(index);
        if selected == Some(index) {
            let fill = if lit { ctx.theme.highlight } else { ctx.theme.highlight_dim };
            fill_rounded(buf, line, fill, outside);
        } else if ctx.hovered(hit) {
            fill_rounded(buf, line, ctx.theme.hover, outside);
        }
        hits.add(line, hit);
        draw_row(view, row, several, index, line, buf, ctx, hits);
        if lit && selected == Some(index) {
            lift_text(buf, line, ctx.theme.highlight);
        }
    }
    list_scrollbar(&view.scroll, total, Hit::ToolScrollbar(model::Tool::Git), buf, ctx, hits);
}

/// The branch and how it stands, or how many repositories; the buttons to
/// update and push, or what runs.
fn render_summary(
    view: &ChangesView,
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some(repository) = view.repository().map(Path::to_owned) else { return };
    let mut right = row.right().saturating_sub(1);
    // Buttons, or what runs.
    if let Some(action) = view.busy(&repository) {
        let text = format!("{} {}…", ctx.spinner, action.doing());
        let x = right.saturating_sub(text_width(&text));
        put(buf, x, row.y, &text, ctx.theme.muted, right);
        right = x.saturating_sub(1);
    } else {
        let wide = row.width >= 34;
        let buttons = [
            (GitButton::Push, if wide { "↑ Push" } else { "↑" }),
            (GitButton::Update, if wide { "↓ Update" } else { "↓" }),
        ];
        for (button, label) in buttons {
            let button = Button::new(label, Hit::GitButton(button), ctx);
            let x = (right + 1).saturating_sub(button.width());
            if x < row.x + 8 {
                break;
            }
            button.draw(buf, x, row.y, ctx, hits);
            right = x;
        }
        right = right.saturating_sub(1);
    }
    let x = row.x + 1;
    match view.list.repositories.as_slice() {
        [] => {}
        [_] => {
            draw_branch(view, 0, x, row.y, right, buf, ctx, hits);
        }
        several => {
            let text = format!("{} repositories", several.len());
            put(buf, x, row.y, &text, ctx.theme.muted, right);
        }
    }
}

/// The branch of the repository at `index` with its counts of commits to
/// pull (↓) and to push (↑).
#[expect(clippy::too_many_arguments, reason = "where and what to draw")]
fn draw_branch(
    view: &ChangesView,
    index: usize,
    x: u16,
    y: u16,
    right: u16,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let status = view.list.repositories.get(index).and_then(|(path, _)| view.status(path));
    let icon = put(buf, x, y, ctx.theme.icons.branch, ctx.theme.muted, right);
    let name = status.and_then(|status| status.branch.as_deref()).unwrap_or("no branch");
    let hit = Hit::Branch(index);
    let style = if ctx.hovered(hit) { Style::new().fg(ctx.theme.accent) } else { Style::new() };
    let mut drawn = put(buf, icon.right() + 1, y, name, style.add_modifier(Modifier::BOLD), right);
    hits.add(Rect { x: icon.x, width: drawn.right().saturating_sub(icon.x), ..drawn }, hit);
    let Some(status) = status else { return };
    let counts = if let Some(unpublished) = &status.unpublished {
        let text = format!("↑{}", unpublished.commits);
        vec![(GitCount::Ahead, text, Style::new().fg(ctx.theme.busy))]
    } else if let Some(upstream) = &status.upstream
        && upstream.gone
    {
        vec![(GitCount::Gone, "gone".to_owned(), ctx.theme.muted)]
    } else if let Some(upstream) = &status.upstream {
        let mut counts = Vec::new();
        if upstream.behind > 0 {
            let text = format!("↓{}", upstream.behind);
            counts.push((GitCount::Behind, text, Style::new().fg(ctx.theme.accent)));
        }
        if upstream.ahead > 0 {
            let text = format!("↑{}", upstream.ahead);
            counts.push((GitCount::Ahead, text, Style::new().fg(ctx.theme.busy)));
        }
        counts
    } else {
        Vec::new()
    };
    for (count, text, style) in counts {
        let hit = Hit::GitCount(count, index);
        drawn = put(buf, drawn.right() + 1, y, &text, style.add_modifier(Modifier::BOLD), right);
        hits.add(drawn, hit);
    }
    if let Some(head) = &status.head {
        ctx.commit_marks(head, true, drawn.right() + 1, y, right, buf, hits);
    }
}

#[expect(clippy::too_many_arguments, reason = "the parts of a row")]
fn draw_row(
    view: &ChangesView,
    row: &ChangeRow,
    several: bool,
    index: usize,
    line: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let right = line.right().saturating_sub(1);
    let indent = if several { INDENT } else { 0 };
    let x = line.x + 1;
    match &row.kind {
        ChangeRowKind::Repository { .. } => {
            let name = folder_name(&row.repository);
            let bold = Style::new().add_modifier(Modifier::BOLD);
            let drawn = put(buf, x, line.y, &name, bold, right);
            let index = view.list.repositories.iter().position(|(path, _)| *path == row.repository);
            if let Some(index) = index {
                draw_branch(view, index, drawn.right() + 1, line.y, right, buf, ctx, hits);
            }
        }
        ChangeRowKind::Group { group, files, expanded, check } => {
            let x = x + indent;
            let arrow =
                if *expanded { ctx.theme.icons.expanded } else { ctx.theme.icons.collapsed };
            put(buf, x, line.y, arrow, ctx.theme.muted, right);
            let x = draw_check(*check, x + INDENT, line, index, buf, ctx, hits);
            let bold = Style::new().add_modifier(Modifier::BOLD);
            let name = put(buf, x, line.y, group.name(), bold, right);
            put(buf, name.right() + 1, line.y, &count_files(*files), ctx.theme.muted, right);
        }
        ChangeRowKind::Folder { name, files, expanded, check, depth, .. } => {
            // Where a file beside it has its box, the arrow, then the box.
            let x = (x + indent).saturating_add(levels(1 + depth));
            let arrow =
                if *expanded { ctx.theme.icons.expanded } else { ctx.theme.icons.collapsed };
            put(buf, x, line.y, arrow, ctx.theme.muted, right);
            let x = draw_check(*check, x + INDENT, line, index, buf, ctx, hits);
            let x = file_icons::draw(name, EntryKind::Folder, x, line.y, right, buf, ctx);
            let drawn = put(buf, x, line.y, name, Style::new(), right);
            put(buf, drawn.right() + 1, line.y, &count_files(*files), ctx.theme.muted, right);
        }
        ChangeRowKind::File { path, status, included, depth } => {
            let check = match (status, included) {
                (FileStatus::Conflicted, _) => Check::Disabled,
                (_, true) => Check::All,
                (_, false) => Check::None,
            };
            // A level in from the group or folder: the box under its name.
            let x = (x + indent).saturating_add(levels(2 + depth));
            let x = draw_check(check, x, line, index, buf, ctx, hits);
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let x = file_icons::draw(&name, EntryKind::File, x, line.y, right, buf, ctx);
            let drawn = put(buf, x, line.y, &name, status_style(*status, ctx), right);
            // In folders, where it is shows already.
            if !view.by_folder {
                let place = change_place(&row.repository, path);
                put(buf, drawn.right() + 2, line.y, &place, ctx.theme.muted, right);
            }
        }
    }
}

/// The box ticking a row for the commit, a click target; returns where the
/// row's text goes on. Rows that cannot be committed keep its place blank.
fn draw_check(
    check: Check,
    x: u16,
    line: Rect,
    index: usize,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> u16 {
    let right = line.right().saturating_sub(1);
    let hit = Hit::ChangeCheck(index);
    let (glyph, style) = match check {
        Check::Disabled => return x + 2,
        Check::All => ("☑", Style::new().fg(ctx.theme.accent)),
        Check::Some => ("▣", Style::new().fg(ctx.theme.accent)),
        Check::None if ctx.hovered(hit) => ("☐", Style::new().fg(ctx.theme.accent)),
        Check::None => ("☐", ctx.theme.muted),
    };
    let drawn = put(buf, x, line.y, glyph, style, right);
    hits.add(Rect { width: 2, ..drawn }, hit);
    x + 2
}

fn count_files(files: usize) -> String {
    if files == 1 { "1 file".to_owned() } else { format!("{files} files") }
}

/// The columns `count` levels are indented by.
fn levels(count: usize) -> u16 {
    u16::try_from(count).unwrap_or(u16::MAX).saturating_mul(INDENT)
}

fn folder_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use protocol::ChangeGroup;

    use super::*;
    use std::collections::HashMap;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn view() -> ChangesView {
        let files = HashMap::from([
            (PathBuf::from("/r/a.rs"), FileStatus::Modified),
            (PathBuf::from("/r/gone.rs"), FileStatus::Deleted),
            (PathBuf::from("/r/new.rs"), FileStatus::Untracked),
        ]);
        let status =
            Arc::new(GitStatus { files, branch: Some("main".into()), ..GitStatus::default() });
        let mut view = ChangesView::default();
        view.rebuild(&Changes::from([(PathBuf::from("/r"), status)]));
        view
    }

    #[test]
    fn keys_move_fold_and_show_changes() {
        let mut view = view();
        // Changes, a.rs, gone.rs, Unversioned files, new.rs
        assert_eq!(view.list.rows.len(), 5);
        view.key(key(KeyCode::Down));
        view.key(key(KeyCode::Down));
        assert_eq!(view.key(key(KeyCode::Enter)), Some(ChangeOutcome::Diff("/r/a.rs".into())));
        assert_eq!(view.key(key(KeyCode::F(4))), Some(ChangeOutcome::Open("/r/a.rs".into())));
        // A deleted file has nothing to open, but changes to show.
        view.key(key(KeyCode::Down));
        assert_eq!(view.key(key(KeyCode::F(4))), Some(ChangeOutcome::None));
        assert_eq!(view.key(key(KeyCode::Enter)), Some(ChangeOutcome::Diff("/r/gone.rs".into())));
        // Left goes up to the group, then folds it.
        view.key(key(KeyCode::Left));
        assert_eq!(
            view.current().map(ChangeRow::key),
            Some(RowKey::Group("/r".into(), ChangeGroup::Changes))
        );
        view.key(key(KeyCode::Left));
        assert_eq!(view.list.rows.len(), 3);
        assert_eq!(view.key(key(KeyCode::Esc)), Some(ChangeOutcome::Leave));
        assert_eq!(view.key(key(KeyCode::Char('x'))), None);
    }

    #[test]
    fn space_ticks_files_and_groups_for_the_commit() {
        let mut view = view();
        assert_eq!(view.ticked(), 2);
        view.select(0);
        view.key(key(KeyCode::Char(' ')));
        assert_eq!(view.ticked(), 0);
        view.select(4);
        view.key(key(KeyCode::Char(' ')));
        assert_eq!(view.ticked(), 1);
        assert_eq!(view.commits(), Err("Enter a commit message".into()));
        view.key(key(KeyCode::Tab));
        for c in "Add it".chars() {
            view.key(key(KeyCode::Char(c)));
        }
        let alt_enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT);
        assert_eq!(view.key(alt_enter), Some(ChangeOutcome::Commit { push: false }));
        assert_eq!(
            view.commits(),
            Ok(vec![GitRequest::Commit {
                repository: "/r".into(),
                files: vec!["/r/new.rs".into()],
                message: "Add it".into(),
            }])
        );
    }

    #[test]
    fn all_groups_fold_and_unfold_at_once() {
        let mut view = view();
        assert!(view.any_expanded());
        view.set_all_expanded(false);
        assert!(!view.any_expanded());
        assert_eq!(view.list.rows.len(), 2);
        view.set_all_expanded(true);
        assert_eq!(view.list.rows.len(), 5);
    }

    #[test]
    fn by_folder_a_folder_ticks_folds_and_is_where_left_goes() {
        let files = HashMap::from([
            (PathBuf::from("/r/src/a.rs"), FileStatus::Modified),
            (PathBuf::from("/r/src/b.rs"), FileStatus::Modified),
            (PathBuf::from("/r/top.rs"), FileStatus::Modified),
        ]);
        let status = Arc::new(GitStatus { files, ..GitStatus::default() });
        let mut view = ChangesView::default();
        view.rebuild(&Changes::from([(PathBuf::from("/r"), status)]));
        view.set_by_folder(true);
        // Changes, src, a.rs, b.rs, top.rs
        assert_eq!(view.list.rows.len(), 5);
        view.select(1);
        view.key(key(KeyCode::Char(' ')));
        assert_eq!(view.ticked(), 1);
        // Left from a file goes up to its folder, then folds it.
        view.select(3);
        view.key(key(KeyCode::Left));
        assert_eq!(view.selected_index(), Some(1));
        view.key(key(KeyCode::Left));
        assert_eq!(view.list.rows.len(), 3);
        // The diff steps through every file, in the order shown.
        let order: Vec<PathBuf> = view.files().into_iter().map(|(_, path, _)| path).collect();
        assert_eq!(order, [PathBuf::from("/r/src/a.rs"), "/r/src/b.rs".into(), "/r/top.rs".into()]);
        // Collapsing all folds the folders too.
        view.set_all_expanded(false);
        view.set_all_expanded(true);
        assert_eq!(view.list.rows.len(), 5);
        view.set_all_expanded(false);
        view.select(0);
        view.key(key(KeyCode::Right));
        assert_eq!(view.list.rows.len(), 3);
    }

    #[test]
    fn a_selection_whose_file_is_gone_stays_where_it_was() {
        let mut view = view();
        view.select(2);
        let files = HashMap::from([(PathBuf::from("/r/a.rs"), FileStatus::Modified)]);
        let status = Arc::new(GitStatus { files, ..GitStatus::default() });
        view.rebuild(&Changes::from([(PathBuf::from("/r"), status)]));
        assert_eq!(view.current().and_then(ChangeRow::file), Some(Path::new("/r/a.rs")));
    }
}
