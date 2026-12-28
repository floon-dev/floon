//! The branches in the picker: a row per branch with buttons for its
//! history and deleting it, a row making a new one, the picker's title,
//! and the button that fetches the remotes.

use protocol::{Branch, BranchPlace};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};

use super::{Align, Row, ViewContext, ago, picker::BranchChoice, put, text_width};
use crate::hit::{Hit, HitMap};

/// Columns of the counts ("↑12 ↓3") and of the time ("59 min ago").
const COUNTS_WIDTH: u16 = 8;
const WHEN_WIDTH: u16 = 10;
/// Columns the name keeps before the other columns give way.
const MIN_NAME: u16 = 16;
/// Columns of a row's button: an icon with a space at either side.
const BUTTON_WIDTH: u16 = 3;

/// The picker's title, naming the repository.
#[must_use]
pub fn title(choice: &BranchChoice) -> String {
    let path = &choice.repository;
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
    format!("Branches · {name}")
}

/// A name for a new branch from what was searched: words joined by "-".
#[must_use]
pub fn suggested_name(query: &str) -> String {
    query.split_whitespace().collect::<Vec<_>>().join("-")
}

/// The row making a new branch, from the one checked out.
pub fn new_branch_row(
    row: Rect,
    name: &str,
    current: Option<&str>,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let accent = Style::new().fg(ctx.theme.accent);
    put(buf, row.x + 2, row.y, ctx.theme.icons.add, accent, row.right());
    let mut text = Row::new(row, row.x + 5, row.right().saturating_sub(2)).min_label(MIN_NAME);
    let from = current.map_or_else(|| "from here".to_owned(), |current| format!("from {current}"));
    text.column(buf, WHEN_WIDTH + COUNTS_WIDTH + 1, &from, ctx.theme.muted, Align::Right);
    let label = if name.is_empty() {
        "New branch…".to_owned()
    } else {
        format!("New branch “{}”…", suggested_name(name))
    };
    text.label(buf, &label, accent);
}

/// The buttons of the branch at `index`, over the end of its row: its
/// history, and deleting it where it is a local branch not checked out.
pub fn row_buttons(
    row: Rect,
    index: usize,
    place: BranchPlace,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let icons = ctx.theme.icons;
    let mut buttons = vec![(Hit::BranchHistory(index), icons.history, ctx.theme.accent)];
    if matches!(place, BranchPlace::Local | BranchPlace::Recent) {
        buttons.push((Hit::BranchDelete(index), icons.close, ctx.theme.danger));
    }
    // In place of the time, which the history shows anyway.
    end_buttons(row, &buttons, buf, ctx, hits);
}

/// `buttons` in place of the time at the end of a row: what each does, its
/// icon and its color under the pointer.
pub fn end_buttons(
    row: Rect,
    buttons: &[(Hit, &str, Color)],
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let right = row.right().saturating_sub(2);
    let start = right.saturating_sub(WHEN_WIDTH);
    // Not dim, as the time is.
    let plain = Style::new().remove_modifier(Modifier::DIM);
    put(buf, start, row.y, &" ".repeat(usize::from(WHEN_WIDTH)), plain, right);
    let mut x = right;
    for &(hit, icon, color) in buttons.iter().rev() {
        x = x.saturating_sub(BUTTON_WIDTH);
        let style = if ctx.hovered(hit) { ctx.theme.filled_hover(color) } else { Style::new() };
        let drawn = put(buf, x, row.y, &format!(" {icon} "), style, x + BUTTON_WIDTH);
        hits.add(drawn, hit);
    }
}

/// Fetch, at the right of the picker's top border; while fetching, that
/// it does.
pub fn fetch_button(
    choice: &BranchChoice,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let (text, style) = if choice.fetching {
        (format!(" {} Fetching… ", ctx.spinner), ctx.theme.muted)
    } else {
        let style = if ctx.hovered(Hit::FetchBranches) {
            Style::new().fg(ctx.theme.accent)
        } else {
            ctx.theme.muted
        };
        (" ↻ Fetch ".to_owned(), style)
    };
    let width = text_width(&text);
    let x = area.right().saturating_sub(width + 2);
    let drawn = put(buf, x, area.y, &text, style, x + width);
    if !choice.fetching {
        hits.add(drawn, Hit::FetchBranches);
    }
}

/// A branch: its icon and name, how it stands against its upstream, and
/// when its last commit was made; the current one says so.
pub fn row(
    row: Rect,
    place: BranchPlace,
    branch: &Branch,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let muted = ctx.theme.muted;
    let icons = ctx.theme.icons;
    let (icon, icon_style) = match place {
        BranchPlace::Current => (icons.branch, Style::new().fg(ctx.theme.accent)),
        BranchPlace::Recent => (icons.history, muted),
        BranchPlace::Local | BranchPlace::Remote => (icons.branch, muted),
    };
    put(buf, row.x + 2, row.y, icon, icon_style, row.right());
    let mut text = Row::new(row, row.x + 5, row.right().saturating_sub(2)).min_label(MIN_NAME);
    if place == BranchPlace::Current {
        text.column(buf, WHEN_WIDTH, "current", Style::new().fg(ctx.theme.accent), Align::Right);
    } else {
        let when = ago(ctx.now, u64::try_from(branch.time).unwrap_or(0));
        text.column(buf, WHEN_WIDTH, &when, muted, Align::Right);
    }
    let counts = if branch.gone {
        "gone".to_owned()
    } else {
        let mut counts = Vec::new();
        if branch.ahead > 0 {
            counts.push(format!("↑{}", branch.ahead));
        }
        if branch.behind > 0 {
            counts.push(format!("↓{}", branch.behind));
        }
        counts.join(" ")
    };
    text.column(buf, COUNTS_WIDTH, &counts, muted, Align::Right);
    // A remote's branch shows its remote quietly before its name.
    let name_style = if place == BranchPlace::Current {
        Style::new().add_modifier(Modifier::BOLD)
    } else {
        Style::new()
    };
    match branch.remote.as_deref() {
        Some(remote) => {
            let prefix = format!("{remote}/");
            let drawn = text.label(buf, &prefix, muted);
            let rest = Row::new(row, drawn.right(), text.label_end());
            rest.label(buf, branch.local_name(), name_style);
        }
        None => {
            text.label(buf, &branch.name, name_style);
        }
    }
}
