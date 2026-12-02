//! Modal dialogs: rename, new project, confirmations.

use model::Target;
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Position, Rect},
    style::{Modifier, Style},
};

use super::{ViewContext, centered, floating_card, put, text_width, truncate};
use crate::{
    actions::Action,
    hit::{DialogButton, Hit, HitMap},
    widgets::TextInput,
};

/// Columns and rows between the dialog's frame and its content: a frame
/// line runs through the middle of its cell, and a row is about as tall as
/// two columns are wide, so this leaves the same space on every side.
const PAD: (u16, u16) = (4, 2);

/// What confirming a dialog does.
#[derive(Debug, Clone, PartialEq)]
pub enum OnConfirm {
    Rename(Target),
    CreateProject,
    Perform(Action),
}

/// An open dialog.
#[derive(Debug, Clone, PartialEq)]
pub struct Dialog {
    pub title: String,
    pub lines: Vec<String>,
    pub input: Option<TextInput>,
    pub confirm_label: String,
    pub danger: bool,
    pub on_confirm: OnConfirm,
}

impl Dialog {
    #[must_use]
    pub fn rename(target: Target, current: &str) -> Self {
        Self {
            title: "Rename".into(),
            lines: vec!["Leave empty to use the default name.".into()],
            input: Some(TextInput::new(current)),
            confirm_label: "Rename".into(),
            danger: false,
            on_confirm: OnConfirm::Rename(target),
        }
    }

    #[must_use]
    pub fn new_project(folder: &str) -> Self {
        Self {
            title: "New project".into(),
            lines: vec!["Folder of the project:".into()],
            input: Some(TextInput::new(folder)),
            confirm_label: "Create".into(),
            danger: false,
            on_confirm: OnConfirm::CreateProject,
        }
    }

    #[must_use]
    pub fn confirm(title: &str, lines: Vec<String>, confirm_label: &str, action: Action) -> Self {
        Self {
            title: title.into(),
            lines,
            input: None,
            confirm_label: confirm_label.into(),
            danger: true,
            on_confirm: OnConfirm::Perform(action),
        }
    }

    /// Whether what the dialog acts on still exists.
    #[must_use]
    pub fn is_valid(&self, workspace: &model::Workspace) -> bool {
        let target = match &self.on_confirm {
            OnConfirm::Rename(target) => Some(*target),
            OnConfirm::CreateProject => None,
            OnConfirm::Perform(action) => action.target(),
        };
        target.is_none_or(|target| workspace.contains(target))
    }

    #[must_use]
    pub fn area(&self, screen: Rect) -> Rect {
        let content = self
            .lines
            .iter()
            .map(|l| text_width(l))
            .max()
            .unwrap_or(0)
            .max(text_width(&self.title));
        let width = content.saturating_add(2 * PAD.0);
        let width = width.clamp(44, 68).min(screen.width);
        // The lines, the input below a blank row, then a blank row and the
        // buttons.
        let input_rows = if self.input.is_some() { 2 } else { 0 };
        let lines = u16::try_from(self.lines.len()).unwrap_or(0);
        let height = lines + input_rows + 2 + 2 * PAD.1;
        centered(screen, width, height.min(screen.height))
    }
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
    let border = if dialog.danger { Style::new().fg(ctx.theme.danger) } else { ctx.theme.border };
    let inner = area.inner(Margin::new(PAD.0, PAD.1));
    let title_style = Style::new().add_modifier(Modifier::BOLD);
    let title = (dialog.title.as_str(), inner.x, title_style);
    floating_card(buf, area, title, border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);

    let mut y = inner.y;
    for line in &dialog.lines {
        put(
            buf,
            inner.x,
            y,
            &truncate(line, usize::from(inner.width)),
            Style::new(),
            inner.right(),
        );
        y += 1;
    }

    let mut cursor = None;
    if let Some(input) = &dialog.input {
        let field = Rect::new(inner.x, y + 1, inner.width, 1);
        buf.set_style(field, Style::new().add_modifier(Modifier::UNDERLINED));
        cursor = Some(input.render(field, buf, Style::new().add_modifier(Modifier::UNDERLINED)));
    }

    // Buttons, right-aligned: [Cancel] [Confirm].
    let row = inner.bottom().saturating_sub(1);
    let confirm = format!(" {} ", dialog.confirm_label);
    let cancel = " Cancel ";
    let confirm_x = inner.right().saturating_sub(text_width(&confirm));
    let cancel_x = confirm_x.saturating_sub(text_width(cancel) + 2);
    let buttons =
        [(DialogButton::Cancel, cancel_x, cancel), (DialogButton::Confirm, confirm_x, &confirm)];
    for (button, x, label) in buttons {
        let hit = Hit::DialogButton(button);
        let color = if dialog.danger { ctx.theme.danger } else { ctx.theme.accent };
        // The confirm button fills with its color while hovered.
        let style = match (button, ctx.hovered(hit)) {
            (DialogButton::Confirm, true) => Style::new().bg(color).fg(ctx.theme.ink()),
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
