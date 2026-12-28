//! Text for display: shortened, measured, wrapped, paths, times, sizes
//! and numbers.

use std::path::Path;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Columns `text` takes on screen.
#[must_use]
pub fn text_width(text: &str) -> u16 {
    u16::try_from(text.width()).unwrap_or(u16::MAX)
}

/// Shortens text to `width` columns, ending with `…` if cut.
#[must_use]
pub fn truncate(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    for c in text.chars() {
        if out.width() + unicode_width::UnicodeWidthChar::width(c).unwrap_or(0) + 1 > width {
            break;
        }
        out.push(c);
    }
    out.push('…');
    out
}

/// A path with the home directory abbreviated as `~`.
#[must_use]
pub fn display_path(path: &Path) -> String {
    if let Some(home) = std::env::home_dir()
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() {
            "~".to_owned()
        } else {
            format!("~/{}", rest.display())
        };
    }
    path.display().to_string()
}

/// How long ago `then` was, shortly: "just now", "5 min ago", "2 d ago".
pub fn ago(now: u64, then: u64) -> String {
    let seconds = now.saturating_sub(then);
    let (count, unit) = match seconds {
        0..60 => return "just now".to_owned(),
        60..3_600 => (seconds / 60, "min"),
        3_600..86_400 => (seconds / 3_600, "h"),
        86_400..2_592_000 => (seconds / 86_400, "d"),
        2_592_000..31_536_000 => (seconds / 2_592_000, "mo"),
        _ => (seconds / 31_536_000, "y"),
    };
    format!("{count} {unit} ago")
}

/// A size like Claude Code's session list shows it: "812B", "534.9KB",
/// "1.1MB", "1.1GB".
pub fn file_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    let tenths = |unit: u64| (bytes * 10 + unit / 2) / unit;
    match bytes {
        0..KB => format!("{bytes}B"),
        KB..1_048_576 => {
            let tenths = tenths(KB);
            format!("{}.{}KB", tenths / 10, tenths % 10)
        }
        1_048_576..1_073_741_824 => {
            let tenths = tenths(KB * KB);
            format!("{}.{}MB", tenths / 10, tenths % 10)
        }
        _ => {
            let tenths = tenths(KB * KB * KB);
            format!("{}.{}GB", tenths / 10, tenths % 10)
        }
    }
}

/// `text` in lines of `width` columns at most: each of its lines broken
/// between words where it can be, a word longer than a line where it
/// must; a line's indent is kept on the lines it is broken into.
#[must_use]
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let indent: String = paragraph.chars().take_while(|c| *c == ' ').collect();
        let indent = if indent.len() * 2 > width { String::new() } else { indent };
        let mut line = String::new();
        let mut columns = 0;
        for c in paragraph.chars() {
            let c = if c.is_control() { ' ' } else { c };
            let w = c.width().unwrap_or(0);
            if columns + w > width {
                // Back to the last space after the indent, where there is one.
                let rest = match line.rfind(' ').filter(|at| *at >= indent.len().max(1)) {
                    Some(at) => {
                        let rest = line.split_off(at + 1);
                        line.truncate(line.trim_end().len());
                        rest
                    }
                    None => String::new(),
                };
                lines.push(std::mem::replace(&mut line, format!("{indent}{rest}")));
                columns = usize::from(text_width(&line));
                if c == ' ' && rest.is_empty() {
                    continue;
                }
            }
            line.push(c);
            columns += w;
        }
        lines.push(line);
    }
    lines
}

/// A number with separators: 190,480.
#[must_use]
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `text` cut to `width` columns, with an ellipsis where cut.
#[must_use]
pub fn fit(text: &str, width: u16) -> String {
    if text_width(text) <= width {
        return text.to_owned();
    }
    truncate(text, usize::from(width))
}

/// A duration, short: "36 ms", "1.2 s".
#[must_use]
pub fn took(millis: u64) -> String {
    if millis < 1000 {
        format!("{millis} ms")
    } else {
        #[expect(clippy::cast_precision_loss, reason = "a time, shown short")]
        let seconds = millis as f64 / 1000.0;
        format!("{seconds:.1} s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_between_words_and_keeps_the_indent() {
        assert_eq!(wrap("one two three four", 9), ["one two", "three", "four"]);
        assert_eq!(wrap("  one two three", 10), ["  one two", "  three"]);
        assert_eq!(wrap("abcdefghijkl", 8), ["abcdefgh", "ijkl"]);
        assert_eq!(wrap("a\nb", 8), ["a", "b"]);
    }

    #[test]
    fn numbers_have_separators() {
        assert_eq!(grouped(190_480), "190,480");
        assert_eq!(grouped(12), "12");
    }

    #[test]
    fn ages_are_short() {
        assert_eq!(ago(100, 90), "just now");
        assert_eq!(ago(4_000, 400), "1 h ago");
        assert_eq!(ago(200_000, 0), "2 d ago");
        assert_eq!(ago(10, 20), "just now");
    }

    #[test]
    fn sizes_read_like_claudes() {
        assert_eq!(file_size(812), "812B");
        assert_eq!(file_size(547_736), "534.9KB");
        assert_eq!(file_size(1_101_915), "1.1MB");
        assert_eq!(file_size(1_147_207_680), "1.1GB");
    }

    #[test]
    fn truncates_by_display_width() {
        assert_eq!(truncate("hello", 5), "hello");
        assert_eq!(truncate("hello world", 6), "hello…");
        assert_eq!(truncate("界界界", 4), "界…");
    }
}
