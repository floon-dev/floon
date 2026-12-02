//! Text for display: shortened, measured, paths, times and sizes.

use std::path::Path;

use unicode_width::UnicodeWidthStr;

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
/// "1.1MB".
pub fn file_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    let tenths = |unit: u64| (bytes * 10 + unit / 2) / unit;
    match bytes {
        0..KB => format!("{bytes}B"),
        KB..1_048_576 => {
            let tenths = tenths(KB);
            format!("{}.{}KB", tenths / 10, tenths % 10)
        }
        _ => {
            let tenths = tenths(KB * KB);
            format!("{}.{}MB", tenths / 10, tenths % 10)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }

    #[test]
    fn truncates_by_display_width() {
        assert_eq!(truncate("hello", 5), "hello");
        assert_eq!(truncate("hello world", 6), "hello…");
        assert_eq!(truncate("界界界", 4), "界…");
    }
}
