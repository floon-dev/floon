//! The outer terminal's window and the desktop: the title, notifications,
//! and opening files in their apps.
//!
//! Both are escape sequences written straight to the terminal. Terminals
//! that do not know a sequence ignore it. Inside tmux, notifications are
//! wrapped so tmux passes them on to the terminal around it.

use std::io::{Write, stdout};

/// Whether the interface runs over SSH, where the outer terminal is on
/// another machine: its clipboard is not this one's, and every byte drawn
/// crosses the network.
#[must_use]
pub fn over_ssh() -> bool {
    ["SSH_CONNECTION", "SSH_TTY"].iter().any(|name| std::env::var_os(name).is_some())
}

/// Notification sequences; terminals understand different ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Protocol {
    /// `OSC 9`: `iTerm2`, `WezTerm`, Ghostty.
    Osc9,
    /// `OSC 99`: kitty.
    Osc99,
    /// `OSC 777`: VTE terminals (GNOME Terminal, Ptyxis, Tilix), foot, Ghostty.
    Osc777,
}

impl Protocol {
    fn detect() -> Self {
        let var = |name: &str| std::env::var(name).unwrap_or_default();
        if std::env::var_os("KITTY_WINDOW_ID").is_some() || var("TERM").contains("kitty") {
            return Self::Osc99;
        }
        match var("TERM_PROGRAM").as_str() {
            "iTerm.app" | "WezTerm" | "ghostty" => Self::Osc9,
            _ => Self::Osc777,
        }
    }

    fn sequence(self, title: &str, body: &str) -> String {
        let (title, body) = (clean(title), clean(body));
        match self {
            Self::Osc9 => format!("\x1b]9;{title}: {body}\x1b\\"),
            Self::Osc99 => format!("\x1b]99;i=1:d=0;{title}\x1b\\\x1b]99;i=1:p=body;{body}\x1b\\"),
            Self::Osc777 => format!("\x1b]777;notify;{title};{body}\x1b\\"),
        }
    }
}

/// Text without control characters or the `;` that separates fields.
fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).map(|c| if c == ';' { ',' } else { c }).collect()
}

/// Wraps a sequence for tmux, which passes it to the outer terminal.
fn passthrough(sequence: &str) -> String {
    if std::env::var_os("TMUX").is_none() {
        return sequence.to_owned();
    }
    format!("\x1bPtmux;{}\x1b\\", sequence.replace('\x1b', "\x1b\x1b"))
}

/// Writes an escape sequence for the outer terminal, past the frame.
/// Every such sequence goes through here; tests write nothing.
pub fn write_outer(sequence: &str) -> std::io::Result<()> {
    if cfg!(test) {
        return Ok(());
    }
    let mut out = stdout().lock();
    out.write_all(sequence.as_bytes())?;
    out.flush()
}

fn write(sequence: &str) {
    // Best effort: a terminal that cannot take it simply shows nothing.
    let _ = write_outer(sequence);
}

/// Shows a desktop notification: through the desktop's notification
/// service where the interface runs on this machine, else through the
/// outer terminal, which knows the desktop of the machine it runs on.
/// Terminals differ in what they show; Ubuntu's VTE terminals show none.
pub fn notify(title: &str, body: &str) {
    if over_ssh() || cfg!(test) {
        write(&passthrough(&Protocol::detect().sequence(title, body)));
        return;
    }
    let (title, body) = (title.to_owned(), body.to_owned());
    // Off the interface's thread: the service may answer slowly.
    std::thread::spawn(move || {
        let mut notification = notify_rust::Notification::new();
        notification.appname(meta::APP_DISPLAY_NAME).summary(&title).body(&body);
        // The app icon beside the text, as other apps have.
        if let Some(icon) = meta::icon_path() {
            notification.icon(&icon.to_string_lossy());
        }
        // Ties it to the launcher entry, where there is one: GNOME then
        // shows it as the app's own.
        #[cfg(all(unix, not(target_os = "macos")))]
        notification.hint(notify_rust::Hint::DesktopEntry(meta::APP_NAME.to_owned()));
        let shown = notification.show();
        if let Err(err) = shown {
            tracing::debug!(%err, "no notification service; asking the terminal");
            write(&passthrough(&Protocol::detect().sequence(&title, &body)));
        }
    });
}

/// Opens a file or folder in the app the desktop chose for it, e.g. an
/// image viewer. Fails over SSH, where the desktop is on another machine.
pub fn open_with_system(path: &std::path::Path) -> std::io::Result<()> {
    if over_ssh() {
        return Err(std::io::Error::other("the desktop is on another machine"));
    }
    if cfg!(test) {
        return Ok(());
    }
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let mut child = std::process::Command::new(opener)
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    // Reaped in the background; the opener hands over and exits.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Sets the window title.
pub fn set_title(title: &str) {
    write(&format!("\x1b]2;{}\x1b\\", clean(title)));
}

/// Saves the current window title, to restore it on exit.
pub fn save_title() {
    write("\x1b[22;0t");
}

/// Restores the title saved by [`save_title`].
pub fn restore_title() {
    write("\x1b[23;0t");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifications_are_clean_sequences() {
        let sequence = Protocol::Osc777.sequence("Claude; Code", "needs\nyou");
        assert_eq!(sequence, "\x1b]777;notify;Claude, Code;needsyou\x1b\\");
        assert!(Protocol::Osc9.sequence("a", "b").starts_with("\x1b]9;a: b"));
    }
}
