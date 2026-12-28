//! The folders a picker offers for a project: those the service found for
//! what is typed, which may be a part of a name or a path, and making the
//! one that is not there yet.

use model::ProjectId;
use protocol::{FoundFolder, FoundFolders};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{Align, Row, ViewContext, ago, branches, file_search::put_lit, picker::Entry, put};
use crate::hit::{Hit, HitMap};

/// Columns of the time ("59 min ago").
const WHEN_WIDTH: u16 = 10;
/// Columns the name and where it is keep at least.
const MIN_NAME: u16 = 16;

/// The folders a picker offers.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FolderChoice {
    /// The project that gets another folder; `None` for a new project.
    pub project: Option<ProjectId>,
    /// What the service found, and for what; `None` until it answered.
    found: Option<(String, FoundFolders)>,
    /// Whether Enter was pressed before what is typed was answered.
    pub enter: bool,
}

impl FolderChoice {
    /// For a new project, or the folder of `project`.
    #[must_use]
    pub fn new(project: Option<ProjectId>) -> Self {
        Self { project, ..Self::default() }
    }

    /// Takes what was found for `typed`.
    pub fn answer(&mut self, typed: String, found: FoundFolders) {
        self.found = Some((typed, found));
    }

    /// Whether what is listed was found for `typed`.
    #[must_use]
    pub fn is_for(&self, typed: &str) -> bool {
        self.found.as_ref().is_some_and(|(answered, _)| answered == typed)
    }

    /// The rows: the folders, and last making the one typed.
    pub(super) fn entries<'a>(&'a self, ctx: &ViewContext<'_>) -> Vec<Entry<'a>> {
        let Some((_, found)) = &self.found else { return Vec::new() };
        let projects = &ctx.state.workspace.projects;
        let folders = found.folders.iter().map(|folder| {
            let of = projects.iter().find(|project| {
                project.root == folder.path && self.project.is_none_or(|id| id == project.id)
            });
            Entry::Folder(folder, of.map(|project| project.id))
        });
        folders.chain(found.create.as_deref().map(Entry::NewFolder)).collect()
    }

    pub(super) fn title(&self, ctx: &ViewContext<'_>) -> String {
        match self.project.and_then(|project| ctx.state.workspace.project(project)) {
            Some(project) => format!("Change folder · {}", project.name),
            None => "New project".to_owned(),
        }
    }

    /// What an empty list says.
    pub(super) fn nothing(&self, typed: &str) -> &'static str {
        match &self.found {
            None => "Looking for folders…",
            Some(_) if typed.trim().is_empty() => "Type a path, such as ~/Code",
            Some(_) => "No folder matches",
        }
    }

    /// What the keys do with the lit row, `entry`.
    pub(super) fn footer(&self, entry: Option<&Entry<'_>>) -> &'static str {
        match (entry, self.project) {
            (Some(Entry::Folder(_, None)), None) => "Enter add as project · Tab look inside",
            (Some(Entry::Folder(_, Some(_))), None) => "Enter go to project · Tab look inside",
            (Some(Entry::NewFolder(_)), None) => "Enter make this folder and add it as project",
            (Some(Entry::NewFolder(_)), Some(_)) => "Enter make this folder and use it",
            // What is open does not move along.
            (Some(Entry::Folder(..)), Some(_)) => {
                "Enter use for new terminals, open ones stay · Tab look inside"
            }
            _ => "",
        }
    }

    /// What it says of the folder of a project there is.
    fn taken(&self) -> &'static str {
        if self.project.is_some() { "current" } else { "open" }
    }

    /// A folder: its name, then where it is, with what matched lit; and
    /// when something was last done in it, or that a project has it.
    pub(super) fn row(
        &self,
        row: Rect,
        folder: &FoundFolder,
        of: Option<ProjectId>,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
    ) {
        let muted = ctx.theme.muted;
        let accent = Style::new().fg(ctx.theme.accent);
        let icons = ctx.theme.icons;
        let icon = if folder.repository { icons.branch } else { icons.folder };
        put(buf, row.x + 2, row.y, icon, muted, row.right());
        let mut text = Row::new(row, row.x + 5, row.right().saturating_sub(2)).min_label(MIN_NAME);
        if of.is_some() {
            text.column(buf, WHEN_WIDTH, self.taken(), accent, Align::Right);
        } else if folder.changed > 0 {
            text.column(buf, WHEN_WIDTH, &ago(ctx.now, folder.changed), muted, Align::Right);
        }
        let (shown, lit, end) = (&folder.shown, &folder.positions, text.label_end());
        // "/" and "~" are named by their whole path.
        let name = shown.rfind('/').map_or(0, |slash| slash + 1);
        let (above, name) = shown.split_at(if name == shown.len() { 0 } else { name });
        let start = above.chars().count();
        let bold = accent.add_modifier(Modifier::BOLD);
        let x = put_lit(buf, row.x + 5, row.y, name, start, lit, (Style::new(), bold), end);
        let above = if above.len() > 1 { above.trim_end_matches('/') } else { above };
        put_lit(buf, x + 2, row.y, above, 0, lit, (muted, accent), end);
    }

    /// The row that makes the folder `shown`.
    pub(super) fn new_row(row: Rect, shown: &str, buf: &mut Buffer, ctx: &ViewContext<'_>) {
        let accent = Style::new().fg(ctx.theme.accent);
        put(buf, row.x + 2, row.y, ctx.theme.icons.add, accent, row.right());
        let text = Row::new(row, row.x + 5, row.right().saturating_sub(2));
        text.label(buf, &format!("New folder {shown}"), accent);
    }

    /// The button of the lit row at `index`, over its end: looking inside.
    pub(super) fn row_button(
        row: Rect,
        index: usize,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) {
        let button = (Hit::LookInside(index), "›", ctx.theme.accent);
        branches::end_buttons(row, &[button], buf, ctx, hits);
    }
}
