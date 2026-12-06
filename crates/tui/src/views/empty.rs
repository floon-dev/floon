//! What the main area shows while the active project has no terminal: the
//! project's folder, buttons to open one or start an agent, and the recent
//! sessions to continue. Each has a key; Enter opens a terminal.

use model::ProjectId;
use protocol::Command;
use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::{
    Row, ViewContext, ago, centered, display_path, fill_rounded, new_tab::NewTab, put, text_width,
    truncate,
};
use crate::hit::{Hit, HitMap};

/// Saved sessions offered at most.
const RECENT: usize = 5;
/// Widest the buttons get.
const WIDTH: u16 = 48;
const MESSAGE: &str = "No terminal open";
/// Rows above the buttons: the message, the folder, and a blank row.
const HEAD: u16 = 3;

/// The entries offered in an area, and their keys: as many recent sessions
/// as fit. Drawing and key handling build it from the same area, so that a
/// key never chooses an entry that is not shown.
#[derive(Debug)]
pub struct Starters<'a> {
    project: Option<ProjectId>,
    entries: Vec<(NewTab<'a>, Option<char>)>,
    /// How many of the entries are buttons, before the sessions.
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
        // The message, the folder and a blank row, each button and a blank
        // row, then a heading and the sessions.
        let fixed = usize::from(HEAD) + 2 * buttons;
        if usize::from(area.height) < fixed || area.width < 24 {
            return none;
        }
        let room = usize::from(area.height).saturating_sub(fixed + 1).min(RECENT);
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
    if starters.entries.is_empty() {
        return;
    }
    let recent = starters.entries.len() - starters.buttons;
    let rows = usize::from(HEAD) + 2 * starters.buttons + if recent > 0 { 1 + recent } else { 0 };
    let block = centered(area, WIDTH.min(area.width.saturating_sub(4)), clamp(rows));
    let middle = |text: &str| area.x + area.width.saturating_sub(text_width(text)) / 2;
    put(buf, middle(MESSAGE), block.y, MESSAGE, ctx.theme.muted, area.right());
    // Where new terminals start; said when it is gone, with a way to fix it.
    if let Some(project) = starters.project.and_then(|id| ctx.state.workspace.project(id)) {
        let folder = display_path(&project.root);
        let width = usize::from(area.width.saturating_sub(4));
        if ctx.state.folder_missing(project.id) {
            let text = truncate(&format!("{folder} is missing · Change folder…"), width);
            let style = Style::new().fg(ctx.theme.attention);
            let drawn = put(buf, middle(&text), block.y + 1, &text, style, area.right());
            hits.add(drawn, Hit::MissingFolder(project.id));
        } else {
            let text = truncate(&folder, width);
            put(buf, middle(&text), block.y + 1, &text, ctx.theme.secondary, area.right());
        }
    }

    let outside = ctx.theme.terminal_color();
    let mut y = block.y + HEAD;
    for (index, (entry, key)) in starters.entries.iter().enumerate() {
        let row = Rect { y, height: 1, ..block };
        let hit = Hit::Starter(index);
        let hovered = ctx.hovered(hit);
        let (icon, label) = entry.label(ctx.theme.icons);
        let (icon_style, details) = if let NewTab::Resume(session) = entry {
            // A list: filled only while hovered.
            if hovered {
                fill_rounded(buf, row, ctx.theme.hover, outside);
            }
            y += 1;
            (ctx.theme.muted, Some(ago(ctx.now, session.updated)))
        } else {
            // Buttons, a row apart; the heading of the list after them.
            let fill = if hovered { ctx.theme.active } else { ctx.theme.hover };
            fill_rounded(buf, row, fill, outside);
            y += 2;
            if index + 1 == starters.buttons && recent > 0 {
                put(buf, block.x + 2, y, "Recent sessions", ctx.theme.muted, block.right());
                y += 1;
            }
            let accent = !matches!(entry, NewTab::Terminal);
            (if accent { Style::new().fg(ctx.theme.accent) } else { Style::new() }, None)
        };
        put(buf, row.x + 2, row.y, icon, icon_style, row.right());
        let mut text = Row::new(row, row.x + 5, row.right().saturating_sub(2));
        // The key that chooses it, at the end.
        let key = match key {
            Some('\r') => Some("⏎".to_owned()),
            other => other.map(String::from),
        };
        if let Some(key) = key {
            text.detail(buf, &key, ctx.theme.muted);
        }
        if let Some(when) = details {
            text.detail(buf, &when, ctx.theme.muted);
        }
        text.label(buf, &label, Style::new());
        hits.add(row, hit);
    }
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
