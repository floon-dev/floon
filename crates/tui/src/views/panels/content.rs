//! What each panel is in this interface: its icon, the buttons of its own,
//! and how it is drawn. A new one of floon's own has its place here; those
//! of plugins are all alike.

use model::Panel;
use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::super::{
    Button, ViewContext, changes, database, files,
    plugin_view::{self, PluginArea},
    sidebar,
    tools::{ToolViews, waits},
};
use crate::{
    hit::{DatabaseHit, GitButton, Hit, HitMap, PluginSpot},
    panels::place::PlacedArea,
};

/// The buttons only this panel has, the ones to give up first in front.
pub(super) fn buttons(
    panel: &Panel,
    views: &ToolViews,
    ctx: &ViewContext<'_>,
) -> Vec<Button<'static>> {
    let icons = ctx.theme.icons;
    match panel {
        Panel::Projects => sidebar::buttons(ctx).to_vec(),
        Panel::Files => vec![Button::new(icons.collapse_all, Hit::ResetFolders, ctx)],
        Panel::Git => {
            // Folding every group: folds while any is open, else unfolds.
            let fold = if views.changes.any_expanded() {
                Button::new(icons.collapse_all, Hit::ExpandChanges(false), ctx)
            } else {
                Button::new(icons.expand_all, Hit::ExpandChanges(true), ctx)
            };
            // Grouping by folder: lit while on.
            let by_folder = views.changes.by_folder();
            let mut group = Button::new(icons.folders, Hit::GroupChanges(!by_folder), ctx);
            if by_folder {
                group = group.idle(Style::new().fg(ctx.theme.accent));
            }
            let history = Button::new(icons.history, Hit::GitButton(GitButton::History), ctx);
            let history = views.changes.repository().map(|_| history);
            history.into_iter().chain([group, fold]).collect()
        }
        Panel::Database => vec![
            Button::new(icons.sync, Hit::Database(DatabaseHit::Refresh), ctx),
            Button::new(icons.add, Hit::Database(DatabaseHit::Add), ctx),
        ],
        Panel::Plugin(_) => Vec::new(),
    }
}

/// Draws what `area` shows into its frame, `inner`; a list has its scrollbar
/// on `track`.
pub(super) fn render(
    area: &PlacedArea,
    (inner, track): (Rect, Rect),
    views: &mut ToolViews,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    match &area.panel {
        Panel::Projects => sidebar::render(inner, &mut views.projects, buf, ctx, hits),
        Panel::Files => files::render(&mut views.files, inner, track, buf, ctx, hits),
        Panel::Git => changes::render(&mut views.changes, inner, track, buf, ctx, hits),
        Panel::Database => database::render(&mut views.database, inner, track, buf, ctx, hits),
        Panel::Plugin(view) => {
            // Until floon said which plugins there are, it is loading.
            let plugin = ctx.panels().plugin(view).map(|(plugin, _)| plugin);
            let waits = if ctx.plugins.served { waits(plugin) } else { None };
            let focused = views.plugins.focused.as_ref() == Some(view);
            let spot = PluginSpot::Panel(area.id);
            if let Some(viewer) = views.plugins.viewer(spot) {
                let at = PluginArea { spot, area: inner, track, focused };
                plugin_view::render(viewer, at, waits.as_deref(), buf, ctx, hits);
            }
        }
    }
}
