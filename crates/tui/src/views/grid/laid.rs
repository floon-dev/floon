//! JSON stored on one line, laid out on indented lines to edit it. What
//! is set is one line again, spaced as it was: only what was typed
//! changes in the database.

use std::ops::Range;

use ratatui::style::Style;

use crate::{
    json::{self, Spacing, Token},
    views::{ViewContext, value_view},
    widgets::CodeEditor,
};

/// The JSON an editor of its own was opened with.
#[derive(Debug)]
pub(in crate::views) struct Laid {
    stored: String,
    /// The same, as the editor got it.
    shown: String,
    spacing: Spacing,
    now: Now,
}

/// What is told of the text as it is now: worked out again only when it
/// changes.
#[derive(Debug, Default)]
struct Now {
    version: Option<u64>,
    tokens: Vec<Token>,
    valid: bool,
    length: usize,
}

impl Laid {
    /// `text` laid out, if it is JSON on one line that takes several.
    pub fn new(text: &str) -> Option<Self> {
        if text.contains(['\n', '\r']) || !json::is_whole(text) {
            return None;
        }
        let lines = json::format(text);
        (lines.len() > 1).then(|| Self {
            stored: text.to_owned(),
            shown: json::text(&lines),
            spacing: Spacing::of(text),
            now: Now::default(),
        })
    }

    /// The editor of it, at its start.
    pub fn editor(&self) -> CodeEditor {
        let mut editor = CodeEditor::exact(&self.shown);
        editor.place_at(0);
        editor
    }

    /// What to store for `text`, as the editor has it: as typed where it
    /// is no longer JSON.
    pub fn stored(&self, text: String) -> String {
        if text == self.shown {
            return self.stored.clone();
        }
        if json::is_whole(&text) { json::one_line(&text, self.spacing) } else { text }
    }

    /// Reads `text` again, the editor's at `version`.
    pub fn read(&mut self, version: u64, text: &str) {
        if self.now.version != Some(version) {
            self.now = Now {
                version: Some(version),
                tokens: json::tokens(text),
                valid: json::is_whole(text),
                length: self.stored(text.to_owned()).chars().count(),
            };
        }
    }

    /// Whether what was read last is JSON.
    pub fn valid(&self) -> bool {
        self.now.valid
    }

    /// How many characters would be stored of what was read last.
    pub fn length(&self) -> usize {
        self.now.length
    }

    /// The colours of what was read last.
    pub fn styles(&self, ctx: &ViewContext<'_>) -> Vec<(Range<usize>, Style)> {
        let tokens = self.now.tokens.iter();
        tokens.map(|token| (token.range.clone(), value_view::json_style(token.kind, ctx))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_json_on_one_line_that_takes_several_is_laid_out() {
        assert!(Laid::new(r#"[{"cols": 2}]"#).is_some());
        for text in ["", "12", "[]", "{ }", "[1 2]", r#"{"a": "#, "{name}", "[1,\n2]"] {
            assert!(Laid::new(text).is_none(), "{text}");
        }
    }

    #[test]
    fn what_is_set_is_one_line_spaced_as_it_was() {
        let spaced = Laid::new(r#"{"a": [1.10, 2], "b": "x, y: z"}"#).expect("laid out");
        let typed = spaced.shown.replace("1.10", "1.20");
        assert_eq!(spaced.stored(typed), r#"{"a": [1.20, 2], "b": "x, y: z"}"#);
        let tight = Laid::new(r#"{"a":[1,2],"b":{}}"#).expect("laid out");
        let typed = tight.shown.replace('2', "3");
        assert_eq!(tight.stored(typed), r#"{"a":[1,3],"b":{}}"#);
    }

    #[test]
    fn untouched_it_is_as_stored_and_broken_it_is_as_typed() {
        let odd = r#"{ "a":1,  "b": 2 }"#;
        let laid = Laid::new(odd).expect("laid out");
        assert_eq!(laid.stored(laid.shown.clone()), odd);
        let broken = laid.shown.replace('}', "");
        assert_eq!(laid.stored(broken.clone()), broken);
    }
}
