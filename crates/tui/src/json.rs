//! JSON as text: its tokens, and the same text laid out on indented lines.
//!
//! It works on the text as stored, without reading it into values: keys
//! keep their order and numbers their digits, and a value cut short still
//! lays out as far as it goes.

use std::ops::Range;

/// Spaces per level of nesting.
const INDENT: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A string before a colon.
    Key,
    Text,
    Number,
    /// `true`, `false` and `null`.
    Literal,
    /// `{ } [ ] , :`
    Punctuation,
    /// What is not JSON.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: Kind,
    pub range: Range<usize>,
}

/// The tokens of `text`, without the space between them. A string not
/// closed runs to the end.
#[must_use]
pub fn tokens(text: &str) -> Vec<Token> {
    let bytes = text.as_bytes();
    let mut tokens: Vec<Token> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        let kind = match bytes[at] {
            b' ' | b'\t' | b'\n' | b'\r' => {
                at += 1;
                continue;
            }
            b'{' | b'}' | b'[' | b']' | b',' | b':' => {
                at += 1;
                Kind::Punctuation
            }
            b'"' => {
                at += 1;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                at = (at + 1).min(bytes.len());
                Kind::Text
            }
            b'-' | b'0'..=b'9' => {
                while at < bytes.len()
                    && matches!(bytes[at], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
                {
                    at += 1;
                }
                Kind::Number
            }
            _ => {
                while at < bytes.len() && bytes[at].is_ascii_alphanumeric() {
                    at += 1;
                }
                // Not a letter or digit either: the character alone.
                if at == start {
                    at += text[at..].chars().next().map_or(1, char::len_utf8);
                }
                match &text[start..at] {
                    "true" | "false" | "null" => Kind::Literal,
                    _ => Kind::Other,
                }
            }
        };
        if kind == Kind::Punctuation
            && bytes[start] == b':'
            && let Some(key) = tokens.last_mut().filter(|token| token.kind == Kind::Text)
        {
            key.kind = Kind::Key;
        }
        tokens.push(Token { kind, range: start..at });
    }
    tokens
}

/// Whether `text` is an object or an array of JSON, or the start of one.
#[must_use]
pub fn is_json(text: &str) -> bool {
    let trimmed = text.trim_start();
    (trimmed.starts_with('{') || trimmed.starts_with('['))
        && tokens(text).iter().all(|token| token.kind != Kind::Other)
}

/// Whether `text` is an object or an array of JSON, whole and without a
/// mistake: then its tokens are all there is to it.
#[must_use]
pub fn is_whole(text: &str) -> bool {
    text.trim_start().starts_with(['{', '['])
        && serde_json::from_str::<&serde_json::value::RawValue>(text).is_ok()
}

/// Whether a space follows the commas and the colons of JSON on one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spacing {
    comma: bool,
    colon: bool,
}

impl Spacing {
    /// As after the first of each in `text`.
    #[must_use]
    pub fn of(text: &str) -> Self {
        let tokens = tokens(text);
        let spaced = |mark: &str| {
            let after = tokens.iter().find(|token| &text[token.range.clone()] == mark);
            after.is_some_and(|token| text[token.range.end..].starts_with(' '))
        };
        Self { comma: spaced(","), colon: spaced(":") }
    }
}

/// The JSON `text` on one line, spaced by `spacing`.
#[must_use]
pub fn one_line(text: &str, spacing: Spacing) -> String {
    let mut line = String::with_capacity(text.len());
    for token in tokens(text) {
        let piece = &text[token.range];
        line.push_str(piece);
        if (piece == "," && spacing.comma) || (piece == ":" && spacing.colon) {
            line.push(' ');
        }
    }
    line
}

/// A line laid out: its indent and its pieces.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub indent: usize,
    pub pieces: Vec<(Kind, String)>,
    /// Whether it goes on the line before, broken where it was too long.
    pub continues: bool,
}

impl Line {
    #[must_use]
    pub fn new(indent: usize) -> Self {
        Self { indent, pieces: Vec::new(), continues: false }
    }

    fn continuing(indent: usize) -> Self {
        Self { continues: true, ..Self::new(indent) }
    }

    /// The line as text, indent included.
    #[must_use]
    pub fn text(&self) -> String {
        let pieces: String = self.pieces.iter().map(|(_, piece)| piece.as_str()).collect();
        format!("{}{pieces}", " ".repeat(self.indent))
    }
}

/// `text` on indented lines: a member or an item per line, empty objects
/// and arrays as `{}` and `[]`.
#[must_use]
pub fn format(text: &str) -> Vec<Line> {
    let tokens = tokens(text);
    let mut lines = vec![Line::new(0)];
    let mut depth = 0;
    let mut tokens = tokens.iter().peekable();
    while let Some(token) = tokens.next() {
        let piece = &text[token.range.clone()];
        let line = lines.last_mut().expect("a line");
        match (token.kind, piece) {
            (Kind::Punctuation, "{" | "[") => {
                let close = if piece == "{" { "}" } else { "]" };
                if tokens.peek().is_some_and(|next| &text[next.range.clone()] == close) {
                    tokens.next();
                    line.pieces.push((Kind::Punctuation, format!("{piece}{close}")));
                } else {
                    line.pieces.push((Kind::Punctuation, piece.to_owned()));
                    depth += 1;
                    lines.push(Line::new(depth * INDENT));
                }
            }
            (Kind::Punctuation, "}" | "]") => {
                depth = depth.saturating_sub(1);
                if line.pieces.is_empty() {
                    line.indent = depth * INDENT;
                } else {
                    lines.push(Line::new(depth * INDENT));
                }
                let line = lines.last_mut().expect("a line");
                line.pieces.push((Kind::Punctuation, piece.to_owned()));
            }
            (Kind::Punctuation, ",") => {
                line.pieces.push((Kind::Punctuation, ",".to_owned()));
                lines.push(Line::new(depth * INDENT));
            }
            (Kind::Punctuation, ":") => line.pieces.push((Kind::Punctuation, ": ".to_owned())),
            (kind, piece) => line.pieces.push((kind, piece.to_owned())),
        }
    }
    lines.retain(|line| !line.pieces.is_empty());
    lines
}

/// `lines` broken to rows of at most `width` columns; a row that goes on
/// a line is indented two more than the line.
#[must_use]
pub fn wrap(lines: &[Line], width: usize) -> Vec<Line> {
    let mut rows = Vec::new();
    for line in lines {
        let mut row = Line::new(line.indent);
        let mut used = line.indent;
        for (kind, piece) in &line.pieces {
            let mut rest = piece.as_str();
            while !rest.is_empty() {
                let room = width.saturating_sub(used).max(1);
                let (fits, after) = split_at_width(rest, room);
                if fits.is_empty() {
                    // Nothing fits after what is on the row: a new row.
                    let indent = (line.indent + INDENT).min(width / 2);
                    rows.push(std::mem::replace(&mut row, Line::continuing(indent)));
                    used = indent;
                    continue;
                }
                row.pieces.push((*kind, fits.to_owned()));
                used += usize::from(crate::views::text_width(fits));
                rest = after;
                if !rest.is_empty() {
                    let indent = (line.indent + INDENT).min(width / 2);
                    rows.push(std::mem::replace(&mut row, Line::continuing(indent)));
                    used = indent;
                }
            }
        }
        rows.push(row);
    }
    rows
}

/// Rows back as text: a line broken into rows is whole again.
#[must_use]
pub fn text(rows: &[Line]) -> String {
    let mut text = String::new();
    for (index, row) in rows.iter().enumerate() {
        if row.continues {
            text.extend(row.pieces.iter().map(|(_, piece)| piece.as_str()));
        } else {
            if index > 0 {
                text.push('\n');
            }
            text.push_str(&row.text());
        }
    }
    text
}

/// The start of `text` that fits in `width` columns, and the rest.
fn split_at_width(text: &str, width: usize) -> (&str, &str) {
    let mut used = 0;
    for (at, c) in text.char_indices() {
        let wide = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if used + wide > width {
            return text.split_at(at);
        }
        used += wide;
    }
    (text, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(lines: &[Line]) -> Vec<String> {
        lines.iter().map(Line::text).collect()
    }

    #[test]
    fn tells_keys_from_values() {
        use Kind::{Key, Literal, Number, Punctuation as P, Text};
        let text = r#"{"a": "b", "n": -1.5e3, "ok": true, "x": null}"#;
        let kinds: Vec<Kind> = tokens(text).iter().map(|token| token.kind).collect();
        assert_eq!(
            kinds,
            [P, Key, P, Text, P, Key, P, Number, P, Key, P, Literal, P, Key, P, Literal, P]
        );
        assert!(is_json(text));
        assert!(is_json(" [1, 2"), "cut short");
        assert!(!is_json("{name}"));
        assert!(!is_json("\"text\""));
    }

    #[test]
    fn lays_out_in_order_with_its_digits() {
        let text = r#"{"z": {"b": 1.10, "a": [1, {}, []]}, "e": {}, "s": "a,b:{c}"}"#;
        assert_eq!(
            texts(&format(text)),
            [
                "{",
                r#"  "z": {"#,
                r#"    "b": 1.10,"#,
                r#"    "a": ["#,
                "      1,",
                "      {},",
                "      []",
                "    ]",
                "  },",
                r#"  "e": {},"#,
                r#"  "s": "a,b:{c}""#,
                "}",
            ]
        );
    }

    #[test]
    fn a_value_cut_short_lays_out_as_far_as_it_goes() {
        assert_eq!(
            texts(&format(r#"{"a": [1, "unfinish"#)),
            ["{", r#"  "a": ["#, "    1,", r#"    "unfinish"#]
        );
    }

    #[test]
    fn long_lines_go_on_indented() {
        let lines = format(r#"{"key": "a long text value"}"#);
        assert_eq!(
            texts(&wrap(&lines, 16)),
            ["{", r#"  "key": "a long"#, r#"     text value""#, "}"]
        );
    }
}
