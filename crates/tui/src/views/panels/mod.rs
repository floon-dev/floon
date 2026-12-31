//! The sidebars: a card for each area, whose top border names its panels and
//! has the buttons of the one that shows; what is in it is drawn by
//! [`content`]. Below those on the
//! left are the agents waiting for the user, see [`super::inbox`].

pub mod content;
pub mod drag;
pub mod list;

use model::SidebarSide;
use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::{
    Button, ICON_BUTTON, ViewContext, buttons_before, card, fill_row, inbox, lines, panel_title,
    put, text_width, tools::ToolViews, truncate, wrap,
};
use crate::{
    geometry::{ScreenLayout, panel_content},
    hit::{Hit, HitMap, ShellButton},
    panels::{
        place::{INBOX_SIDE, PlacedArea, PlacedSidebar, Rail},
        tabs::{AROUND, SIGN, TabLine},
    },
};

/// The fewest columns of a name before the panel's own buttons give way.
const NAME_KEPT: u16 = 10;

/// Columns of the dot after a name, with the space before it.
const DOT: u16 = 2;

/// From one button to the next where the names need the room: an icon and a
/// space.
const CLOSE: u16 = 2;

/// Draws the sidebars of `layout`.
pub fn render(
    layout: &ScreenLayout,
    views: &mut ToolViews,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    for rail in &layout.rails {
        // All of it opens the sidebar; the sign points to where that comes.
        // It is the text font's: icon fonts set theirs off the middle of the
        // cell, which shows in so narrow a card.
        let hit = Hit::Shell(ShellButton::ToggleSidebar(rail.side));
        let sign = match rail.side {
            SidebarSide::Left => "›",
            SidebarSide::Right => "‹",
        };
        render_rail(rail, sign, ctx.hovered(hit), buf, ctx);
        hits.add(rail.area, hit);
        if rail.side == INBOX_SIDE {
            inbox::render_mark(rail.area, buf, ctx, hits);
        }
    }
    for sidebar in &layout.sidebars {
        // Below what is on them: the buttons, and the lists' scrollbars.
        let edges = edges(sidebar);
        for (hit, area, _) in &edges {
            hits.add(*area, *hit);
        }
        for area in &sidebar.areas {
            let is_first = area.id == sidebar.areas[0].id;
            render_area(area, is_first, views, buf, ctx, hits);
        }
        if sidebar.areas.is_empty() {
            render_empty(sidebar, buf, ctx, hits);
        }
        if let Some(area) = layout.inbox.filter(|_| sidebar.side == INBOX_SIDE) {
            inbox::render(&mut views.inbox, area, buf, ctx, hits);
        }
        for (hit, _, line) in edges {
            if ctx.hovered(hit) {
                lines::tint(buf, line, ctx.theme.border_active);
            }
        }
    }
}

/// What resizes a sidebar and its areas: each with where it is held, and the
/// line that lights up then, like the one between panes.
fn edges(sidebar: &PlacedSidebar) -> Vec<(Hit, Rect, Rect)> {
    // As high as the sidebar, with what is below its panels.
    let (card, edge) = (sidebar.card, sidebar.edge);
    let border = match sidebar.side {
        SidebarSide::Left => Rect { x: card.right().saturating_sub(1), width: 1, ..edge },
        SidebarSide::Right => Rect { x: card.x, width: 1, ..edge },
    };
    let side = (Hit::SidebarEdge(sidebar.side), border.union(sidebar.edge), border);
    let between = sidebar.areas.windows(2).map(|pair| {
        let upper = pair[0].card;
        let line = Rect { y: upper.bottom().saturating_sub(1), height: 1, ..upper };
        // With the line of the next one's title below it.
        (Hit::AreaEdge(pair[0].id), Rect { height: 2, ..line }, line)
    });
    [side].into_iter().chain(between).collect()
}

/// Draws the rail of a folded sidebar: a slim card with a sign half way
/// down, `lit` while it is pointed at.
fn render_rail(rail: &Rail, sign: &str, lit: bool, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    let area = rail.area;
    let border = if lit { ctx.theme.border_active } else { ctx.theme.border };
    card(buf, area, "", area.x, border, ctx.theme.heading);
    let style = if lit { Style::new().fg(ctx.theme.accent) } else { ctx.theme.button };
    let middle = area.y + area.height / 2;
    put(buf, area.x + 1, middle, sign, style, area.right().saturating_sub(1));
}

/// The button in the top right corner of a sidebar that folds it: it points
/// to the side it goes to.
fn fold_button(side: SidebarSide, ctx: &ViewContext<'_>) -> Button<'static> {
    let icons = ctx.theme.icons;
    let icon = match side {
        SidebarSide::Left => icons.scroll_back,
        SidebarSide::Right => icons.scroll_forward,
    };
    Button::new(icon, Hit::Shell(ShellButton::ToggleSidebar(side)), ctx)
}

/// Where the first of `count` buttons is on the top line of `card`, `step`
/// columns from one to the next. The last one is always in the same place.
fn first_button(card: Rect, count: usize, step: u16) -> u16 {
    let before = u16::try_from(count).unwrap_or(0).saturating_sub(1) * step;
    buttons_before(panel_content(card).right(), 1).saturating_sub(before)
}

/// Draws `buttons` at the end of the top line of `card`. The line ends before
/// them, as it does around the names: running from one to the next, it would
/// strike them through.
fn draw_buttons(
    buttons: &[Button<'_>],
    step: u16,
    card: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let first = first_button(card, buttons.len(), step);
    let end = first_button(card, 1, step) + ICON_BUTTON;
    let gap = " ".repeat(usize::from(end.saturating_sub(first)));
    put(buf, first, card.y, &gap, Style::new(), end);
    for (button, x) in buttons.iter().zip((first..).step_by(usize::from(step))) {
        button.draw(buf, x, card.y, ctx, hits);
    }
}

fn render_area(
    area: &PlacedArea,
    is_first: bool,
    views: &mut ToolViews,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let content = panel_content(area.card);
    let has_keys = views.focused_panel().as_ref() == Some(&area.panel);
    let border = if has_keys { ctx.theme.border_active } else { ctx.theme.border };
    card(buf, area.card, "", content.x, border, ctx.theme.tab);

    let mut buttons = content::buttons(&area.panel, views, ctx);
    buttons.extend(is_first.then(|| fold_button(area.id.side, ctx)));
    // Last in every area, so that these are below each other.
    buttons.push(Button::new(ctx.theme.icons.close, Hit::ClosePanel(area.id), ctx));
    let always = if is_first { 2 } else { 1 };
    let start = content.x.saturating_sub(1).max(area.card.x + 1);
    let names = TabNames::of(area, ctx);
    // The space behind the names is also the one before the first button.
    let room =
        |own: usize, step| (first_button(area.card, always + own, step) + 1).saturating_sub(start);
    // A tab without room would be forgotten: the buttons move together for
    // the names, and the panel's own give way, but for the last one, which
    // matters most.
    let own = buttons.len() - always;
    let ways = (0..=own).flat_map(|own| [(own, CLOSE), (own, ICON_BUTTON)]);
    let ways = ways.filter(|(own, step)| names.are_readable_in(room(*own, *step)));
    let best = ways.max_by_key(|(own, step)| {
        (*own > 0, names.fit(room(*own, *step)).shown.len(), *own, *step)
    });
    let (kept, step) = best.unwrap_or((0, CLOSE));
    buttons.drain(..own - kept);
    draw_buttons(&buttons, step, area.card, buf, ctx, hits);
    let row = Rect { x: start, width: room(kept, step), height: 1, ..area.card };
    names.render(row, area, buf, ctx, hits);

    // The scrollbar lies on the card's right border, like the terminals'
    // one beside them.
    let inner = crate::geometry::card_inner(area.card);
    let track = Rect { x: area.card.right().saturating_sub(1), width: 1, ..inner };
    content::render(area, (inner, track), views, buf, ctx, hits);
}

/// What the tabs of an area are called.
struct TabNames<'a> {
    titles: Vec<&'a str>,
    /// Which have something the user has not seen: a dot says so.
    news: Vec<bool>,
    /// The columns of each.
    widths: Vec<u16>,
    /// The one that shows.
    active: usize,
}

impl<'a> TabNames<'a> {
    fn of(area: &'a PlacedArea, ctx: &ViewContext<'a>) -> Self {
        let titles: Vec<_> = area.tabs.iter().map(|tab| ctx.panels().title(tab)).collect();
        let news: Vec<_> = area.tabs.iter().map(|tab| ctx.has_news(tab)).collect();
        let dot = |has: &bool| if *has { DOT } else { 0 };
        let widths = titles.iter().zip(&news);
        let widths = widths.map(|(title, has)| text_width(title) + dot(has)).collect();
        let active = area.tabs.iter().position(|tab| *tab == area.panel).unwrap_or(0);
        Self { titles, news, widths, active }
    }

    fn fit(&self, room: u16) -> TabLine {
        TabLine::fit(&self.widths, self.active, room)
    }

    /// Whether `room` columns have enough of the name of the one that shows,
    /// and what follows it.
    fn are_readable_in(&self, room: u16) -> bool {
        let name = self.widths.get(self.active).map_or(0, |name| *name.min(&NAME_KEPT));
        name + AROUND - 1 + text_width(&self.fit(room).more()) + SIGN <= room
    }

    /// Draws them in `row`: the one that shows like the title of other cards,
    /// the others quieter. Behind them is the sign of the list of all panels,
    /// with how many tabs are only there. One alone and the sign are one.
    fn render(
        &self,
        row: Rect,
        area: &PlacedArea,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) {
        let line = self.fit(row.width);
        let sign = format!("{}{} ", line.more(), ctx.theme.icons.expanded);
        let end = row.right().saturating_sub(text_width(&sign));
        let mut last = Rect { width: 0, ..row };
        for index in line.shown {
            let x = if last.width == 0 { row.x } else { last.right() + 1 };
            let room = usize::from(end.saturating_sub(x + AROUND - 1));
            let dot = usize::from(if self.news[index] { DOT } else { 0 });
            let name = truncate(self.titles[index], room.saturating_sub(dot));
            let style = if index == self.active { panel_title(ctx) } else { ctx.theme.tab };
            last = put(buf, x, row.y, &format!(" {name} {}", " ".repeat(dot)), style, end);
            if dot > 0 {
                let accent = Style::new().fg(ctx.theme.accent);
                put(buf, last.right().saturating_sub(DOT), row.y, "•", accent, end);
            }
            hits.add(last, Hit::PanelTab(area.id, index));
            if ctx.hovered(Hit::PanelTab(area.id, index)) {
                fill_row(buf, last, ctx.theme.hover);
            }
        }
        let is_alone = self.titles.len() == 1;
        let style = if is_alone { panel_title(ctx) } else { ctx.theme.tab };
        let sign = put(buf, last.right(), row.y, &sign, style, row.right());
        let (hit, sign) = if is_alone {
            (Hit::PanelTab(area.id, 0), last.union(sign))
        } else {
            // With the space before it, or it would be hard to hit.
            let x = sign.x.saturating_sub(1);
            (Hit::PanelList(area.id), Rect { x, width: sign.right() - x, ..sign })
        };
        hits.add(sign, hit);
        if ctx.hovered(hit) {
            fill_row(buf, sign, ctx.theme.hover);
        }
    }
}

/// What a sidebar without panels shows: how it gets one.
fn render_empty(
    sidebar: &PlacedSidebar,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let content = panel_content(sidebar.card);
    card(buf, sidebar.card, "", content.x, ctx.theme.border, ctx.theme.tab);
    draw_buttons(&[fold_button(sidebar.side, ctx)], ICON_BUTTON, sidebar.card, buf, ctx, hits);
    let mut centered = |text: &str, y: u16, style: Style| {
        let x = content.x + content.width.saturating_sub(text_width(text)) / 2;
        put(buf, x, y, text, style, content.right())
    };
    let rows = wrap("Nothing open here", usize::from(content.width));
    let height = u16::try_from(rows.len()).unwrap_or(0) + 2;
    let inner = crate::geometry::card_inner(sidebar.card);
    if inner.height < height {
        return;
    }
    let mut y = inner.y + (inner.height - height) / 2;
    for row in &rows {
        centered(row, y, ctx.theme.muted);
        y += 1;
    }
    let hit = Hit::OpenPanel(sidebar.side);
    let accent = ctx.theme.accent;
    let style = if ctx.hovered(hit) { ctx.theme.filled_hover(accent) } else { ctx.theme.selected };
    hits.add(centered(" Open a panel ", y + 1, style), hit);
}
