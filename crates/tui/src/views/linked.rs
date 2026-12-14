//! What the dialogs of those linked through the relay, the phone dialog
//! and the Share dialog, have in common: a row for each phone or person,
//! with its state or its buttons; how long an invite still holds; and how
//! the relay is reached.

use std::time::Duration;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};
use remote::RelayState;

use super::{ViewContext, fill_rounded, lift_text, put, text_width, truncate};
use crate::hit::{Hit, HitMap};

/// Rows from the top of an invite's steps to the line below them that
/// says how long it holds: its title, a blank row, three steps and a
/// blank row.
pub const TIME_LEFT_ROW: u16 = 6;

/// A phone or a person, as a row of a dialog's list.
pub struct LinkedRow<'a> {
    pub name: &'a str,
    /// Whether it is connected: a filled dot.
    pub online: bool,
    /// What it is doing, at the row's end while its buttons do not show.
    pub state: (&'a str, Style),
    /// Whether the keys chose it.
    pub lit: bool,
    /// What a click on the row does.
    pub select: Hit,
    /// Its buttons, which show on the row lit or pointed at; the last
    /// removes it.
    pub buttons: &'a [(Hit, &'a str)],
}

/// Draws `row` on the row `area`.
pub fn render_row(
    row: &LinkedRow<'_>,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let (right, y) = (area.right(), area.y);
    let pointed = ctx.hovered(row.select) || row.buttons.iter().any(|&(hit, _)| ctx.hovered(hit));
    let outside = ctx.theme.surface_color();
    if row.lit {
        fill_rounded(buf, area, ctx.theme.highlight, outside);
    } else if pointed {
        fill_rounded(buf, area, ctx.theme.hover, outside);
    }
    hits.add(area, row.select);
    let (dot, dot_style) = if row.online {
        ("●", Style::new().fg(ctx.theme.accent))
    } else {
        ("○", ctx.theme.muted)
    };
    put(buf, area.x + 1, y, dot, dot_style, right);

    // The buttons show in place of the state.
    let shown = row.lit || pointed;
    let end = right.saturating_sub(1);
    let (state, state_style) = row.state;
    let buttons_width: u16 = row.buttons.iter().map(|&(_, label)| text_width(label) + 2).sum();
    let tail = if shown { buttons_width } else { text_width(state) };
    let (name_x, name_right) = (area.x + 3, end.saturating_sub(tail + 2));
    let name = truncate(row.name, usize::from(name_right.saturating_sub(name_x)));
    put(buf, name_x, y, &name, Style::new().add_modifier(Modifier::BOLD), name_right);
    if !shown {
        put(buf, end.saturating_sub(text_width(state)), y, state, state_style, right);
    }
    if row.lit {
        lift_text(buf, area, ctx.theme.highlight);
    }
    if !shown {
        return;
    }
    // Words at the row's end, the one pointed at filled.
    let words = if row.lit { ctx.theme.highlight } else { ctx.theme.button };
    let last = row.buttons.len().saturating_sub(1);
    let mut x = end;
    for (index, &(hit, label)) in row.buttons.iter().enumerate().rev() {
        let label = format!(" {label} ");
        x = x.saturating_sub(text_width(&label));
        let style = match (index == last, ctx.hovered(hit)) {
            (true, true) => ctx.theme.filled_hover(ctx.theme.danger),
            (false, true) => ctx.theme.filled_hover(ctx.theme.accent),
            (_, false) => words,
        };
        hits.add(put(buf, x, y, &label, style, right), hit);
    }
}

/// Says that an invite holds `left` of `full` more, at `x`, `y`, with a
/// bar `width` columns wide below that empties.
pub fn render_time_left(
    text: &str,
    left: Duration,
    full: Duration,
    (x, y, width): (u16, u16, u16),
    right: u16,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    put(buf, x, y, text, ctx.theme.muted, right);
    let full = full.as_secs().max(1);
    let left = left.as_secs().min(full);
    let filled = u16::try_from(u64::from(width) * left / full).unwrap_or(width);
    let bar = "━".repeat(usize::from(filled));
    let rest = "━".repeat(usize::from(width - filled));
    let drawn = put(buf, x, y + 1, &bar, Style::new().fg(ctx.theme.accent), right);
    put(buf, drawn.right(), y + 1, &rest, ctx.theme.muted.add_modifier(Modifier::DIM), right);
}

/// How the relay at `url` is reached, or what went wrong.
pub fn relay_status(
    problem: Option<&str>,
    relay: RelayState,
    url: &str,
    ctx: &ViewContext<'_>,
) -> (String, Style) {
    match (problem, relay) {
        (Some(problem), _) => (problem.to_owned(), Style::new().fg(ctx.theme.danger)),
        (None, RelayState::Connected) => {
            (format!("End-to-end encrypted · via {}", host(url)), ctx.theme.muted)
        }
        (None, RelayState::Connecting) => {
            (format!("Connecting to {}…", host(url)), ctx.theme.muted)
        }
        (None, RelayState::Off) => {
            ("Offline · nothing leaves this computer".into(), ctx.theme.muted)
        }
    }
}

/// `4:32`.
pub fn minutes(left: Duration) -> String {
    let seconds = left.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The relay's host, for people: `relay.floon.dev`.
pub fn host(relay: &str) -> &str {
    let host = relay.split_once("://").map_or(relay, |(_, rest)| rest);
    host.split('/').next().unwrap_or(host)
}

#[test]
fn hosts_are_shown_without_scheme_or_path() {
    assert_eq!(host("wss://relay.floon.dev"), "relay.floon.dev");
    assert_eq!(host("ws://127.0.0.1:8080/"), "127.0.0.1:8080");
    assert_eq!(minutes(Duration::from_secs(272)), "4:32");
}
