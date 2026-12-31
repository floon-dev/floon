//! What views read while drawing.

use std::time::{SystemTime, UNIX_EPOCH};

use client::ScreenSource;
use model::{Panel, Target};
use protocol::{PluginMark, PluginTone, Snapshot, Status};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{
    Row,
    plugin_view::{sign, tone_style},
    put, text_width,
};

use crate::{
    hit::{Hit, HitMap},
    panels::SeenPanels,
    selection::Selection,
    sharing::Sharing,
    theme::{Theme, symbols},
};

/// Everything views read while drawing: the engine's state and the
/// interface's own.
#[derive(Clone, Copy)]
pub struct ViewContext<'a> {
    /// What the engine published.
    pub state: Snapshot<'a>,
    pub screens: &'a dyn ScreenSource,
    pub theme: Theme,
    pub hover: Option<Hit>,
    pub selection: Option<&'a Selection>,
    /// Keyboard input goes to a dialog instead of the focused pane.
    pub modal: bool,
    /// Current frame of the spinner shown for working agents.
    pub spinner: &'static str,
    /// How bright what breathes is now, from 0 to 1.
    pub glow: f32,
    /// Seconds since the Unix epoch, for "5 min ago".
    pub now: u64,
    /// Who is in the shared sessions, and what they ask.
    pub sharing: &'a Sharing,
    /// The sessions others share with the user.
    pub guest: &'a protocol::Visits,
    /// The session shared with the user that shows, if one does.
    pub visiting: Option<model::PaneId>,
    /// What syncs, and the versions synced elsewhere.
    pub sync: &'a protocol::SyncState,
    pub plugins: &'a protocol::Plugins,
    /// The keys of their commands.
    pub plugin_keys: &'a crate::plugin_keys::PluginKeys,
}

/// Seconds since the Unix epoch.
#[must_use]
pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl<'a> ViewContext<'a> {
    /// The panels of the sidebars.
    #[must_use]
    pub fn panels(&self) -> SeenPanels<'a> {
        SeenPanels { workspace: self.state.workspace, view: self.state.view, plugins: self.plugins }
    }
}

impl ViewContext<'_> {
    #[must_use]
    pub fn hovered(&self, hit: Hit) -> bool {
        self.hover == Some(hit)
    }

    /// A git branch with its icon.
    #[must_use]
    pub fn branch_label(&self, branch: &str) -> String {
        format!("{} {branch}", self.theme.icons.branch)
    }

    /// The icon of a table's, a console's or a plugin's tab; none for
    /// terminals.
    #[must_use]
    pub fn sheet_icon(&self, tab: &model::Tab) -> Option<&'static str> {
        let icons = self.theme.icons;
        let page = tab.page().map(|_| icons.plugin);
        let of = |sheet: &model::Sheet| {
            if sheet.table.is_some() { icons.table } else { icons.console }
        };
        tab.sheet().map(of).or(page)
    }

    /// Draws what plugins say about `at`, as the details of a row that
    /// have room.
    pub fn marks(&self, at: Target, row: &mut Row, buf: &mut Buffer, hits: &mut HitMap) {
        for (index, mark) in self.plugins.marks(Some(at)) {
            // Signs are wider than their column in some fonts, and what is
            // drawn differently beside them, such as a row's end, cuts them.
            let text =
                if mark.sign { format!("{} ", sign(mark.tone, self)) } else { mark.text.clone() };
            let Some(area) = row.detail(buf, &text, self.mark_style(index, mark)) else { continue };
            // A sign alone is small to point at: the gap before it counts.
            let area = if mark.sign {
                Rect { x: area.x.saturating_sub(1), width: area.width + 1, ..area }
            } else {
                area
            };
            if mark.sign || mark.panel.is_some() {
                hits.add(area, Hit::PluginMark(index));
            }
        }
    }

    /// Whether the plugin whose panel it is says there that something is new.
    #[must_use]
    pub fn has_news(&self, panel: &Panel) -> bool {
        let project = self.state.active_project().map(|project| project.id);
        panel
            .plugin()
            .zip(project)
            .is_some_and(|(view, project)| self.plugins.panel_marks(view, project).next().is_some())
    }

    /// Whether the pointer is on a mark of `at`, which is part of its row.
    #[must_use]
    pub fn mark_hovered(&self, at: Target) -> bool {
        self.plugins.marks(Some(at)).any(|(index, _)| self.hovered(Hit::PluginMark(index)))
    }

    /// How the mark at `index` of them all is drawn, lit under the pointer.
    pub fn mark_style(&self, index: usize, mark: &PluginMark) -> Style {
        let style = tone_style(mark.tone, self);
        if self.hovered(Hit::PluginMark(index)) {
            style.add_modifier(Modifier::BOLD)
        } else {
            style
        }
    }

    /// The signs of what plugins say about `commit`, from `x` on in line
    /// `y`: each takes clicks, and tells more when pointed at. With
    /// `texts`, also what they say, where there is room and it is not just
    /// that all is well. Gives where they end.
    #[expect(clippy::too_many_arguments, reason = "where and what to draw")]
    pub fn commit_marks(
        &self,
        commit: &str,
        texts: bool,
        mut x: u16,
        y: u16,
        right: u16,
        buf: &mut Buffer,
        hits: &mut HitMap,
    ) -> u16 {
        for (index, mark) in self.plugins.commit_marks(commit) {
            if x >= right {
                break;
            }
            let style = self.mark_style(index, mark);
            let mut end = put(buf, x, y, sign(mark.tone, self), style, right).right();
            if texts && mark.tone != PluginTone::Good && end + 1 + text_width(&mark.text) <= right {
                end = put(buf, end + 1, y, &mark.text, style, right).right();
            }
            hits.add(Rect::new(x, y, end - x, 1), Hit::PluginMark(index));
            x = end + 1;
        }
        x
    }

    /// Symbol and style showing a status at a glance; nothing for an idle
    /// shell, so only panes with something going on stand out.
    #[must_use]
    pub fn status_symbol(&self, status: Status) -> (&'static str, Style) {
        match status {
            Status::Idle => ("", self.theme.muted),
            Status::Ready => (symbols::DOT, self.theme.muted),
            Status::Running => (symbols::DOT, Style::new().fg(self.theme.busy)),
            Status::Working => (self.spinner, Style::new().fg(self.theme.accent)),
            Status::NeedsInput => (symbols::DOT, Style::new().fg(self.theme.attention)),
        }
    }

    /// The frame of what has the focus: the focused pane and its tab, in
    /// the active project's color, so tab, terminal and sidebar match.
    #[must_use]
    pub fn focus_frame(&self) -> Style {
        self.state.active_project().map_or(self.theme.border_active, |p| {
            Style::new().fg(self.theme.project_color(p.color))
        })
    }
}
