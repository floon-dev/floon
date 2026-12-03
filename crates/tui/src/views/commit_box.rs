//! The bottom of the git panel: the commit message, and the buttons to
//! commit the ticked files, or to commit and push them.

use protocol::count;
use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::{
    ViewContext,
    changes::{ChangesView, Part},
    fill_rounded, put, text_width, truncate,
};
use crate::hit::{GitButton, Hit, HitMap};

/// Rows the message takes at least, and grows to.
const MIN_MESSAGE: u16 = 5;
const MAX_MESSAGE: u16 = 10;

/// Rows the box takes at least: a rule, the message and the buttons.
pub const MIN_HEIGHT: u16 = MIN_MESSAGE + 2;

/// Rows the box takes below `list`, leaving the list a few.
#[must_use]
pub fn height(view: &ChangesView, list: Rect) -> u16 {
    let typed = u16::try_from(view.message.height(list.width.saturating_sub(2))).unwrap_or(1);
    let error = u16::from(view.error.is_some());
    let room = list.height.saturating_sub(3 + 2 + error);
    typed.clamp(MIN_MESSAGE, MAX_MESSAGE).min(room).max(1) + 2 + error
}

pub fn render(
    view: &mut ChangesView,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let right = area.right().saturating_sub(1);
    // A rule between the list and the box.
    let rule = "─".repeat(usize::from(area.width));
    put(buf, area.x, area.y, &rule, ctx.theme.border, area.right());

    let error = u16::from(view.error.is_some());
    let rows = area.height.saturating_sub(2 + error);
    let field = Rect::new(area.x, area.y + 1, area.width, rows);
    let focused = view.focused && view.part == Part::Message;
    let fill = if focused { ctx.theme.active } else { ctx.theme.group };
    let outside = ctx.theme.bar_color();
    for y in field.top()..field.bottom() {
        fill_rounded(buf, Rect { y, height: 1, ..field }, fill, outside);
    }
    hits.add(field, Hit::CommitMessage);
    let text = Rect { x: field.x + 1, width: field.width.saturating_sub(2), ..field };
    let cursor = view.message.render(text, buf, Style::new());
    if view.message.value().is_empty() {
        put(buf, text.x, text.y, "Commit message", ctx.theme.muted, text.right());
        if text.height > 1 {
            put(buf, text.x, text.y + 1, "Alt+Enter commits", ctx.theme.muted, text.right());
        }
    }
    view.cursor = Some(cursor);

    if let Some(message) = &view.error {
        let message = truncate(message, usize::from(text.width));
        put(buf, text.x, field.bottom(), &message, Style::new().fg(ctx.theme.danger), right);
    }

    // The buttons.
    let y = area.bottom().saturating_sub(1);
    let ticked = view.ticked();
    let ready = ticked > 0 && !view.is_busy();
    let wide = area.width >= 32;
    let buttons = [
        (GitButton::Commit, " Commit "),
        (GitButton::CommitAndPush, if wide { " Commit and Push… " } else { " & Push… " }),
    ];
    let mut x = area.x + 1;
    for (button, label) in buttons {
        let hit = Hit::GitButton(button);
        let style = match (button, ready, ctx.hovered(hit)) {
            (_, false, _) => ctx.theme.muted,
            (GitButton::Commit, true, true) => ctx.theme.filled_hover(ctx.theme.accent),
            (GitButton::Commit, true, false) => ctx.theme.selected,
            (_, true, true) => ctx.theme.hover,
            (_, true, false) => ctx.theme.button,
        };
        let drawn = put(buf, x, y, label, style, right);
        hits.add(drawn, hit);
        x = drawn.right() + 1;
    }
    let files = count(ticked, "file");
    let files_x = right.saturating_sub(text_width(&files));
    if files_x > x {
        put(buf, files_x, y, &files, ctx.theme.muted, right);
    }
}
