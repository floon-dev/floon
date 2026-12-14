//! Joining a session: while the owner's floon is reached, while the owner
//! decides, with the code both screens show, and why it did not work.

use guest::Joining;
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Rect},
    style::{Modifier, Style},
};

use super::{ViewContext, centered, dialog::wrap, dialog_buttons, floating_card, put, text_width};
use crate::hit::{Hit, HitMap};

/// Columns and rows between the frame and the content.
const PAD: (u16, u16) = (4, 2);

const WIDTH: u16 = 56;

/// A line of the dialog's text.
enum Line {
    Text(String),
    Code(String),
    Blank,
}

/// Draws the dialog of the join under way; returns its area.
pub fn render(
    joining: &Joining,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Rect {
    let width = WIDTH.min(screen.width);
    let wrap_at = usize::from(width.saturating_sub(2 * PAD.0));
    let (title, lines, button) = match joining {
        Joining::Connecting => ("Connecting…", Vec::new(), "Cancel"),
        Joining::Asking { code } => (
            "Waiting for the owner",
            vec![
                Line::Code(code.clone()),
                Line::Blank,
                Line::Text("They see the same code.".into()),
            ],
            "Cancel",
        ),
        Joining::Failed(why) => {
            let lines = wrap(why, wrap_at).into_iter().map(Line::Text).collect();
            ("Could not join", lines, "Close")
        }
    };
    // The title; a blank row and the lines; a blank row and the button.
    let body = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let content = 1 + if body > 0 { body + 1 } else { 0 } + 2;
    let height = (content + 2 * PAD.1).min(screen.height);

    hits.add(screen, Hit::Backdrop);
    let area = centered(screen, width, height);
    let inner = area.inner(Margin::new(PAD.0, PAD.1));
    let bold = Style::new().add_modifier(Modifier::BOLD);
    floating_card(buf, area, ("Join", inner.x, bold), ctx.theme.float_border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    let right = inner.right();
    put(buf, inner.x, inner.y, title, bold, right);
    for (row, line) in (inner.y + 2..inner.bottom()).zip(&lines) {
        match line {
            Line::Text(text) => {
                put(buf, inner.x, row, text, ctx.theme.muted, right);
            }
            Line::Code(code) => {
                let label = "Your code  ";
                put(buf, inner.x, row, label, Style::new(), right);
                let style = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
                put(buf, inner.x + text_width(label), row, code, style, right);
            }
            Line::Blank => {}
        }
    }
    dialog_buttons(&[(Hit::JoinClose, button, false)], inner, buf, ctx, hits);
    area
}
