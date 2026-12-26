//! The look of floon's command-line output, the same as the installer's:
//! the logo, steps with a check mark, a progress bar. Colors only on a
//! terminal and without `NO_COLOR`; plain lines in pipes and logs.

use miette::IntoDiagnostic;
use std::{
    io::{IsTerminal, Write},
    sync::OnceLock,
};

/// Whether output is styled, decided once.
pub fn styled() -> bool {
    static STYLED: OnceLock<bool> = OnceLock::new();
    *STYLED.get_or_init(|| {
        std::io::stdout().is_terminal()
            && std::env::var_os("NO_COLOR").is_none()
            && std::env::var("TERM").map_or(true, |term| term != "dumb")
    })
}

/// Whether the terminal shows colors in full; others get the nearest of 256.
fn true_color() -> bool {
    std::env::var("COLORTERM").is_ok_and(|value| value == "truecolor" || value == "24bit")
}

/// The brand's coral, as the escape sequence for it.
pub fn accent() -> &'static str {
    if !styled() {
        ""
    } else if true_color() {
        "\x1b[38;2;255;122;92m"
    } else {
        "\x1b[38;5;209m"
    }
}

fn code(sequence: &'static str) -> &'static str {
    if styled() { sequence } else { "" }
}

pub fn bold() -> &'static str {
    code("\x1b[1m")
}

pub fn dim() -> &'static str {
    code("\x1b[2m")
}

pub fn green() -> &'static str {
    code("\x1b[32m")
}

pub fn reset() -> &'static str {
    code("\x1b[0m")
}

/// The balloon, drawn with blocks; its eyes and smile are the terminal's
/// own background.
const BALLOON: [&str; 9] = [
    "    ▄▄████▄▄    ",
    "  ▄██████████▄  ",
    "  ████ ██ ████  ",
    "  ████ ██ ████  ",
    "  ███▄▀▀▀▀▄███  ",
    "  ▀██████████▀  ",
    "    ▀██████▀    ",
    "       ▲        ",
    "       ╰╮       ",
];

/// The logo with the name, version and tagline beside the balloon.
pub fn logo() -> String {
    let (accent, bold, dim, reset) = (accent(), bold(), dim(), reset());
    let beside = [
        String::new(),
        String::new(),
        format!("{bold}{accent}{}{reset}  {dim}{}{reset}", meta::APP_DISPLAY_NAME, meta::VERSION),
        format!("{dim}{}{reset}", meta::TAGLINE),
        format!("{dim}{}{reset}", meta::REPOSITORY.trim_start_matches("https://")),
    ];
    let mut text = String::from("\n");
    for (row, line) in BALLOON.iter().enumerate() {
        // The string below the knot is grey, like in the logo.
        let color = if row >= BALLOON.len() - 1 { dim } else { accent };
        let side = beside.get(row).map_or("", String::as_str);
        text.push_str(format!("{color}{line}{reset}  {side}").trim_end_matches(' '));
        text.push('\n');
    }
    // The help adds its own blank line below.
    text.pop();
    text
}

/// A title line: "  floon update".
pub fn title(text: &str) {
    println!();
    println!("  {}{}{}{}  {}{text}{}", bold(), accent(), meta::APP_NAME, reset(), dim(), reset());
    println!();
}

/// A finished step: "  ✓ Label       detail".
pub fn step(label: &str, detail: &str) {
    clear_line();
    println!("  {}✓{} {label:<11} {}{detail}{}", green(), reset(), dim(), reset());
}

/// An entry of a list: a dot, bright while it is `on`, its name and what
/// else there is to say.
pub fn entry(on: bool, name: &str, detail: &str) {
    let dot =
        if on { format!("{}●{}", green(), reset()) } else { format!("{}○{}", dim(), reset()) };
    println!("  {dot} {name:<20} {}{detail}{}", dim(), reset());
}

/// Prints `value` as JSON, for scripts.
pub fn json(value: &impl serde::Serialize) -> miette::Result<()> {
    let text = serde_json::to_string_pretty(value).into_diagnostic()?;
    println!("{text}");
    Ok(())
}

/// A step left out.
pub fn skip(label: &str, detail: &str) {
    println!("  {}○ {label:<11} {detail}{}", dim(), reset());
}

/// A closing line, after a blank one.
pub fn done(text: &str) {
    println!();
    println!("  {text}");
    println!();
}

/// A line on its own, said as something ends.
pub fn note(text: &str) {
    println!("{}{text}{}", dim(), reset());
}

/// Asks the user a question to answer with yes or no; no unless they say
/// yes. Called within a runtime.
pub async fn ask(question: &str) -> miette::Result<bool> {
    print!("  {question} [y/N] ");
    std::io::stdout().flush().into_diagnostic()?;
    // On a thread of its own, left behind if the user stops here.
    let (said, answer) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let read = std::io::stdin().read_line(&mut line);
        let _ = said.send(read.map(|_| line));
    });
    let line = answer.await.into_diagnostic()?.into_diagnostic()?;
    Ok(matches!(line.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// Asks the user for one line of text. While a `secret` is typed at a
/// terminal, nothing shows.
pub fn read_line(question: &str, secret: bool) -> miette::Result<String> {
    use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};
    let input = std::io::stdin();
    let shown = if input.is_terminal() {
        print!("  {question}: ");
        std::io::stdout().flush().into_diagnostic()?;
        tcgetattr(&input).ok()
    } else {
        None
    };
    let shown = shown.filter(|_| secret);
    if let Some(shown) = &shown {
        let mut hidden = shown.clone();
        hidden.local_modes.remove(LocalModes::ECHO);
        tcsetattr(&input, OptionalActions::Now, &hidden).into_diagnostic()?;
    }
    let mut line = String::new();
    let read = input.read_line(&mut line);
    if let Some(shown) = &shown {
        println!();
        tcsetattr(&input, OptionalActions::Now, shown).into_diagnostic()?;
    }
    read.into_diagnostic()?;
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

/// A path as people read it: the home folder as `~`.
pub fn short_path(path: &std::path::Path) -> String {
    let text = path.display().to_string();
    match directories::BaseDirs::new() {
        Some(dirs) => {
            let home = dirs.home_dir().display().to_string();
            match text.strip_prefix(&home) {
                Some(rest) if !home.is_empty() => format!("~{rest}"),
                _ => text,
            }
        }
        None => text,
    }
}

/// Sizes in kB or MB, as people read them.
#[must_use]
pub fn size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        #[allow(clippy::cast_precision_loss)]
        let megabytes = bytes as f64 / (1024.0 * 1024.0);
        format!("{megabytes:.1} MB")
    } else {
        format!("{} kB", bytes.div_ceil(1024))
    }
}

fn clear_line() {
    if styled() {
        print!("\r\x1b[2K");
    }
}

/// A download's progress bar, redrawn in place:
/// "  ↓ Downloading ━━━━━━━━━━━━──────────  57%  2.9 MB / 5.1 MB".
#[derive(Debug, Default)]
pub struct Progress {
    shown: bool,
    frame: usize,
}

const WIDTH: u64 = 30;
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

impl Progress {
    /// Shows `done` of `total` bytes; a spinner where the total is unknown.
    pub fn update(&mut self, done: u64, total: Option<u64>) {
        if !styled() {
            return;
        }
        if !self.shown {
            // The cursor would flicker along the bar.
            print!("\x1b[?25l");
            self.shown = true;
        }
        let (accent, dim, reset) = (accent(), dim(), reset());
        let line = if let Some(total) = total.filter(|total| *total > 0) {
            let percent = (done.min(total) * 100) / total;
            let filled = usize::try_from(percent * WIDTH / 100).unwrap_or(0);
            let empty = usize::try_from(WIDTH).unwrap_or(0) - filled;
            format!(
                "  {accent}↓{reset} Downloading {accent}{}{reset}{dim}{}{reset} {percent:>3}%  \
                     {dim}{} / {}{reset}",
                "━".repeat(filled),
                "─".repeat(empty),
                size(done),
                size(total),
            )
        } else {
            self.frame += 1;
            let spin = SPINNER[self.frame % SPINNER.len()];
            format!("  {accent}{spin}{reset} Downloading {dim}{}{reset}", size(done))
        };
        print!("\r\x1b[2K{line}");
        let _ = std::io::stdout().flush();
    }

    /// Takes the bar away, for the step that follows it.
    pub fn finish(&mut self) {
        if self.shown {
            print!("\r\x1b[2K\x1b[?25h");
            let _ = std::io::stdout().flush();
            self.shown = false;
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.finish();
    }
}

/// The colors of `--help`: headings and commands in the brand's coral.
pub fn help_styles() -> clap::builder::Styles {
    use clap::builder::styling::{Ansi256Color, AnsiColor, Color, RgbColor, Style};
    let coral = if true_color() {
        Color::Rgb(RgbColor(255, 122, 92))
    } else {
        Color::Ansi256(Ansi256Color(209))
    };
    clap::builder::Styles::styled()
        .header(Style::new().bold().fg_color(Some(coral)))
        .usage(Style::new().bold().fg_color(Some(coral)))
        .literal(Style::new().bold())
        .placeholder(Style::new().fg_color(Some(Color::Ansi(AnsiColor::BrightBlack))))
        .error(Style::new().bold().fg_color(Some(Color::Ansi(AnsiColor::Red))))
        .valid(Style::new().fg_color(Some(Color::Ansi(AnsiColor::Green))))
        .invalid(Style::new().fg_color(Some(Color::Ansi(AnsiColor::Yellow))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_like_people_say_them() {
        assert_eq!(size(70 * 1024), "70 kB");
        assert_eq!(size(1), "1 kB");
        assert_eq!(size(5_347_328), "5.1 MB");
    }

    #[test]
    fn the_balloon_is_one_shape_wide() {
        let widths: Vec<usize> = BALLOON.iter().map(|line| line.chars().count()).collect();
        assert!(widths.iter().all(|width| *width == widths[0]), "{widths:?}");
    }
}
