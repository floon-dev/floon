//! What can be done anywhere in a plugin's view, at its bottom: each on a
//! line with its key.
//!
//! ```text
//! ──────────────────────────────────
//!  Send 2 lines to an agent Alt+Enter
//!  Turn into tasks             Ctrl+T
//! ```

use crossterm::event::KeyEvent;
use protocol::{PluginBlock, PluginContent, PluginKey};
use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::{ViewContext, fill_rounded, put, text_width, truncate};
use crate::{
    hit::{Hit, HitMap, PluginHit},
    keys::{KeyBinding, label},
    views::plugin_view::PluginArea,
    widgets::{Lines, ProseEditor, TaskStep},
};

/// Stands for the lines chosen in a title.
const LINES: &str = "{lines}";
/// The fewest lines the view keeps above them.
const KEPT: u16 = 5;

/// What a line at the bottom does.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Does {
    Key(PluginKey),
    /// The next step of the tasks chosen. That is this window's own.
    Task,
}

#[derive(Debug, Default)]
pub(super) struct ViewKeys(Vec<(Option<KeyBinding>, Does)>);

impl ViewKeys {
    pub(super) fn of(content: &PluginContent) -> Self {
        let PluginContent::Blocks(blocks) = content else { return Self::default() };
        let mut all = Vec::new();
        for block in blocks {
            if let PluginBlock::Keys { keys } = block {
                let binding = |key: &PluginKey| KeyBinding::parse(&key.key).ok().flatten();
                all.extend(keys.iter().map(|key| (binding(key), Does::Key(key.clone()))));
            }
        }
        if blocks.iter().any(|block| matches!(block, PluginBlock::Editor(text) if text.markdown)) {
            all.push((None, Does::Task));
        }
        Self(all)
    }

    /// The line `key` is of. The one of tasks is for the text to take.
    pub(super) fn pressed(&self, key: &KeyEvent) -> Option<usize> {
        self.0.iter().position(|(binding, _)| binding.is_some_and(|binding| binding.matches(key)))
    }

    pub(super) fn get(&self, index: usize) -> Option<&Does> {
        self.0.get(index).map(|(_, does)| does)
    }

    /// What each line says, with its key.
    pub(super) fn titles(&self, text: Option<&ProseEditor>) -> Vec<(String, String)> {
        let title = |(_, does): &(_, Does)| match does {
            Does::Key(key) => (titled(&key.title, text), label(&key.key)),
            Does::Task => (task_title(text).to_owned(), "Ctrl+T".to_owned()),
        };
        self.0.iter().map(title).collect()
    }

    /// Draws them at the bottom of `area` where that has the room; returns
    /// what is left of it.
    pub(super) fn render(
        &self,
        text: Option<&ProseEditor>,
        at: PluginArea,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) -> Rect {
        let area = at.area;
        let rows = u16::try_from(self.0.len()).unwrap_or(0) + 1;
        if self.0.is_empty() || area.height < rows + KEPT {
            return area;
        }
        let left = Rect { height: area.height - rows, ..area };
        // As wide as the text above it.
        let line = "─".repeat(area.width.saturating_sub(2).into());
        put(buf, area.x + 1, left.bottom(), &line, ctx.theme.border, area.right());
        for (index, (title, key)) in self.titles(text).into_iter().enumerate() {
            let y = left.bottom() + 1 + u16::try_from(index).unwrap_or(0);
            let row = Rect { y, height: 1, ..area };
            let hit = Hit::Plugin(at.spot, PluginHit::Key(index));
            if ctx.hovered(hit) {
                fill_rounded(buf, row, ctx.theme.hover, at.outside(ctx));
            }
            hits.add(row, hit);
            let start = row.right().saturating_sub(text_width(&key) + 1);
            let room = usize::from(start.saturating_sub(row.x + 2));
            put(buf, row.x + 1, y, &truncate(&title, room), Style::new(), start);
            put(buf, start, y, &key, ctx.theme.muted, row.right());
        }
        left
    }
}

/// A key's title, with the lines of `text` it is about.
pub(super) fn titled(title: &str, text: Option<&ProseEditor>) -> String {
    title.replace(
        LINES,
        &match text.map(ProseEditor::chosen_lines) {
            Some(Lines::Some(count)) => format!("{count} lines"),
            Some(Lines::All) => "all of it".to_owned(),
            Some(Lines::One) | None => "this line".to_owned(),
        },
    )
}

/// Whether it is about lines of the view's text.
pub(super) fn is_of_lines(key: &PluginKey) -> bool {
    key.title.contains(LINES)
}

fn task_title(text: Option<&ProseEditor>) -> &'static str {
    let several = text.is_some_and(|text| text.chosen_lines() != Lines::One);
    match (text.and_then(ProseEditor::task_step), several) {
        (Some(TaskStep::Tick), _) => "Check",
        (Some(TaskStep::Untick), _) => "Uncheck",
        (_, false) => "Turn into a task",
        (_, true) => "Turn into tasks",
    }
}
