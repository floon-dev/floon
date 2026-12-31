//! The text the user writes in a plugin's view, such as a note.
//!
//! What they type shows at once. The plugin is told after that, one change at
//! a time and then the latest, each with what the text said before: so it
//! never falls behind, and notices if it changed the text itself meanwhile.
//! Then both changes are brought together here, and it is told again.

use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use protocol::PluginEditor;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{ViewContext, list_scrollbar};
use crate::{
    hit::{Hit, HitMap, PluginHit},
    views::plugin_view::PluginArea,
    widgets::{ProseDrawn, ProseEditor, ProseLook, ProseStyle},
};

/// A change to tell the plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextChange {
    /// The text it is of, by the plugin's name for it.
    pub id: String,
    pub action: String,
    pub before: String,
    pub text: String,
}

/// What came of telling it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    Taken,
    /// The text was no longer what the change is one of.
    Stale,
    Failed,
}

#[derive(Debug)]
pub(super) struct ViewText {
    pub editor: ProseEditor,
    /// What the plugin says of it. Its text is only what it was.
    of: PluginEditor,
    /// What both have: the plugin, and the user before they typed on.
    agreed: String,
    /// The version of the text that is all told.
    settled: u64,
    /// What the plugin is being told.
    asked: Option<String>,
    /// What the plugin said meanwhile.
    newer: Option<String>,
    /// The version there is no use in telling again.
    stuck: Option<u64>,
    /// The version whose lines marked as new still are.
    unseen: u64,
}

impl ViewText {
    pub(super) fn new(of: &PluginEditor) -> Self {
        let mut editor = ProseEditor::new(&of.text, of.markdown);
        // One goes on where it ends.
        editor.key(KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL));
        let version = editor.version();
        Self {
            editor,
            of: PluginEditor { text: String::new(), ..of.clone() },
            agreed: of.text.clone(),
            settled: version,
            asked: None,
            newer: None,
            stuck: None,
            unseen: version,
        }
    }

    pub(super) fn id(&self) -> &str {
        &self.of.id
    }

    /// What Esc does.
    pub(super) fn leave(&self) -> Option<&str> {
        self.of.leave.as_deref()
    }

    /// The plugin says this now.
    pub(super) fn show(&mut self, of: &PluginEditor) {
        let was_seen = self.editor.version() != self.unseen;
        let same_new = self.of.new == of.new;
        self.of = PluginEditor { text: String::new(), ..of.clone() };
        if self.asked.is_some() {
            self.newer = Some(of.text.clone());
        } else {
            self.stuck = None;
            self.take(&of.text);
        }
        // Lines it said were new before the user typed are not any more.
        if !(was_seen && same_new) {
            self.unseen = self.editor.version();
        }
    }

    /// Takes over what the plugin has, with what the user changed since.
    fn take(&mut self, theirs: &str) {
        if theirs == self.agreed {
            return;
        }
        let settled = self.is_settled();
        self.editor.take(&self.agreed, theirs);
        theirs.clone_into(&mut self.agreed);
        if settled {
            self.settled = self.editor.version();
        }
    }

    /// Whether the plugin has all the user wrote.
    pub(super) fn is_settled(&self) -> bool {
        self.asked.is_none() && self.editor.version() == self.settled
    }

    /// What to tell the plugin now, if there is something.
    pub(super) fn change(&mut self) -> Option<TextChange> {
        let version = self.editor.version();
        if self.is_settled() || self.asked.is_some() || self.stuck == Some(version) {
            return None;
        }
        let text = self.editor.text();
        if text == self.agreed {
            self.settled = version;
            return None;
        }
        self.settled = version;
        self.asked = Some(text.clone());
        let (id, action) = (self.of.id.clone(), self.of.action.clone());
        Some(TextChange { id, action, before: self.agreed.clone(), text })
    }

    /// Has what could not be told be told again.
    pub(super) fn retry(&mut self) {
        self.stuck = None;
    }

    /// The plugin was told.
    pub(super) fn told(&mut self, told: Told) {
        let Some(asked) = self.asked.take() else { return };
        let newer = self.newer.take();
        if told == Told::Taken {
            let before = std::mem::replace(&mut self.agreed, asked);
            // It may have said once more what it had before.
            if let Some(newer) = newer.filter(|newer| *newer != before) {
                self.take(&newer);
            }
            return;
        }
        // The user's text is still to be told.
        self.settled = u64::MAX;
        self.stuck = Some(self.editor.version());
        if let Some(newer) = newer.filter(|newer| *newer != self.agreed) {
            self.take(&newer);
            self.stuck = None;
        }
    }

    /// Draws the text in `area`; returns where the cursor and what can be
    /// clicked are.
    #[expect(clippy::too_many_arguments, reason = "where it is, how it is and what draws it")]
    pub(super) fn render(
        &mut self,
        area: Rect,
        track: Rect,
        marked: Option<Range<usize>>,
        at: PluginArea,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) -> ProseDrawn {
        hits.add(area, Hit::Plugin(at.spot, PluginHit::Text));
        let new: &[usize] = if self.editor.version() == self.unseen { &self.of.new } else { &[] };
        let hint = self.of.hint.as_deref().unwrap_or_default();
        let look = ProseLook { new, marked, hint };
        let inner = Rect { x: area.x + 1, width: area.width.saturating_sub(2), ..area };
        let drawn = self.editor.render(inner, track, buf, &style(ctx), &look);
        for (area, line) in &drawn.boxes {
            hits.add(*area, Hit::Plugin(at.spot, PluginHit::Box(*line)));
        }
        for (area, line, index) in &drawn.links {
            hits.add(*area, Hit::Plugin(at.spot, PluginHit::Link(*line, *index)));
        }
        let scrollbar = Hit::Plugin(at.spot, PluginHit::Scrollbar);
        list_scrollbar(&self.editor.scroll, self.editor.total(), scrollbar, buf, ctx, hits);
        drawn
    }
}

fn style(ctx: &ViewContext<'_>) -> ProseStyle {
    let accent = Style::new().fg(ctx.theme.accent);
    ProseStyle {
        text: Style::new(),
        title: Style::new().add_modifier(Modifier::BOLD),
        link: accent.add_modifier(Modifier::UNDERLINED),
        quiet: ctx.theme.muted,
        ticked: Style::new().fg(ctx.theme.busy),
        new: accent,
        selection: ctx.theme.selection,
        // Softer than what is chosen in the menu about it.
        marked: ctx.theme.highlight_dim,
        // As those of the files to commit.
        boxes: ["☐", "☑"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> PluginEditor {
        let (id, action) = ("1".to_owned(), "a".to_owned());
        PluginEditor { id, action, text: text.into(), markdown: true, ..PluginEditor::default() }
    }

    fn typed(text: &mut ViewText, what: &str) {
        for c in what.chars() {
            text.editor.key(KeyEvent::from(KeyCode::Char(c)));
        }
    }

    fn asks(text: &mut ViewText) -> Option<(String, String)> {
        text.change().map(|change| (change.before, change.text))
    }

    fn pair(before: &str, text: &str) -> (String, String) {
        (before.into(), text.into())
    }

    #[test]
    fn it_tells_one_change_at_a_time_and_then_the_latest() {
        let mut text = ViewText::new(&said("a"));
        assert_eq!((text.is_settled(), asks(&mut text)), (true, None));
        typed(&mut text, "b");
        assert_eq!(asks(&mut text), Some(pair("a", "ab")));
        typed(&mut text, "c");
        typed(&mut text, "d");
        assert_eq!(asks(&mut text), None);
        // What it says for the change, and once more what it had before.
        text.show(&said("a"));
        text.told(Told::Taken);
        assert_eq!(asks(&mut text), Some(pair("ab", "abcd")));
        text.show(&said("abcd"));
        text.told(Told::Taken);
        assert!(text.is_settled());
        assert_eq!((text.editor.text().as_str(), asks(&mut text)), ("abcd", None));
        typed(&mut text, "x");
        text.editor.key(KeyEvent::from(KeyCode::Backspace));
        assert_eq!((asks(&mut text), text.is_settled()), (None, true), "as it was");
    }

    #[test]
    fn both_changes_stay_whichever_comes_first() {
        // It changed the text before it heard of the user's change.
        let mut text = ViewText::new(&said("a"));
        typed(&mut text, "b");
        assert_eq!(asks(&mut text), Some(pair("a", "ab")));
        text.show(&said("a\nnew"));
        text.told(Told::Stale);
        assert_eq!(text.editor.text(), "ab\nnew");
        assert_eq!(asks(&mut text), Some(pair("a\nnew", "ab\nnew")));
        text.told(Told::Taken);
        assert!(text.is_settled());
        // What it has comes only after it said so.
        typed(&mut text, "c");
        assert!(asks(&mut text).is_some());
        text.told(Told::Stale);
        assert_eq!(asks(&mut text), None, "it would only say the same");
        text.show(&said("ab\nnew\nmore"));
        assert_eq!(asks(&mut text), Some(pair("ab\nnew\nmore", "abc\nnew\nmore")));
        text.show(&said("abc\nnew\nmore\nlast"));
        text.told(Told::Taken);
        assert_eq!(text.editor.text(), "abc\nnew\nmore\nlast");
        assert!(text.is_settled() && asks(&mut text).is_none());
    }

    #[test]
    fn what_could_not_be_told_is_told_with_the_next_key() {
        let mut text = ViewText::new(&said("a"));
        typed(&mut text, "b");
        assert!(asks(&mut text).is_some());
        text.told(Told::Failed);
        assert_eq!((asks(&mut text), text.is_settled()), (None, false));
        typed(&mut text, "c");
        assert_eq!(asks(&mut text), Some(pair("a", "abc")));
    }
}
