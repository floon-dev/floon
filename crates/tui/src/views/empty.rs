//! What the main area shows while the active project has no terminal:
//! the project and its folder, a button to open a terminal, the agents to
//! start and the recent sessions to continue, a short list each. Every
//! entry has a key; Enter opens a terminal.

use model::{Project, ProjectId};
use protocol::Command;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{
    Row, ViewContext, ago, centered, display_path, fill_rounded, new_tab::NewTab, put,
    sidebar::badge,
};
use crate::hit::{Hit, HitMap};

/// Saved sessions offered at most.
const RECENT: usize = 5;
/// Widest the block gets.
const WIDTH: u16 = 56;
/// Rows of the head: the project, its folder, a blank row, the terminal
/// button.
const HEAD: usize = 4;
/// Rows a list adds besides its entries: a blank row and its heading.
const LIST: usize = 2;
/// Where text starts in a row, after its icon.
const TEXT: u16 = 5;

/// The entries offered in an area, and their keys: as many recent sessions
/// as fit. Drawing and key handling build it from the same area, so that a
/// key never chooses an entry that is not shown.
#[derive(Debug)]
pub struct Starters<'a> {
    project: Option<ProjectId>,
    entries: Vec<(NewTab<'a>, Option<char>)>,
    /// How many of the entries are the terminal and the agents, before
    /// the sessions.
    buttons: usize,
}

impl<'a> Starters<'a> {
    /// The starters of the active project in `area`; none where there is
    /// no active project or no room.
    #[must_use]
    pub fn new(area: Rect, ctx: &ViewContext<'a>) -> Self {
        let none = Self { project: None, entries: Vec::new(), buttons: 0 };
        let Some(project) = ctx.state.active_project().map(|p| p.id) else { return none };
        let starts = NewTab::starts(&ctx.state);
        let buttons = starts.len();
        let agents = buttons - 1;
        let fixed = HEAD + if agents > 0 { LIST + agents } else { 0 };
        if usize::from(area.height) < fixed || area.width < 24 {
            return none;
        }
        let room = usize::from(area.height).saturating_sub(fixed + LIST).min(RECENT);
        let recent = ctx.state.resumable(project).take(room).map(NewTab::Resume);
        let mut digits = '1'..='9';
        let mut taken = Vec::new();
        let entries = starts
            .into_iter()
            .chain(recent)
            .map(|entry| {
                let key = match entry {
                    NewTab::Terminal => Some('\r'),
                    NewTab::Agent(agent) => free_letter(agent.name(), &mut taken),
                    NewTab::Resume(_) => digits.next(),
                };
                (entry, key)
            })
            .collect();
        Self { project: Some(project), entries, buttons }
    }

    /// What choosing the entry at `index` does.
    #[must_use]
    pub fn command(&self, index: usize) -> Option<Command> {
        let project = self.project?;
        self.entries.get(index).map(|(entry, _)| entry.command(project))
    }

    /// What typing `key` does: Enter is `'\r'`.
    #[must_use]
    pub fn command_for_key(&self, key: char) -> Option<Command> {
        let index = self.entries.iter().position(|(_, k)| *k == Some(key))?;
        self.command(index)
    }
}

/// Draws the starters in `area`.
pub fn render(
    starters: &Starters<'_>,
    area: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let Some(project) = starters.project.and_then(|id| ctx.state.workspace.project(id)) else {
        return;
    };
    let agents = starters.buttons - 1;
    let recent = starters.entries.len() - starters.buttons;
    let list = |entries: usize| if entries > 0 { LIST + entries } else { 0 };
    let rows = HEAD + list(agents) + list(recent);
    let block = centered(area, WIDTH.min(area.width.saturating_sub(4)), clamp(rows));
    head(project, block, buf, ctx, hits);

    let mut y = block.y + 3;
    for (index, (entry, key)) in starters.entries.iter().enumerate() {
        // A heading above the first agent and the first session.
        let heading = match entry {
            NewTab::Agent(_) if index == 1 => Some("Start an agent"),
            NewTab::Resume(_) if index == starters.buttons => Some("Continue a session"),
            _ => None,
        };
        if let Some(heading) = heading {
            y += 1;
            let text = heading.to_uppercase();
            put(buf, block.x + 2, y, &text, ctx.theme.heading, block.right());
            y += 1;
        }
        entry_row(*entry, *key, Rect { y, height: 1, ..block }, index, buf, ctx, hits);
        y += 1;
    }
}

/// The project's badge and name, and below them its folder, or that the
/// folder is gone, which a click on it changes.
fn head(
    project: &Project,
    block: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let (badge, style) = badge(project, ctx);
    put(buf, block.x + 1, block.y, &badge, style, block.right());
    let name = Style::new().add_modifier(Modifier::BOLD);
    put(buf, block.x + TEXT, block.y, &project.name, name, block.right());
    let folder = display_path(&project.root);
    let y = block.y + 1;
    if ctx.state.folder_missing(project.id) {
        let text = format!("{folder} is missing · Change folder…");
        let style = Style::new().fg(ctx.theme.attention);
        let drawn = put(buf, block.x + TEXT, y, &text, style, block.right());
        hits.add(drawn, Hit::MissingFolder(project.id));
    } else {
        put(buf, block.x + TEXT, y, &folder, ctx.theme.muted, block.right());
    }
}

/// One entry: the terminal as a button, filled; agents and sessions as
/// rows of a list, filled while hovered. Its key at the end.
fn entry_row(
    entry: NewTab<'_>,
    key: Option<char>,
    row: Rect,
    index: usize,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let hit = Hit::Starter(index);
    let hovered = ctx.hovered(hit);
    let outside = ctx.theme.terminal_color();
    let button = matches!(entry, NewTab::Terminal);
    if button {
        let fill = if hovered { ctx.theme.active } else { ctx.theme.hover };
        fill_rounded(buf, row, fill, outside);
    } else if hovered {
        fill_rounded(buf, row, ctx.theme.hover, outside);
    }
    let (icon, label) = match entry {
        // The agent's name is enough under its heading.
        NewTab::Agent(agent) => (ctx.theme.icons.add, agent.name().to_owned()),
        other => other.label(ctx.theme.icons),
    };
    let icon_style = match entry {
        NewTab::Terminal => Style::new(),
        NewTab::Agent(_) => Style::new().fg(ctx.theme.accent),
        NewTab::Resume(_) => ctx.theme.muted,
    };
    put(buf, row.x + 2, row.y, icon, icon_style, row.right());
    let mut text = Row::new(row, row.x + TEXT, row.right().saturating_sub(2));
    let key = match key {
        Some('\r') => Some("⏎".to_owned()),
        other => other.map(String::from),
    };
    if let Some(key) = key {
        text.detail(buf, &key, ctx.theme.muted);
    }
    if let NewTab::Resume(session) = entry {
        text.detail(buf, &ago(ctx.now, session.updated), ctx.theme.muted);
    }
    text.label(buf, &label, Style::new());
    hits.add(row, hit);
}

/// The first letter of `name` that no other entry uses: "Claude Code" gets
/// "c", then "Codex" gets "o".
fn free_letter(name: &str, taken: &mut Vec<char>) -> Option<char> {
    let letter = name
        .chars()
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_lowercase())
        .find(|c| !taken.contains(c))?;
    taken.push(letter);
    Some(letter)
}

fn clamp(rows: usize) -> u16 {
    u16::try_from(rows).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_get_different_keys() {
        let mut taken = Vec::new();
        let keys: Vec<_> = ["Claude Code", "Codex", "Copilot", "Cursor Agent", "Amp"]
            .iter()
            .map(|name| free_letter(name, &mut taken))
            .collect();
        assert_eq!(keys, [Some('c'), Some('o'), Some('p'), Some('u'), Some('a')]);
        assert_eq!(free_letter("Ca", &mut taken), None);
    }
}
