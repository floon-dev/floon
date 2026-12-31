//! Colors and how they are mixed: those the terminal has, and hues of equal
//! brightness.

use ratatui::style::Color;

pub type Rgb = (u8, u8, u8);

/// Foreground and background color of the outer terminal; `outer_colors`
/// follows them while floon runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub foreground: Rgb,
    pub background: Rgb,
}

impl Palette {
    /// Asks the outer terminal; must run before the UI takes over the screen.
    #[must_use]
    pub fn query() -> Option<Self> {
        let options = terminal_colorsaurus::QueryOptions::default();
        terminal_colorsaurus::color_palette(options)
            .inspect_err(|err| tracing::debug!(%err, "terminal colors unknown"))
            .ok()
            .map(|palette| Self {
                foreground: palette.foreground.scale_to_8bit(),
                background: palette.background.scale_to_8bit(),
            })
    }

    /// A neutral `amount` (0..=1) of the way from the background to the foreground.
    pub(super) fn neutral(self, amount: f32) -> Color {
        rgb(mix(self.foreground, self.background, amount))
    }

    /// `color` washed `amount` (0..=1) over the background.
    pub(super) fn wash(self, color: Rgb, amount: f32) -> Color {
        rgb(mix(color, self.background, amount))
    }

    pub(super) fn is_dark(self) -> bool {
        let (r, g, b) = self.background;
        0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b) < 128.0
    }
}

/// Hues on the OKLCH color wheel, in degrees.
pub(super) mod hue {
    pub const ACCENT: f32 = 278.0;
    pub const SUCCESS: f32 = 152.0;
    pub const ATTENTION: f32 = 58.0;
    pub const DANGER: f32 = 18.0;
    /// Entries left out of version control, olive-amber like in editors.
    pub const IGNORED: f32 = 66.0;
    pub const RED: f32 = 22.0;
    pub const ORANGE: f32 = 48.0;
    pub const AMBER: f32 = 72.0;
    pub const YELLOW: f32 = 98.0;
    pub const LIME: f32 = 125.0;
    pub const GREEN: f32 = 148.0;
    pub const EMERALD: f32 = 165.0;
    pub const TEAL: f32 = 188.0;
    pub const CYAN: f32 = 210.0;
    pub const SKY: f32 = 232.0;
    pub const BLUE: f32 = 255.0;
    pub const INDIGO: f32 = 275.0;
    pub const VIOLET: f32 = 295.0;
    pub const PURPLE: f32 = 315.0;
    pub const FUCHSIA: f32 = 335.0;
    pub const PINK: f32 = 355.0;
}

/// Lightness and chroma of hues: bright and soft on dark backgrounds,
/// deeper on light ones so text keeps its contrast.
#[derive(Debug, Clone, Copy)]
pub(super) struct Tone {
    pub lightness: f32,
    pub chroma: f32,
}

impl Tone {
    /// The tone that reads on the ground of `palette`; dark if unknown.
    pub(super) fn on(palette: Option<Palette>) -> Self {
        if palette.is_none_or(Palette::is_dark) { DARK } else { LIGHT }
    }
}

pub(super) const DARK: Tone = Tone { lightness: 0.79, chroma: 0.12 };
pub(super) const LIGHT: Tone = Tone { lightness: 0.56, chroma: 0.15 };

pub(super) fn rgb((r, g, b): Rgb) -> Color {
    Color::Rgb(r, g, b)
}

/// `amount` (0..=1) of `color` over `base`.
pub(super) fn mix(color: Rgb, base: Rgb, amount: f32) -> Rgb {
    let channel = |c: u8, b: u8| to_u8(f32::from(b) + (f32::from(c) - f32::from(b)) * amount);
    (channel(color.0, base.0), channel(color.1, base.1), channel(color.2, base.2))
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=255")]
pub(super) fn to_u8(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

/// The sRGB color of a hue at `tone` (`OKLCH` → `OKLab` → linear `sRGB` → `sRGB`).
pub(super) fn oklch(tone: Tone, hue: f32) -> Rgb {
    let (a, b) = (tone.chroma * hue.to_radians().cos(), tone.chroma * hue.to_radians().sin());
    let l = tone.lightness;
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_35 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let red = 4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_93 * s_;
    let green = -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_4 * s_;
    let blue = -0.004_196_086 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_;
    let encode = |linear: f32| {
        let linear = linear.clamp(0.0, 1.0);
        let srgb = if linear <= 0.003_130_8 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        to_u8(srgb * 255.0)
    };
    (encode(red), encode(green), encode(blue))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oklch_matches_known_colors() {
        // White and a mid gray have no chroma.
        assert_eq!(oklch(Tone { lightness: 1.0, chroma: 0.0 }, 0.0), (255, 255, 255));
        let (r, g, b) = oklch(Tone { lightness: 0.6, chroma: 0.0 }, 0.0);
        assert!(r == g && g == b && (127..=129).contains(&r), "gray: {r},{g},{b}");
        // Hues keep their character.
        let (r, g, b) = oklch(DARK, hue::ATTENTION);
        assert!(r > g && g > b, "orange: {r},{g},{b}");
        let (r, g, b) = oklch(DARK, hue::ACCENT);
        assert!(b > g && b > r, "accent: {r},{g},{b}");
    }
}
