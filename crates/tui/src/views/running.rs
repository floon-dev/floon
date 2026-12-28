//! The programs that something would end, in the dialog that asks whether
//! to: quitting, closing a tab, removing a project. Each is named with
//! where it is, and leads there. The list follows what runs meanwhile.

use model::{PaneId, ProjectId, TabId};
use protocol::Snapshot;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{
    Align, Row, ViewContext, fill_rounded, lift_text, put, text_width,
    wording::{pane_place, status_text},
};
use crate::hit::{Hit, HitMap};

/// Most programs shown at once; the others scroll.
const MOST_ROWS: usize = 8;

/// Width for names and places.
pub const WIDTH: u16 = 60;

/// Where names start in a row: after the sign, which is wider than its cell
/// in some fonts, and a gap that still shows then.
const NAME: u16 = 3;

/// What ends the programs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// Quitting, which spares agents that wait: their sessions are restored.
    All,
    Tab(TabId),
    Project(ProjectId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    by: Ending,
    panes: Vec<PaneId>,
    /// The one the keys are on.
    pub lit: Option<PaneId>,
    /// The first one shown, unless the one lit is elsewhere.
    first: usize,
}

impl Running {
    /// What `by` would end now, if anything.
    #[must_use]
    pub fn find(by: Ending, state: &Snapshot<'_>) -> Option<Self> {
        let mut running = Self { by, panes: Vec::new(), lit: None, first: 0 };
        running.refresh(state);
        (!running.panes.is_empty()).then_some(running)
    }

    /// Takes what runs now. The keys stay on their program, or go to the
    /// one now in its place.
    pub fn refresh(&mut self, state: &Snapshot<'_>) {
        let at = self.lit_at();
        let ends = |project: &model::Project, tab: &model::Tab, pane: PaneId| match self.by {
            Ending::All => state.pane_interrupted_by_quit(pane),
            Ending::Tab(of) => tab.id == of && state.pane_busy(pane),
            Ending::Project(of) => project.id == of && state.pane_busy(pane),
        };
        let mut panes = Vec::new();
        for project in &state.workspace.projects {
            for tab in &project.tabs {
                let here = tab.panes().iter().map(|pane| pane.id);
                panes.extend(here.filter(|pane| ends(project, tab, *pane)));
            }
        }
        self.panes = panes;
        if self.lit_at().is_none() {
            let last = self.panes.len().checked_sub(1);
            self.lit = at.zip(last).map(|(at, last)| self.panes[at.min(last)]);
        }
    }

    fn lit_at(&self) -> Option<usize> {
        self.panes.iter().position(|pane| Some(*pane) == self.lit)
    }

    /// Goes to the next program, or the one before; up from the first one
    /// back to the dialog's button.
    pub fn step(&mut self, down: bool) {
        let to = match (self.lit_at(), down) {
            (None, true) => Some(0),
            (Some(at), true) => Some((at + 1).min(self.panes.len().saturating_sub(1))),
            (at, false) => at.and_then(|at| at.checked_sub(1)),
        };
        self.lit = to.and_then(|to| self.panes.get(to)).copied();
    }

    /// Scrolls the list; the keys leave it.
    pub fn scroll(&mut self, delta: isize) {
        self.lit = None;
        let most = self.panes.len().saturating_sub(MOST_ROWS);
        self.first = self.first.saturating_add_signed(delta).min(most);
    }

    /// Rows it takes: what it says, and the programs between blank ones.
    #[must_use]
    pub fn rows(&self) -> u16 {
        3 + u16::try_from(self.panes.len().min(MOST_ROWS)).unwrap_or(0)
    }

    /// The programs shown in `rows` rows.
    fn shown(&self, rows: usize) -> std::ops::Range<usize> {
        let mut first = self.first.min(self.panes.len().saturating_sub(rows));
        if let Some(lit) = self.lit_at() {
            first = first.clamp((lit + 1).saturating_sub(rows), lit);
        }
        first..(first + rows).min(self.panes.len())
    }

    /// A program's name as the list of projects has it: its tab's, unless
    /// others share that.
    fn label(pane: PaneId, state: &Snapshot<'_>) -> String {
        match state.workspace.find_pane(pane) {
            Some((_, tab, _)) if tab.panes().len() == 1 => state.tab_label(tab),
            _ => state.pane_label(pane),
        }
    }

    /// What is told of a program, besides its name: an agent's state, or
    /// what runs in a terminal with a name; and where it is.
    fn details(pane: PaneId, ctx: &ViewContext<'_>) -> [(String, Style); 2] {
        let status = ctx.state.pane_status(pane);
        let does = match ctx.state.pane_activity(pane) {
            Some(activity) if activity.agent.is_some() => {
                (status_text(status).to_owned(), ctx.status_symbol(status).1)
            }
            Some(activity) if activity.program != Self::label(pane, &ctx.state) => {
                (activity.program.clone(), ctx.theme.muted)
            }
            _ => (String::new(), ctx.theme.muted),
        };
        [does, (pane_place(&ctx.state, pane).unwrap_or_default(), ctx.theme.muted)]
    }

    /// The widths of the columns [`Self::details`] line up in.
    fn columns(&self, ctx: &ViewContext<'_>) -> [u16; 2] {
        let mut widths = [0; 2];
        for pane in &self.panes {
            for (width, (text, _)) in widths.iter_mut().zip(Self::details(*pane, ctx)) {
                *width = text_width(&text).clamp(*width, WIDTH / 3);
            }
        }
        widths
    }

    /// Draws it in `area`, which has fewer rows on a short screen.
    pub fn render(&self, area: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>, hits: &mut HitMap) {
        let says = still_running(self.panes.len());
        let mut heading = Row::new(area, area.x, area.right());
        if !self.panes.is_empty() {
            heading = heading.min_label(text_width(&says));
            let how = if self.lit.is_some() { "Enter to open" } else { "Click to open" };
            heading.detail(buf, how, ctx.theme.muted);
        }
        heading.label(buf, &says, Style::new());
        // On a short screen the blank row goes first.
        let above = if area.height < self.rows() { 1 } else { 2 };
        let shown = self.shown(usize::from(area.height.saturating_sub(above + 1)));
        let below = self.panes.len() - shown.end;
        let columns = self.columns(ctx);
        let mut y = area.y + above;
        for pane in &self.panes[shown] {
            let row = Rect { y, height: 1, ..area };
            self.render_program(*pane, columns, row, buf, ctx, hits);
            y += 1;
        }
        if below > 0 && y < area.bottom() {
            put(buf, area.x + NAME, y, &format!("{below} more"), ctx.theme.muted, area.right());
        }
    }

    fn render_program(
        &self,
        pane: PaneId,
        columns: [u16; 2],
        row: Rect,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) {
        let (hit, lit) = (Hit::Running(pane), self.lit == Some(pane));
        // What is marked reaches a column further than the text, which
        // stays in line with the rest of the dialog.
        let band = Rect { x: row.x.saturating_sub(1), width: row.width + 2, ..row };
        if lit {
            fill_rounded(buf, band, ctx.theme.highlight, ctx.theme.surface_color());
        } else if ctx.hovered(hit) {
            fill_rounded(buf, band, ctx.theme.hover, ctx.theme.surface_color());
        }
        hits.add(band, hit);
        let (symbol, style) = ctx.status_symbol(ctx.state.pane_status(pane));
        put(buf, row.x, row.y, symbol, style, row.right());
        let mut text = Row::new(row, row.x + NAME, row.right());
        let [does, place] = Self::details(pane, ctx);
        // Places end in line, and so do the numbers of their tabs.
        let details = [(place, Align::Right), (does, Align::Left)];
        for (width, ((detail, style), align)) in columns.into_iter().rev().zip(details) {
            if width > 0 {
                text.column(buf, width, &detail, style, align);
            }
        }
        text.label(buf, &Self::label(pane, &ctx.state), Style::new().add_modifier(Modifier::BOLD));
        if lit {
            lift_text(buf, band, ctx.theme.highlight);
        }
    }
}

/// "1 program is still running", "3 programs are …".
fn still_running(count: usize) -> String {
    match count {
        0 => "Nothing is running any more".into(),
        1 => "1 program is still running".into(),
        _ => format!("{count} programs are still running"),
    }
}
