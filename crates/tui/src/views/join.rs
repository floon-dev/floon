//! Joining a session, or pairing with another floon: while the other
//! floon is reached, while its owner decides, with the code both screens
//! show, and how it ended.

use protocol::{Joining, Pairing};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Rect},
    style::{Modifier, Style},
};

use super::{ViewContext, centered, dialog_buttons, floating_card, put, text_width, wrap};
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

/// What the dialog shows: the card's name, a title, lines, and the
/// button's label and what it does.
struct Shown {
    card: &'static str,
    title: String,
    lines: Vec<Line>,
    button: (&'static str, Hit),
}

/// Draws the dialog of the join under way; returns its area.
pub fn render(
    joining: &Joining,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Rect {
    let wrap_at = wrap_width(screen);
    let (title, lines, button) = match joining {
        Joining::Connecting => ("Connecting…", Vec::new(), "Cancel"),
        Joining::Asking { code } => (
            "Waiting for the owner to let you in",
            vec![
                Line::Code(code.clone()),
                Line::Blank,
                Line::Text("They see the same code, to check it's you.".into()),
            ],
            "Cancel",
        ),
        Joining::Failed { why } => ("Could not join", text(why, wrap_at), "Close"),
    };
    let shown = Shown {
        card: "Join a shared session",
        title: title.into(),
        lines,
        button: (button, Hit::JoinClose),
    };
    draw(&shown, screen, buf, ctx, hits)
}

/// Draws the dialog of pairing with another floon; returns its area.
pub fn render_pairing(
    pairing: &Pairing,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Rect {
    let wrap_at = wrap_width(screen);
    let (title, lines, button) = match pairing {
        Pairing::Connecting => ("Connecting…".to_owned(), Vec::new(), "Cancel"),
        Pairing::Asking { code } => (
            "Allow it on your other computer".to_owned(),
            vec![
                Line::Code(code.clone()),
                Line::Blank,
                Line::Text("It shows the same code, to check it's this computer.".into()),
            ],
            "Cancel",
        ),
        Pairing::Paired { floon } => (
            format!("Added {floon}"),
            text(
                "Sessions synced there now show in each project's sessions here, to continue.",
                wrap_at,
            ),
            "Close",
        ),
        Pairing::Failed { why } => ("Could not pair".to_owned(), text(why, wrap_at), "Close"),
    };
    let shown = Shown { card: "Add a computer", title, lines, button: (button, Hit::PairClose) };
    draw(&shown, screen, buf, ctx, hits)
}

fn wrap_width(screen: Rect) -> usize {
    usize::from(WIDTH.min(screen.width).saturating_sub(2 * PAD.0))
}

fn text(text: &str, width: usize) -> Vec<Line> {
    wrap(text, width).into_iter().map(Line::Text).collect()
}

fn draw(
    shown: &Shown,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Rect {
    let width = WIDTH.min(screen.width);
    // The title; a blank row and the lines; a blank row and the button.
    let body = u16::try_from(shown.lines.len()).unwrap_or(u16::MAX);
    let content = 1 + if body > 0 { body + 1 } else { 0 } + 2;
    let height = (content + 2 * PAD.1).min(screen.height);

    hits.add(screen, Hit::Backdrop);
    let area = centered(screen, width, height);
    let inner = area.inner(Margin::new(PAD.0, PAD.1));
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let card = (shown.card, inner.x, bold);
    floating_card(buf, area, card, ctx.theme.float_border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    let right = inner.right();
    put(buf, inner.x, inner.y, &shown.title, bold, right);
    for (row, line) in (inner.y + 2..inner.bottom()).zip(&shown.lines) {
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
    let (label, hit) = shown.button;
    dialog_buttons(&[(hit, label, false)], inner, buf, ctx, hits);
    area
}
