//! What a table's tab and a console's tab share: the frame drawn in
//! place of the terminals, the rule under the toolbar, the footer with
//! their keys, rows and database, and what they ask of the interface.

use model::ProjectColor;
use protocol::DatabaseConnection;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};
use sql::TokenKind;

use super::{
    ViewContext, card, grid::GridOutcome, pill, pill_width, put, text_width, truncate, widen,
};
use crate::hit::{Hit, HitMap, SheetHit};

/// How SQL's words of `kind` are coloured, wherever SQL shows; none for
/// those in the text's own colour.
#[must_use]
pub fn sql_style(kind: TokenKind, ctx: &ViewContext<'_>) -> Option<Style> {
    let colour = |color| Style::new().fg(ctx.theme.project_color(color));
    Some(match kind {
        TokenKind::Keyword => colour(ProjectColor::Orange),
        TokenKind::Text => colour(ProjectColor::Green),
        TokenKind::Number => colour(ProjectColor::Cyan),
        TokenKind::Parameter | TokenKind::Quoted => colour(ProjectColor::Violet),
        TokenKind::Comment => ctx.theme.muted.add_modifier(Modifier::ITALIC),
        TokenKind::Word | TokenKind::Semicolon | TokenKind::Symbol => return None,
    })
}

/// What a key, a click or an answer in a sheet asks of the interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SheetOutcome {
    None,
    Copy(String),
    /// To say in passing, as why a value can't be edited.
    Note(String),
    /// To allow changes to its database, or only reading.
    SetWritable(bool),
    /// The database asks before it runs this: agreed, the sheet is given
    /// [`SheetAction::Confirmed`](crate::actions::SheetAction).
    Confirm(String),
    /// The statements submitting would run, written in `dialect`, to show
    /// first.
    Preview {
        statements: Vec<String>,
        dialect: sql::Dialect,
    },
    /// To open the rows of `table` where `filter` holds.
    Follow {
        table: String,
        filter: String,
    },
}

impl From<GridOutcome> for SheetOutcome {
    fn from(outcome: GridOutcome) -> Self {
        match outcome {
            GridOutcome::Copy(text) => Self::Copy(text),
            GridOutcome::Note(text) => Self::Note(text),
            // The sheet does what these ask.
            GridOutcome::None
            | GridOutcome::Sorted
            | GridOutcome::Submit
            | GridOutcome::Follow { .. } => Self::None,
        }
    }
}

/// Whether `database` may be changed, at `(x, y)`: a button that toggles
/// it, `short` by its icon alone. Returns where it is.
pub fn access(
    database: &DatabaseConnection,
    (x, y): (u16, u16),
    end: u16,
    short: bool,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Rect {
    let hit = Hit::Sheet(SheetHit::Access);
    let label = access_label(database, short, ctx);
    let style =
        if database.writable { Style::new().fg(ctx.theme.attention) } else { ctx.theme.muted };
    let style = if ctx.hovered(hit) { ctx.theme.hover } else { style };
    let area = put(buf, x, y, &label, style, end);
    hits.add(area, hit);
    area
}

/// What [`access`] says; `short`, by its icon alone.
#[must_use]
pub fn access_label(database: &DatabaseConnection, short: bool, ctx: &ViewContext<'_>) -> String {
    let icons = ctx.theme.icons;
    match (database.writable, short) {
        (true, false) => format!(" {} Changes allowed ", icons.edit),
        (true, true) => format!(" {} ", icons.edit),
        (false, false) => format!(" {} Read only ", icons.lock),
        (false, true) => format!(" {} ", icons.lock),
    }
}

/// The parts of a sheet's frame.
#[derive(Debug, Clone, Copy)]
pub struct SheetFrame {
    /// Its first row, over the rule.
    pub toolbar: Rect,
    /// Between the rule and the footer, a column kept for the scrollbar.
    pub body: Rect,
    pub footer: Rect,
}

/// Draws the frame of a sheet in `tab_card`, and the rule under its
/// toolbar; its parts, if there is room for a sheet.
pub fn frame(
    tab_card: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<SheetFrame> {
    let main = tab_sheet(tab_card, buf, ctx, hits)?;
    rule(tab_card, main.y + 1, ctx.theme.border, buf);
    let footer = Rect { y: main.bottom() - 1, height: 1, ..main };
    let body = Rect {
        y: main.y + 2,
        height: footer.y.saturating_sub(main.y + 2),
        width: main.width.saturating_sub(1),
        ..main
    };
    Some(SheetFrame { toolbar: Rect { height: 1, ..main }, body, footer })
}

/// A line across `tab_card` at `y`, inside its frame, which stays whole.
pub fn rule(tab_card: Rect, y: u16, style: Style, buf: &mut Buffer) {
    for x in tab_card.x + 1..tab_card.right().saturating_sub(1) {
        buf[(x, y)].set_symbol("─").set_style(style);
    }
}

/// The footer: `keys` on the left, which rows show and `status` on the
/// right, and the database after them. Returns where it says which rows.
pub fn footer(
    database: &DatabaseConnection,
    position: &str,
    keys: &[(&str, &str)],
    status: Option<(&str, Style)>,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Rect {
    let mut area = database_label(database, area, buf, ctx);
    // A production database stands out.
    if database.production {
        let label = "PRODUCTION";
        let x = area.right().saturating_sub(pill_width(label) + 1);
        pill(buf, x, area.y, label, ctx.theme.tint(ctx.theme.danger), area.right());
        area.width = x.saturating_sub(area.x + 1);
    }
    keys_and_position(position, area, keys, status, buf, ctx)
}

/// A table's or a console's tab whose database is not there to show:
/// `message` says why, in the middle of the card.
pub fn waiting_sheet(
    tab_card: Rect,
    message: &str,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some(main) = tab_sheet(tab_card, buf, ctx, hits) else { return };
    let width = text_width(message).min(main.width);
    let x = main.x + (main.width - width) / 2;
    put(buf, x, main.y + main.height / 2, message, ctx.theme.muted, main.right());
}

/// Draws the frame of a sheet shown in a tab in place of the terminals,
/// as a table, a console or what a plugin shows, lit as a focused
/// terminal's is; returns what
/// is inside, if there is room for a sheet.
pub fn tab_sheet(
    tab_card: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Rect> {
    use ratatui::widgets::{Clear, Widget};
    // Over the terminals, drawn beneath.
    Clear.render(tab_card, buf);
    let background = ctx.theme.background();
    widen(buf, tab_card, background);
    if let Some(background) = background {
        buf.set_style(tab_card, Style::new().bg(background));
    }
    card(buf, tab_card, "", 0, ctx.focus_frame(), Style::new());
    hits.add(tab_card, Hit::Overlay);
    let main = crate::geometry::card_inner(tab_card);
    (main.height >= 8 && main.width >= 30).then_some(main)
}

/// The database a table or console is of, at the right of its footer
/// `area`: what it is, its name and where it is, as much as fits in a
/// third. Returns the rest of the footer.
fn database_label(
    database: &DatabaseConnection,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Rect {
    let icon = ctx.theme.icons.database;
    let kind = database.kind.name();
    let detail = Some(database.detail.as_str()).filter(|detail| !detail.is_empty());
    // `◎ MySQL · shop 127.0.0.1`: what it is goes first, then where, then
    // the name is cut short.
    let width = |kind: Option<&str>, name: &str, detail: Option<&str>| {
        text_width(icon)
            + 1
            + kind.map_or(0, |kind| text_width(kind) + 3)
            + text_width(name)
            + detail.map_or(0, |detail| text_width(detail) + 1)
    };
    let room = area.width / 3;
    let name = &database.name;
    let fitting = [(Some(kind), detail), (None, detail), (None, None)]
        .into_iter()
        .find(|(kind, detail)| width(*kind, name, *detail) <= room);
    let (kind, name, detail) = if let Some((kind, detail)) = fitting {
        (kind, name.clone(), detail)
    } else {
        let fits = usize::from(room.saturating_sub(text_width(icon) + 1));
        if fits < 4 {
            return area;
        }
        (None, truncate(name, fits), None)
    };
    let right = area.right().saturating_sub(1);
    let start = right.saturating_sub(width(kind, &name, detail));
    let text = ctx.theme.secondary;
    let mut x = put(buf, start, area.y, icon, Style::new().fg(ctx.theme.accent), right).right() + 1;
    if let Some(kind) = kind {
        x = put(buf, x, area.y, kind, text, right).right();
        x = put(buf, x, area.y, " · ", ctx.theme.muted, right).right();
    }
    x = put(buf, x, area.y, &name, text, right).right();
    if let Some(detail) = detail {
        put(buf, x + 1, area.y, detail, ctx.theme.muted, right);
    }
    Rect { width: start.saturating_sub(area.x + 2), ..area }
}

/// The keys on the left of `area`, each brighter than what it does, and
/// which rows show on the right, before `status` if there is one.
fn keys_and_position(
    position: &str,
    area: Rect,
    keys: &[(&str, &str)],
    status: Option<(&str, Style)>,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Rect {
    let right = area.right().saturating_sub(1);
    let width = text_width(position);
    // At the right, before the status if there is one.
    let end = match status {
        Some((text, style)) => {
            let x = right.saturating_sub(text_width(text));
            put(buf, x, area.y, text, style, right);
            if position.is_empty() { x } else { x.saturating_sub(3) }
        }
        None => right,
    };
    let position_x = end.saturating_sub(width);
    let counts = ctx.hovered(Hit::Sheet(SheetHit::Count));
    let style = if counts { ctx.theme.hover } else { ctx.theme.secondary };
    let shown = put(buf, position_x, area.y, position, style, right);
    let end = position_x.saturating_sub(2);
    let mut x = area.x + 1;
    for (key, label) in keys {
        let width = text_width(key) + 1 + text_width(label);
        if x + width > end {
            break;
        }
        x = put(buf, x, area.y, key, Style::new().add_modifier(Modifier::BOLD), end).right() + 1;
        x = put(buf, x, area.y, label, ctx.theme.muted, end).right() + 3;
    }
    shown
}
