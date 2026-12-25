//! Modal dialogs: rename, new project, new files, new branches,
//! confirmations.

use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use model::{ProjectId, Target};
use protocol::{Branches, EntryKind};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Position, Rect},
    style::{Modifier, Style},
};
use sql::TokenKind;

use super::{
    ViewContext, centered, floating_card, placement::Offset, put, sheet, text_width, truncate, wrap,
};
use crate::{
    actions::Action,
    hit::{DialogButton, Hit, HitMap, Movable},
    widgets::TextInput,
};

use super::project_settings::{self, ProjectSettings};

/// Columns and rows between the dialog's frame and its content: a frame
/// line runs through the middle of its cell, and a row is about as tall as
/// two columns are wide, so this leaves the same space on every side.
const PAD: (u16, u16) = (4, 2);

/// Columns a notice's lines wrap at.
const NOTICE_WIDTH: usize = 60;

/// Columns kept for what is wrong with a branch name typed.
const NAME_ERROR_WIDTH: u16 = 56;

/// What confirming a dialog does.
#[derive(Debug, Clone, PartialEq)]
pub enum OnConfirm {
    Rename(Target),
    CreateProject,
    /// Move the project to the folder typed.
    ChangeFolder(ProjectId),
    /// Saves what changed in the project's settings.
    ProjectSettings(ProjectId),
    /// Create a file or folder in the folder, by the name typed.
    NewEntry {
        folder: PathBuf,
        kind: EntryKind,
    },
    /// Rename the file or folder to the name typed.
    RenameEntry(PathBuf),
    /// Make a branch of the name typed in the repository, which has
    /// `branches`, and switch to it.
    NewBranch {
        repository: PathBuf,
        branches: Box<Branches>,
    },
    Perform(Action),
    /// Joins the session of the link typed.
    JoinLink,
    /// Joins the session of `link`, by the name typed.
    JoinAs(String),
    /// Nothing: the dialog only tells something.
    Close,
}

/// An open dialog.
/// The words of a line of SQL, where they are in it.
pub type SqlWords = Vec<(Range<usize>, TokenKind)>;

#[derive(Debug, Clone, PartialEq)]
pub struct Dialog {
    pub title: String,
    pub lines: Vec<String>,
    pub input: Option<TextInput>,
    /// A project's settings, in place of a single input.
    pub settings: Option<Box<ProjectSettings>>,
    /// Why what was typed cannot be used, shown below it.
    pub error: Option<String>,
    pub confirm_label: String,
    pub danger: bool,
    pub on_confirm: OnConfirm,
    /// How far it was dragged from the middle of the screen.
    pub offset: Offset,
    /// The lines that are SQL, by their index: the words of each to colour.
    pub sql: Vec<(usize, SqlWords)>,
}

impl Dialog {
    #[must_use]
    pub fn rename(target: Target, current: &str) -> Self {
        Self {
            title: "Rename".into(),
            lines: vec!["Leave empty to use the default name.".into()],
            input: Some(TextInput::new(current)),
            settings: None,
            error: None,
            confirm_label: "Rename".into(),
            danger: false,
            offset: Offset::default(),
            sql: Vec::new(),
            on_confirm: OnConfirm::Rename(target),
        }
    }

    #[must_use]
    pub fn new_project(folder: &str) -> Self {
        Self {
            title: "New project".into(),
            lines: vec!["Folder of the project:".into()],
            input: Some(TextInput::new(folder)),
            settings: None,
            error: None,
            confirm_label: "Create".into(),
            danger: false,
            offset: Offset::default(),
            sql: Vec::new(),
            on_confirm: OnConfirm::CreateProject,
        }
    }

    /// A project's settings: name, folder, color, and whether the
    /// shortcut that hides projects hides it.
    #[must_use]
    pub fn project_settings(project: &model::Project, folder: &str, hide_key: &str) -> Self {
        Self {
            title: "Project settings".into(),
            lines: Vec::new(),
            input: None,
            settings: Some(Box::new(ProjectSettings::new(project, folder, hide_key))),
            error: None,
            confirm_label: "Save".into(),
            danger: false,
            offset: Offset::default(),
            sql: Vec::new(),
            on_confirm: OnConfirm::ProjectSettings(project.id),
        }
    }

    /// Asks for another folder of the project `name`, now `folder`.
    #[must_use]
    pub fn change_folder(project: ProjectId, name: &str, folder: &str) -> Self {
        Self {
            title: "Change folder".into(),
            lines: vec![
                format!("Folder of {name}:"),
                "New terminals start there; open ones stay where they are.".into(),
            ],
            on_confirm: OnConfirm::ChangeFolder(project),
            confirm_label: "Change".into(),
            ..Self::new_project(folder)
        }
    }

    #[must_use]
    pub fn confirm(title: &str, lines: Vec<String>, confirm_label: &str, action: Action) -> Self {
        Self {
            title: title.into(),
            lines,
            input: None,
            settings: None,
            error: None,
            confirm_label: confirm_label.into(),
            danger: true,
            offset: Offset::default(),
            sql: Vec::new(),
            on_confirm: OnConfirm::Perform(action),
        }
    }

    /// Asks whether to do something that is safe, e.g. merge.
    #[must_use]
    pub fn ask(title: &str, lines: Vec<String>, confirm_label: &str, action: Action) -> Self {
        Self { danger: false, ..Self::confirm(title, lines, confirm_label, action) }
    }

    /// Offers to do something safe, saying what in `lines`, which wrap.
    #[must_use]
    pub fn offer(title: &str, lines: &[String], confirm_label: &str, action: Action) -> Self {
        let lines = lines.iter().flat_map(|line| wrap(line, NOTICE_WIDTH)).collect();
        Self::ask(title, lines, confirm_label, action)
    }

    /// Offers to run `statements` of `dialect`, coloured as SQL is, each
    /// apart, after `lead` and before `after`. Long ones wrap.
    #[must_use]
    pub fn offer_sql(
        title: &str,
        lead: &str,
        (statements, after, dialect): (&[String], Option<String>, sql::Dialect),
        confirm_label: &str,
        action: Action,
    ) -> Self {
        let mut lines = wrap(lead, NOTICE_WIDTH);
        let mut coloured = Vec::new();
        for statement in statements {
            lines.push(String::new());
            let tokens = sql::tokens(statement, dialect);
            // Each line where it is in the statement: wrapping leaves out
            // only the spaces where it breaks.
            let mut from = 0;
            for line in wrap(statement, NOTICE_WIDTH) {
                let start = statement[from..].find(line.as_str()).map_or(from, |at| from + at);
                let end = start + line.len();
                let words = tokens
                    .iter()
                    .filter(|token| token.range.start < end && token.range.end > start)
                    .map(|token| {
                        let range =
                            token.range.start.max(start) - start..token.range.end.min(end) - start;
                        (range, token.kind)
                    })
                    .collect();
                coloured.push((lines.len(), words));
                lines.push(line);
                from = end;
            }
        }
        if let Some(after) = after {
            lines.push(String::new());
            lines.extend(wrap(&after, NOTICE_WIDTH));
        }
        Self { sql: coloured, ..Self::ask(title, lines, confirm_label, action) }
    }

    /// Tells something, e.g. why an operation is not carried out; only
    /// closes. Long lines wrap.
    /// Asks for the link of a session to join.
    #[must_use]
    pub fn join_link() -> Self {
        Self {
            title: "Join a shared session".into(),
            lines: vec![
                "Someone shared an agent session with you.".into(),
                "Paste their link: you watch it live, and can ask to write.".into(),
            ],
            input: Some(TextInput::new("")),
            settings: None,
            error: None,
            confirm_label: "Join".into(),
            danger: false,
            offset: Offset::default(),
            sql: Vec::new(),
            on_confirm: OnConfirm::JoinLink,
        }
    }

    /// Asks for the name the owner sees, the first time.
    #[must_use]
    pub fn join_name(link: &str) -> Self {
        Self {
            title: "Join a shared session".into(),
            lines: vec!["Your name, as the owner sees it when you ask to join:".into()],
            on_confirm: OnConfirm::JoinAs(link.to_owned()),
            ..Self::join_link()
        }
    }

    #[must_use]
    pub fn notice(title: &str, lines: &[String]) -> Self {
        let lines = lines.iter().flat_map(|line| wrap(line, NOTICE_WIDTH)).collect();
        Self {
            title: title.into(),
            lines,
            input: None,
            settings: None,
            error: None,
            confirm_label: "OK".into(),
            danger: false,
            offset: Offset::default(),
            sql: Vec::new(),
            on_confirm: OnConfirm::Close,
        }
    }

    /// Lists keys and what they do: `lines` are headings, or a key and
    /// what it does, split by a tab; the keys line up in a column.
    #[must_use]
    pub fn table(title: &str, lines: Vec<String>) -> Self {
        Self { lines, confirm_label: "Close".into(), ..Self::notice(title, &[]) }
    }

    /// Asks for the name of a new file or folder in `folder`, which
    /// `place` names for people.
    #[must_use]
    pub fn new_entry(folder: &Path, kind: EntryKind, place: &str) -> Self {
        let (title, nested) = match kind {
            EntryKind::File => ("New file", "Names like “src/main.rs” create folders too."),
            EntryKind::Folder => ("New folder", "Names like “a/b” create both folders."),
        };
        Self {
            title: title.into(),
            lines: vec![format!("In {place}"), nested.into()],
            input: Some(TextInput::new("")),
            settings: None,
            error: None,
            confirm_label: "Create".into(),
            danger: false,
            offset: Offset::default(),
            sql: Vec::new(),
            on_confirm: OnConfirm::NewEntry { folder: folder.to_owned(), kind },
        }
    }

    /// Asks for a new name of the file or folder at `path`. A file's name
    /// is selected up to its extension, so that typing keeps that.
    #[must_use]
    pub fn rename_entry(path: &Path, kind: EntryKind) -> Self {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // `.gitignore` has no extension; `a.tar.gz` keeps `.gz` only.
        let stem = match name.rfind('.') {
            Some(dot) if dot > 0 && kind == EntryKind::File => name[..dot].chars().count(),
            _ => name.chars().count(),
        };
        Self {
            title: "Rename".into(),
            lines: vec![format!("New name for “{name}”:")],
            input: Some(TextInput::with_selection(&name, 0..stem)),
            settings: None,
            error: None,
            confirm_label: "Rename".into(),
            danger: false,
            offset: Offset::default(),
            sql: Vec::new(),
            on_confirm: OnConfirm::RenameEntry(path.to_owned()),
        }
    }

    /// Asks for the name of a new branch of `repository`, made from the
    /// one checked out; `name` is suggested.
    #[must_use]
    pub fn new_branch(repository: &Path, branches: Branches, name: &str) -> Self {
        let from = branches
            .current
            .as_deref()
            .map_or_else(|| "the commit checked out".to_owned(), |current| format!("“{current}”"));
        let mut dialog = Self {
            title: "New branch".into(),
            lines: vec![
                format!("Made from {from} and switched to right away;"),
                "uncommitted changes come along, as they are.".into(),
            ],
            input: Some(TextInput::new(name)),
            settings: None,
            error: None,
            confirm_label: "Create".into(),
            danger: false,
            offset: Offset::default(),
            sql: Vec::new(),
            on_confirm: OnConfirm::NewBranch {
                repository: repository.to_owned(),
                branches: Box::new(branches),
            },
        };
        dialog.check_typed();
        dialog
    }

    /// Says what is wrong with what was typed, where the dialog knows as
    /// it is typed: a new branch's name. Nothing is said of a field left
    /// empty until confirming.
    pub fn check_typed(&mut self) {
        let Some(input) = &self.input else { return };
        let value = input.value().trim();
        self.error = match &self.on_confirm {
            OnConfirm::NewBranch { branches, .. } if !value.is_empty() => {
                branches.new_branch_problem(value)
            }
            _ => None,
        };
    }

    /// Whether a row below the input is kept for what is wrong: where
    /// something is, and while a name is checked as it is typed, so that
    /// the dialog keeps its size.
    fn error_row(&self) -> bool {
        self.error.is_some() || matches!(self.on_confirm, OnConfirm::NewBranch { .. })
    }

    /// Rows below the lines for what is typed: the input below a blank
    /// row, or the settings; and what is wrong with it.
    fn input_rows(&self) -> u16 {
        let fields = if self.settings.is_some() {
            project_settings::ROWS
        } else if self.input.is_some() {
            2
        } else {
            0
        };
        fields + u16::from(self.error_row())
    }

    /// The folder typed for a project, where the dialog asks for one.
    #[must_use]
    pub fn folder(&self) -> Option<&str> {
        let input = match &self.on_confirm {
            OnConfirm::CreateProject | OnConfirm::ChangeFolder(_) => self.input.as_ref(),
            OnConfirm::ProjectSettings(_) => self.settings.as_ref().map(|s| &s.folder),
            _ => None,
        };
        input.map(|input| input.value().trim())
    }

    /// Whether what the dialog acts on still exists.
    #[must_use]
    pub fn is_valid(&self, workspace: &model::Workspace) -> bool {
        let target = match &self.on_confirm {
            OnConfirm::Rename(target) => Some(*target),
            OnConfirm::ChangeFolder(project) | OnConfirm::ProjectSettings(project) => {
                Some(Target::Project(*project))
            }
            OnConfirm::CreateProject
            | OnConfirm::NewEntry { .. }
            | OnConfirm::RenameEntry(_)
            | OnConfirm::NewBranch { .. }
            | OnConfirm::JoinLink
            | OnConfirm::JoinAs(_)
            | OnConfirm::Close => None,
            OnConfirm::Perform(action) => action.target(),
        };
        target.is_none_or(|target| workspace.contains(target))
    }

    /// Where it shows: in the middle, or where it was dragged.
    #[must_use]
    pub fn area(&self, screen: Rect) -> Rect {
        self.offset.place(self.base_area(screen), screen)
    }

    /// Where it shows unless dragged: in the middle of the screen.
    #[must_use]
    pub fn base_area(&self, screen: Rect) -> Rect {
        let column = key_column(&self.lines);
        let content = self
            .lines
            .iter()
            .map(|line| match line.split_once('\t') {
                Some((_, what)) => column + text_width(what),
                None => text_width(line),
            })
            .max()
            .unwrap_or(0)
            .max(text_width(&self.title))
            .max(self.error.as_deref().map_or(0, text_width));
        // Room for what may be wrong with a name as it is typed, so that
        // the dialog keeps its size.
        let content = match self.on_confirm {
            OnConfirm::NewBranch { .. } => content.max(NAME_ERROR_WIDTH),
            OnConfirm::ProjectSettings(_) => content.max(project_settings::WIDTH),
            _ => content,
        };
        let width = content.saturating_add(2 * PAD.0);
        let width = width.clamp(44, 68).min(screen.width);
        // The lines, the input below a blank row, then a blank row and the
        // buttons.
        let input_rows = self.input_rows();
        let lines = u16::try_from(self.lines.len()).unwrap_or(0);
        let height = lines + input_rows + 2 + 2 * PAD.1;
        centered(screen, width, height.min(screen.height))
    }
}

/// Where a table's second column starts: past the widest key.
fn key_column(lines: &[String]) -> u16 {
    let widest =
        lines.iter().filter_map(|line| line.split_once('\t')).map(|(key, _)| text_width(key));
    widest.max().map_or(0, |width| width + 3)
}

/// Draws the dialog; returns the cursor position of its input field.
pub fn render(
    dialog: &Dialog,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    hits.add(screen, Hit::Backdrop);
    let area = dialog.area(screen);
    let border =
        if dialog.danger { Style::new().fg(ctx.theme.danger) } else { ctx.theme.float_border };
    let inner = area.inner(Margin::new(PAD.0, PAD.1));
    let title_style = Style::new().add_modifier(Modifier::BOLD);
    let title = (dialog.title.as_str(), inner.x, title_style);
    floating_card(buf, area, title, border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    hits.add(Rect { height: 1, ..area }, Hit::MoveHandle(Movable::Dialog));

    // On a short screen the lines give way to the input and the buttons;
    // an ellipsis says there was more.
    let input_rows = dialog.input_rows();
    let room = usize::from(inner.height.saturating_sub(input_rows + 2));
    let cut = dialog.lines.len() > room;
    let mut y = inner.y;
    let column = key_column(&dialog.lines);
    for (at, line) in dialog.lines.iter().take(room).enumerate() {
        let line = if cut && at + 1 == room { "…" } else { line.as_str() };
        if let Some((key, what)) = line.split_once('\t') {
            let bold = Style::new().add_modifier(Modifier::BOLD);
            put(buf, inner.x, y, key, bold, inner.right());
            put(buf, inner.x + column, y, what, Style::new(), inner.right());
            y += 1;
            continue;
        }
        // In a table, the other lines head groups of keys.
        let style = if column > 0 { ctx.theme.heading } else { Style::new() };
        put(buf, inner.x, y, &truncate(line, usize::from(inner.width)), style, inner.right());
        let words = dialog.sql.iter().find(|(index, _)| *index == at).map(|(_, words)| words);
        for (range, kind) in words.into_iter().flatten() {
            let (Some(word), Some(style)) = (line.get(range.clone()), sheet::sql_style(*kind, ctx))
            else {
                continue;
            };
            let x = inner.x + text_width(&line[..range.start]);
            put(buf, x, y, word, style, inner.right());
        }
        y += 1;
    }

    let mut cursor = None;
    if let Some(input) = &dialog.input {
        let field = Rect::new(inner.x, y + 1, inner.width, 1);
        buf.set_style(field, Style::new().add_modifier(Modifier::UNDERLINED));
        cursor = Some(input.render(field, buf, Style::new().add_modifier(Modifier::UNDERLINED)));
        if let Some(error) = &dialog.error {
            let error = truncate(error, usize::from(inner.width));
            put(buf, inner.x, y + 2, &error, Style::new().fg(ctx.theme.danger), inner.right());
        }
    }
    if let Some(settings) = &dialog.settings {
        let area = Rect::new(inner.x, y, inner.width, project_settings::ROWS);
        cursor = settings.render(area, buf, ctx, hits);
        if let Some(error) = &dialog.error {
            let error = truncate(error, usize::from(inner.width));
            let below = y + project_settings::ROWS;
            put(buf, inner.x, below, &error, Style::new().fg(ctx.theme.danger), inner.right());
        }
    }

    // Buttons, right-aligned: [Cancel] [Confirm].
    let row = inner.bottom().saturating_sub(1);
    let confirm = format!(" {} ", dialog.confirm_label);
    let cancel = " Cancel ";
    let confirm_x = inner.right().saturating_sub(text_width(&confirm));
    let cancel_x = confirm_x.saturating_sub(text_width(cancel) + 2);
    let mut buttons = vec![
        (DialogButton::Cancel, cancel_x, cancel),
        (DialogButton::Confirm, confirm_x, &confirm),
    ];
    // A notice only closes.
    if dialog.on_confirm == OnConfirm::Close {
        buttons.remove(0);
    }
    for (button, x, label) in buttons {
        let hit = Hit::DialogButton(button);
        let color = if dialog.danger { ctx.theme.danger } else { ctx.theme.accent };
        // The confirm button fills with its color while hovered.
        let style = match (button, ctx.hovered(hit)) {
            (DialogButton::Confirm, true) => ctx.theme.filled_hover(color),
            (DialogButton::Confirm, false) if dialog.danger => ctx.theme.tint(color),
            (DialogButton::Confirm, false) => ctx.theme.selected,
            (DialogButton::Cancel, true) => ctx.theme.hover,
            (DialogButton::Cancel, false) => ctx.theme.button,
        };
        let drawn = put(buf, x, row, label, style, inner.right());
        hits.add(drawn, hit);
    }
    cursor
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statements_offered_stand_apart_coloured_as_sql_where_they_wrap() {
        let statements = [
            "UPDATE `companies` SET `name` = 'Allaoui Graphic Machineryy' WHERE `id` = 1;"
                .to_owned(),
            "DELETE FROM `t` WHERE `id` = 2;".to_owned(),
        ];
        let sql = (statements.as_slice(), None, sql::Dialect::MySql);
        let dialog =
            Dialog::offer_sql("Submit?", "In one transaction:", sql, "Submit", Action::Quit);
        assert_eq!(dialog.lines[0], "In one transaction:");
        assert_eq!(dialog.lines[1], "", "a line before each");
        assert_eq!(dialog.lines[4], "");
        assert_eq!(dialog.lines[5], "DELETE FROM `t` WHERE `id` = 2;");
        // The text that wraps is text on both lines.
        let kinds = |index: usize| {
            let (_, words) = dialog.sql.iter().find(|(at, _)| *at == index).unwrap();
            let line = &dialog.lines[index];
            words.iter().map(|(range, kind)| (&line[range.clone()], *kind)).collect::<Vec<_>>()
        };
        assert_eq!(dialog.lines[2], "UPDATE `companies` SET `name` = 'Allaoui Graphic");
        assert!(kinds(2).contains(&("UPDATE", TokenKind::Keyword)));
        assert!(kinds(2).contains(&("'Allaoui Graphic", TokenKind::Text)));
        assert!(kinds(3).contains(&("Machineryy'", TokenKind::Text)), "{:?}", kinds(3));
        assert!(kinds(3).contains(&("WHERE", TokenKind::Keyword)));
    }

    #[test]
    fn notices_wrap_long_lines_and_keep_indents() {
        let long = "  word ".repeat(20);
        let dialog = Dialog::notice("Could not push", &[long, String::new()]);
        assert!(dialog.lines.len() > 2);
        assert!(dialog.lines.iter().all(|line| text_width(line) <= 60));
        assert!(dialog.lines[1].starts_with("  word"));
        assert_eq!(dialog.lines.last().map(String::as_str), Some(""));
    }

    #[test]
    fn renaming_selects_the_name_without_its_extension() {
        let typed = |path: &str, kind| {
            let mut dialog = Dialog::rename_entry(Path::new(path), kind);
            let input = dialog.input.as_mut().unwrap();
            input.insert("x");
            input.value().to_owned()
        };
        assert_eq!(typed("/p/main.rs", EntryKind::File), "x.rs");
        assert_eq!(typed("/p/a.tar.gz", EntryKind::File), "x.gz");
        assert_eq!(typed("/p/.gitignore", EntryKind::File), "x");
        assert_eq!(typed("/p/v1.2", EntryKind::Folder), "x");
    }
}
