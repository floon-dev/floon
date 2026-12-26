//! What views read while drawing.

use std::time::{SystemTime, UNIX_EPOCH};

use client::ScreenSource;
use model::Target;
use protocol::{Snapshot, Status};
use ratatui::{buffer::Buffer, style::Style};

use super::{Row, plugin_view::tone_style};

use crate::{
    hit::Hit,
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
    pub fn marks(&self, at: Option<Target>, row: &mut Row, buf: &mut Buffer) {
        for mark in self.plugins.marks(at) {
            row.detail(buf, &mark.text, tone_style(mark.tone, self));
        }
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
