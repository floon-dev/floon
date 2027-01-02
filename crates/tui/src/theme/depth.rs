//! How many colors the terminal floon runs in can show. Nearly all show
//! every color; Apple's Terminal learned it with macOS 26 only, and before
//! that it takes the numbers of a color it does not understand for other
//! commands: whole rows turn purple and yellow. It gets the closest of the
//! 256 colors it has.

use ratatui::{buffer::Buffer, style::Color};

use super::color::Rgb;

/// The colors a terminal knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    Every,
    /// The 256 that are numbered.
    Numbered,
}

impl Depth {
    #[must_use]
    pub fn of_terminal() -> Self {
        let tells =
            || std::env::var("COLORTERM").is_ok_and(|all| all == "truecolor" || all == "24bit");
        if super::in_apples_terminal() && !tells() && !is_macos_26() {
            Self::Numbered
        } else {
            Self::Every
        }
    }

    /// Leaves nothing in a finished frame that the terminal cannot show.
    pub fn fit(self, frame: &mut Buffer) {
        if self == Self::Every {
            return;
        }
        let known = |color| match color {
            Color::Rgb(red, green, blue) => Color::Indexed(closest((red, green, blue))),
            other => other,
        };
        for cell in &mut frame.content {
            cell.fg = known(cell.fg);
            cell.bg = known(cell.bg);
            cell.underline_color = known(cell.underline_color);
        }
    }
}

/// Whether this is macOS 26 or newer, which is Darwin 25 below its surface.
#[cfg(target_os = "macos")]
fn is_macos_26() -> bool {
    let system = rustix::system::uname();
    let release = system.release().to_string_lossy();
    release
        .split('.')
        .next()
        .and_then(|major| major.parse().ok())
        .is_some_and(|major: u32| major >= 25)
}

#[cfg(not(target_os = "macos"))]
fn is_macos_26() -> bool {
    false
}

/// The closest of the numbered colors: of a cube with six steps a side, and
/// of 24 grays. The first 16 are left out, as each user has their own.
fn closest(color: Rgb) -> u8 {
    const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let step = |channel: u8| {
        (0..6u8).min_by_key(|&at| STEPS[usize::from(at)].abs_diff(channel)).unwrap_or(0)
    };
    let at = |step: u8| STEPS[usize::from(step)];
    let (red, green, blue) = (step(color.0), step(color.1), step(color.2));
    let in_cube = (at(red), at(green), at(blue));

    let light = (u16::from(color.0) + u16::from(color.1) + u16::from(color.2)) / 3;
    let gray = u8::try_from((light.saturating_sub(3) / 10).min(23)).unwrap_or(23);
    let shade = 8 + 10 * gray;

    if distance(color, (shade, shade, shade)) < distance(color, in_cube) {
        232 + gray
    } else {
        16 + 36 * red + 6 * green + blue
    }
}

fn distance(one: Rgb, other: Rgb) -> u32 {
    let apart = |one: u8, other: u8| u32::from(one.abs_diff(other)).pow(2);
    apart(one.0, other.0) + apart(one.1, other.1) + apart(one.2, other.2)
}

#[cfg(test)]
mod tests {
    use ratatui::layout::Rect;

    use super::*;

    #[test]
    fn the_closest_color_is_found() {
        assert_eq!(closest((0, 0, 0)), 16);
        assert_eq!(closest((255, 255, 255)), 231);
        assert_eq!(closest((8, 8, 8)), 232);
        assert_eq!(closest((244, 244, 244)), 255);
        assert_eq!(closest((128, 128, 128)), 244);
        assert_eq!(closest((255, 135, 95)), 209);
        assert_eq!(closest((250, 130, 100)), 209);
    }

    #[test]
    fn a_frame_has_no_color_the_terminal_does_not_know() {
        let mut frame = Buffer::empty(Rect::new(0, 0, 2, 1));
        frame[(0, 0)].set_fg(Color::Rgb(255, 135, 95)).set_bg(Color::Red);
        let whole = frame.clone();
        Depth::Every.fit(&mut frame);
        assert_eq!(frame, whole);
        Depth::Numbered.fit(&mut frame);
        assert_eq!((frame[(0, 0)].fg, frame[(0, 0)].bg), (Color::Indexed(209), Color::Red));
        assert_eq!(frame[(1, 0)], whole[(1, 0)], "the terminal's own stay");
    }
}
