//! The branches in the picker: a row per branch, the picker's title, and
//! the button that fetches the remotes.

use protocol::{Branch, BranchPlace};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{Align, Row, ViewContext, ago, picker::BranchChoice, put, text_width};
use crate::hit::{Hit, HitMap};

/// Columns of the counts ("↑12 ↓3") and of the time ("59 min ago").
const COUNTS_WIDTH: u16 = 8;
const WHEN_WIDTH: u16 = 10;
/// Columns the name keeps before the other columns give way.
const MIN_NAME: u16 = 16;

/// The picker's title, naming the repository.
#[must_use]
pub fn title(choice: &BranchChoice) -> String {
    let path = &choice.repository;
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
    format!("Switch branch · {name}")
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
