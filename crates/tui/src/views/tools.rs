//! The tools panel: a card whose top border holds a tab per tool, and the
//! active tool inside it: Files, Git and Database.

use model::{PanelKind, Tool};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
};

use super::{
    Button, ViewContext, buttons_before, card, changes, database, files, panel_title, put,
    text_width,
};
use crate::{
    geometry::{PanelArea, panel_content},
    hit::{DatabaseHit, GitButton, Hit, HitMap},
    widgets::ListScroll,
};

/// The state of each tool in this interface.
#[derive(Debug, Default)]
pub struct ToolViews {
    pub files: files::FileBrowser,
    pub changes: changes::ChangesView,
    pub database: database::DatabaseView,
}

impl ToolViews {
    /// Whether a tool has the keys instead of the terminal.
    #[must_use]
    pub fn focused(&self) -> bool {
        self.files.focused || self.changes.focused || self.database.focused
    }

    /// Gives the keys to `tool`, or back to the terminal.
    pub fn focus(&mut self, tool: Option<Tool>) {
        self.files.focused = tool == Some(Tool::Files);
        self.changes.focused = tool == Some(Tool::Git);
        self.database.focused = tool == Some(Tool::Database);
        if !self.changes.focused {
            self.changes.part = changes::Part::List;
        }
        if !self.files.focused {
            self.files.search.active = false;
        }
        if !self.database.focused {
            self.database.filtering = false;
        }
    }

    /// The list `tool` shows: how it is scrolled, and how many rows it has.
    pub fn list(&mut self, tool: Tool) -> (&mut ListScroll, usize) {
        match tool {
            Tool::Files => self.files.list(),
            Tool::Git => (&mut self.changes.scroll, self.changes.list.rows.len()),
            Tool::Database => {
                let rows = self.database.len();
                (&mut self.database.scroll, rows)
            }
        }
    }

    /// Where a text cursor shows, while a tool's field has the keys.
    #[must_use]
    pub fn cursor(&self) -> Option<Position> {
        let database = self.database.cursor.filter(|_| self.database.focused);
        self.files
            .search
            .cursor
            .filter(|_| self.files.focused)
            .or(database)
            .or(self.changes.text_cursor())
    }
}

/// The name of a tool, as its tab shows it; `short` where the tabs have
/// little room.
#[must_use]
pub fn tool_name(tool: Tool, short: bool) -> &'static str {
    match tool {
        Tool::Files => "Files",
        Tool::Git => "Git",
        Tool::Database if short => "DB",
        Tool::Database => "Database",
    }
}

/// Columns the tabs take, a column apart.
fn tabs_width(short: bool) -> u16 {
    Tool::ALL.iter().map(|tool| text_width(tool_name(*tool, short)) + 3).sum()
}

pub fn render(
    panel: &PanelArea,
    views: &mut ToolViews,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let active = ctx.state.view.tool();
    let content = panel_content(panel.card);
    card(buf, panel.card, "", content.x, ctx.theme.border, ctx.theme.heading);
    // The tabs, on the top border where other cards have their title: the
    // active one like those titles, the others quieter, lighting up on
    // hover.
    // The git panel's history button, where there is a repository and
    // room for it.
    let history =
        active == Tool::Git && panel.card.width > 22 && views.changes.repository().is_some();
    let icons_after = match active {
        Tool::Git if history => 3,
        Tool::Database => 3,
        _ => 2,
    };
    let right = content.right().saturating_sub(icons_after * super::ICON_BUTTON);
    let mut x = content.x.saturating_sub(1).max(panel.card.x + 1);
    let short = x + tabs_width(false) > right + 1;
    for tool in Tool::ALL {
        let label = format!(" {} ", tool_name(tool, short).to_uppercase());
        if x + text_width(&label) > right {
            break;
        }
        let hit = Hit::Tool(tool);
        let style = if tool == active {
            panel_title(ctx)
        } else if ctx.hovered(hit) {
            ctx.theme.heading.patch(ctx.theme.secondary)
        } else {
            ctx.theme.heading
        };
        let mut area = put(buf, x, panel.card.y, &label, style, right);
        // Behind the Git tab, while another tool is open: the commits to
        // update with and to push, as the Git tool's branch shows them.
        if tool == Tool::Git && tool != active {
            let (behind, ahead) = views.changes.commits_to_sync();
            let counts = [(behind, '↓', ctx.theme.accent), (ahead, '↑', ctx.theme.busy)];
            for (count, arrow, color) in counts.into_iter().filter(|(count, ..)| *count > 0) {
                let text = format!("{arrow}{count} ");
                let drawn =
                    put(buf, area.right(), panel.card.y, &text, Style::new().fg(color), right);
                area.width = drawn.right().saturating_sub(area.x);
            }
        }
        hits.add(area, hit);
        x = area.right() + 1;
    }
    // The scrollbar lies on the card's right border, like the terminals'
    // one beside them.
    let track = Rect { x: panel.card.right().saturating_sub(1), width: 1, ..panel.inner };
    let hide = super::panels::hide_button(panel.side, PanelKind::Tools, ctx);
    hide.draw(buf, buttons_before(content.right(), 1), panel.card.y, ctx, hits);
    // The tool's own button before it.
    let before_hide = content.right().saturating_sub(super::ICON_BUTTON);
    match active {
        Tool::Files => {
            if panel.card.width > 16 {
                let button = Button::new(ctx.theme.icons.collapse_all, Hit::ResetFolders, ctx);
                button.draw(buf, buttons_before(before_hide, 1), panel.card.y, ctx, hits);
            }
            files::render(&mut views.files, panel.inner, track, buf, ctx, hits);
        }
        Tool::Git => {
            // Folding every group: folds while any is open, else unfolds.
            if panel.card.width > 16 {
                let icons = ctx.theme.icons;
                let button = if views.changes.any_expanded() {
                    Button::new(icons.collapse_all, Hit::ExpandChanges(false), ctx)
                } else {
                    Button::new(icons.expand_all, Hit::ExpandChanges(true), ctx)
                };
                button.draw(buf, buttons_before(before_hide, 1), panel.card.y, ctx, hits);
                // Grouping by folder: lit while on.
                let by_folder = views.changes.by_folder();
                let mut button = Button::new(icons.folders, Hit::GroupChanges(!by_folder), ctx);
                if by_folder {
                    button = button.idle(Style::new().fg(ctx.theme.accent));
                }
                button.draw(buf, buttons_before(before_hide, 2), panel.card.y, ctx, hits);
            }
            if history {
                let button =
                    Button::new(ctx.theme.icons.history, Hit::GitButton(GitButton::History), ctx);
                button.draw(buf, buttons_before(before_hide, 3), panel.card.y, ctx, hits);
            }
            changes::render(&mut views.changes, panel.inner, track, buf, ctx, hits);
        }
        Tool::Database => {
            if panel.card.width > 16 {
                let icons = ctx.theme.icons;
                let add = Button::new(icons.add, Hit::Database(DatabaseHit::Add), ctx);
                add.draw(buf, buttons_before(before_hide, 1), panel.card.y, ctx, hits);
                let refresh = Button::new(icons.sync, Hit::Database(DatabaseHit::Refresh), ctx);
                refresh.draw(buf, buttons_before(before_hide, 2), panel.card.y, ctx, hits);
            }
            database::render(&mut views.database, panel.inner, track, buf, ctx, hits);
        }
    }
}
