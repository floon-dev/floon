//! Colors and symbols of the user interface.
//!
//! The terminal's own background stays visible everywhere, so the UI fits
//! any terminal color scheme. Neutral colors (borders, muted text, surfaces)
//! are blended from the terminal's foreground and background when the
//! terminal reports them. Hues are defined in OKLCH with one lightness and
//! chroma per mode, so every hue looks equally bright and none shouts; dark
//! and light terminals get their own lightness, also when the terminal turns
//! from one to the other while floon runs. Colored labels are tinted:
//! the color as text on a faint wash of itself, rather than a solid block.
//!
//! That is how floon looks unless the user chose a theme. A theme (`scheme`)
//! brings a foreground, a background and hues of its own; everything else is
//! mixed from them in the same way, and [`Theme::paint`] gives its colors to
//! all that was left to the terminal.

mod color;
mod depth;
mod icons;
mod scheme;

use model::ProjectColor;
use ratatui::{
    buffer::{Buffer, Cell},
    style::{Color, Modifier, Style},
};

pub use color::{Palette, Rgb};
use color::{Tone, hue, mix, oklch, rgb};
pub use depth::Depth;
pub use icons::{Icons, symbols};
pub use scheme::{Scheme, find};

/// Style tokens. Views use these instead of literal colors.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub accent: Color,
    /// A program runs.
    pub busy: Color,
    /// Something needs the user.
    pub attention: Color,
    pub danger: Color,
    /// Secondary text: labels, folders, branches.
    pub muted: Style,
    /// Text a step below the main text, e.g. tabs below their project.
    pub secondary: Style,
    /// Entries left out of version control: a soft olive-amber, like in
    /// editors, that stands apart from text without shouting.
    pub ignored: Style,
    /// Frames of cards.
    pub border: Style,
    /// Frame of floating dialogs, brighter than the cards', so that they
    /// stand out from what lies beneath.
    pub float_border: Style,
    /// Frame of the focused card and of hovered resize gaps.
    pub border_active: Style,
    /// The active tab or row.
    pub active: Style,
    /// A hovered row, tab or button.
    pub hover: Style,
    /// A row that heads a group, e.g. a project above its tabs.
    pub group: Style,
    /// The frame around a part of a list which is open: a little of the
    /// accent, far from the frame of the panel that has the keys.
    pub section: Style,
    /// The ground of a row which is open, with all there is to it.
    pub open: Style,
    /// The window's frame: title bar and sidebars. The
    /// terminal card sits in it on the terminal's own background.
    pub bar: Style,
    /// The names of the tabs in the sidebars: the only ones there in bold.
    pub tab: Style,
    /// What names a part of a list or a dialog, quieter than what it names.
    pub heading: Style,
    /// Surface of floating panels: menus, dialogs, toasts.
    pub surface: Style,
    /// The highlighted entry of a menu, and the selected row of a list
    /// that has the keys.
    pub highlight: Style,
    /// The selected row of a list that does not have the keys.
    pub highlight_dim: Style,
    /// Small floating hints.
    pub tooltip: Style,
    /// Primary action (e.g. a dialog's confirm button).
    pub selected: Style,
    pub button: Style,
    /// Text selected with the mouse.
    pub selection: Style,
    /// A text field of a form, and the one being typed in.
    pub field: Style,
    pub field_focus: Style,
    /// A switch that is off, and the knob of one that is off and on: solid
    /// colors, as they are drawn without a character.
    pub switch_off: Color,
    pub knob_off: Color,
    pub knob_on: Color,
    /// Every other row of a table, faintly shaded to follow a row by.
    pub row_stripe: Option<Style>,
    pub icons: &'static Icons,
    palette: Option<Palette>,
    tone: Tone,
    /// The terminal's colors in a theme that brings its own.
    ansi: Option<[Rgb; 16]>,
}

/// The colors that say something, whatever they lie on.
#[derive(Debug, Clone, Copy)]
struct Hues {
    accent: Rgb,
    busy: Rgb,
    attention: Rgb,
    danger: Rgb,
    ignored: Rgb,
}

impl Hues {
    fn of(tone: Tone) -> Self {
        // Softer than the other hues: noticeable, not loud.
        let ignored = Tone { lightness: tone.lightness - 0.06, chroma: tone.chroma * 0.7 };
        Self {
            accent: oklch(tone, hue::ACCENT),
            busy: oklch(tone, hue::SUCCESS),
            attention: oklch(tone, hue::ATTENTION),
            danger: oklch(tone, hue::DANGER),
            ignored: oklch(ignored, hue::IGNORED),
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Theme {
    /// floon in the terminal's own colors, if it told them.
    #[must_use]
    pub fn new(terminal: Option<Palette>) -> Self {
        let tone = Tone::on(terminal);
        Self::mixed(terminal, tone, Hues::of(tone))
    }

    /// The theme `scheme`, in a terminal with these colors: dark or light as
    /// it is, where the theme has both.
    #[must_use]
    pub fn of(scheme: &Scheme, terminal: Option<Palette>) -> Self {
        let colors = scheme.colors(terminal.is_none_or(Palette::is_dark));
        let palette = Some(colors.palette());
        let tone = Tone::on(palette);
        let hues = Hues {
            accent: colors.accent,
            busy: colors.busy,
            attention: colors.attention,
            danger: colors.danger,
            ignored: colors.ignored.unwrap_or(Hues::of(tone).ignored),
        };
        Self { ansi: Some(colors.terminal), ..Self::mixed(palette, tone, hues) }
    }

    /// Mixes all styles from a few colors.
    fn mixed(palette: Option<Palette>, tone: Tone, hues: Hues) -> Self {
        let accent = rgb(hues.accent);
        let base = Self {
            accent,
            busy: rgb(hues.busy),
            attention: rgb(hues.attention),
            danger: rgb(hues.danger),
            muted: Style::new().add_modifier(Modifier::DIM),
            secondary: Style::new(),
            ignored: Style::new().fg(rgb(hues.ignored)),
            border: Style::new().fg(Color::DarkGray),
            float_border: Style::new().fg(Color::Gray),
            border_active: Style::new().fg(accent),
            active: Style::new().fg(accent).add_modifier(Modifier::BOLD),
            hover: Style::new().fg(accent),
            group: Style::new(),
            section: Style::new().fg(Color::Gray),
            open: Style::new(),
            bar: Style::new(),
            tab: Style::new().add_modifier(Modifier::BOLD | Modifier::DIM),
            heading: Style::new().add_modifier(Modifier::DIM),
            surface: Style::new(),
            highlight: Style::new().fg(Color::Black).bg(accent),
            highlight_dim: Style::new().bg(Color::DarkGray),
            tooltip: Style::new().add_modifier(Modifier::REVERSED),
            selected: Style::new().fg(Color::Black).bg(accent).add_modifier(Modifier::BOLD),
            button: Style::new().fg(accent),
            selection: Style::new().add_modifier(Modifier::REVERSED),
            field: Style::new().add_modifier(Modifier::UNDERLINED),
            field_focus: Style::new().fg(accent).add_modifier(Modifier::UNDERLINED),
            switch_off: Color::DarkGray,
            knob_off: Color::Gray,
            knob_on: Color::White,
            row_stripe: None,
            icons: &Icons::UNICODE,
            palette,
            tone,
            ansi: None,
        };
        let Some(palette) = palette else { return base };
        let accent_rgb = hues.accent;
        let foreground = rgb(palette.foreground);
        Self {
            muted: Style::new().fg(palette.neutral(0.55)),
            secondary: Style::new().fg(palette.neutral(0.78)),
            border: Style::new().fg(palette.neutral(0.2)),
            float_border: Style::new().fg(palette.neutral(0.42)),
            active: Style::new().bg(palette.neutral(0.19)),
            hover: Style::new().bg(palette.neutral(0.15)),
            group: Style::new().bg(palette.neutral(0.07)),
            section: Style::new().fg(palette.wash(accent_rgb, 0.5)),
            open: Style::new().bg(palette.wash(accent_rgb, 0.1)),
            bar: Style::new().bg(palette.neutral(0.045)),
            tab: Style::new().fg(palette.neutral(0.62)).add_modifier(Modifier::BOLD),
            heading: Style::new().fg(palette.neutral(0.62)),
            surface: Style::new().bg(palette.neutral(0.085)),
            highlight: Style::new().fg(foreground).bg(palette.wash(accent_rgb, 0.28)),
            highlight_dim: Style::new().bg(palette.wash(accent_rgb, 0.15)),
            tooltip: Style::new().fg(foreground).bg(palette.neutral(0.2)),
            selected: Style::new()
                .fg(rgb(palette.background))
                .bg(accent)
                .add_modifier(Modifier::BOLD),
            button: Style::new().fg(palette.neutral(0.75)),
            selection: Style::new().bg(palette.wash(accent_rgb, 0.35)),
            field: Style::new().fg(foreground).bg(palette.neutral(0.16)),
            field_focus: Style::new().fg(foreground).bg(palette.wash(accent_rgb, 0.22)),
            switch_off: palette.neutral(0.24),
            knob_off: palette.neutral(0.55),
            knob_on: palette.neutral(0.92),
            row_stripe: Some(Style::new().bg(palette.neutral(0.04))),
            ..base
        }
    }

    /// Gives a finished frame the theme's own colors where it has the
    /// terminal's: the ground, plain text, and what programs in floon's
    /// terminals color with the 16 colors every terminal has. Nothing to do
    /// in floon's own look, which leaves those to the terminal.
    pub fn paint(&self, frame: &mut Buffer) {
        let (Some(ansi), Some(palette)) = (self.ansi, self.palette) else { return };
        let own = |color: Color, plain: Rgb| match named(color) {
            Some(index) => rgb(ansi[index]),
            None if color == Color::Reset => rgb(plain),
            None => color,
        };
        for cell in &mut frame.content {
            cell.fg = own(cell.fg, palette.foreground);
            cell.bg = own(cell.bg, palette.background);
        }
    }

    /// The color of the cursor, if the terminal's own may not show on the
    /// theme's ground.
    #[must_use]
    pub fn cursor(&self) -> Option<Rgb> {
        self.ansi.and(self.palette).map(|palette| palette.foreground)
    }

    /// The background, if known.
    #[must_use]
    pub fn background(&self) -> Option<Color> {
        self.palette.map(|palette| rgb(palette.background))
    }

    #[must_use]
    pub fn with_icons(self, icons: &'static Icons) -> Self {
        Self { icons, ..self }
    }

    /// Background of the bar and sidebars, for rounding rows over it.
    #[must_use]
    pub fn bar_color(self) -> Color {
        self.bar.bg.unwrap_or(Color::Reset)
    }

    /// Background of floating cards: menus, dialogs, the picker.
    #[must_use]
    pub fn surface_color(self) -> Color {
        self.surface.bg.unwrap_or(Color::Reset)
    }

    /// Background of the terminal area.
    #[must_use]
    pub fn terminal_color(self) -> Color {
        self.background().unwrap_or(Color::Reset)
    }

    /// Color of the window's frame, for effects that blend into it.
    #[must_use]
    pub fn frame_color(self) -> Color {
        self.bar.bg.unwrap_or(Color::Black)
    }

    /// Fades a cell toward the background, e.g. in panes without focus.
    /// Colors the theme cannot mix (the terminal's palette entries) dim instead.
    pub fn fade(self, cell: &mut Cell) {
        const KEEP: f32 = 0.55;
        let Some(palette) = self.palette else {
            cell.modifier.insert(Modifier::DIM);
            return;
        };
        match cell.fg {
            Color::Rgb(r, g, b) => cell.fg = palette.wash((r, g, b), KEEP),
            Color::Reset => cell.fg = palette.neutral(KEEP),
            _ => cell.modifier.insert(Modifier::DIM),
        }
        if let Color::Rgb(r, g, b) = cell.bg {
            cell.bg = palette.wash((r, g, b), KEEP);
        }
    }

    /// The accent of something that breathes, as bright as `amount` (0..=1):
    /// it never goes out. Steady where the theme cannot mix it.
    #[must_use]
    pub fn glow(self, amount: f32) -> Style {
        const LEAST: f32 = 0.3;
        Style::new().fg(match (self.palette, self.accent) {
            (Some(palette), Color::Rgb(r, g, b)) => {
                palette.wash((r, g, b), LEAST + (1.0 - LEAST) * amount)
            }
            (_, accent) => accent,
        })
    }

    /// The band behind something that breathes: a faint wash of the accent,
    /// stronger where it is `chosen`. None where the theme cannot mix it.
    #[must_use]
    pub fn glow_band(self, amount: f32, chosen: bool) -> Option<Style> {
        let (least, most) = if chosen { (0.13, 0.26) } else { (0.05, 0.17) };
        self.washed(self.accent, least + (most - least) * amount)
    }

    /// The ground of what is open while it breathes: never fainter than one can
    /// see. None where the theme cannot mix it.
    #[must_use]
    pub fn open_glow(self, amount: f32) -> Option<Style> {
        self.washed(self.accent, 0.08 + 0.1 * amount)
    }

    /// The band of the active group, e.g. the active project: a faint wash
    /// of its color.
    #[must_use]
    pub fn active_group(self, color: Color) -> Style {
        self.washed(color, 0.14).unwrap_or(self.group)
    }

    /// A faint background of `color`, e.g. of a line added in a diff; the
    /// color as text where the theme cannot mix it.
    #[must_use]
    pub fn wash(self, color: Color, amount: f32) -> Style {
        self.washed(color, amount).unwrap_or_else(|| Style::new().fg(color))
    }

    /// Like `wash`, for what must stand out from a washed background, e.g.
    /// the words that changed in a changed line: without a palette to mix
    /// it, the color is reversed onto the background instead.
    #[must_use]
    pub fn strong_wash(self, color: Color, amount: f32) -> Style {
        self.washed(color, amount)
            .unwrap_or_else(|| Style::new().fg(color).add_modifier(Modifier::REVERSED))
    }

    /// A button filled with `color`, as the selected entry is with the
    /// accent.
    #[must_use]
    pub fn filled(self, color: Color) -> Style {
        self.selected.bg(color)
    }

    /// A button filled with `color` while hovered: the fill a step towards
    /// the text colour, the label dark and bold like the button at rest,
    /// so it reads as lit rather than greyed.
    #[must_use]
    pub fn filled_hover(self, color: Color) -> Style {
        let bold = Style::new().add_modifier(Modifier::BOLD);
        match (self.palette, color) {
            (Some(palette), Color::Rgb(r, g, b)) => {
                bold.bg(rgb(mix((r, g, b), palette.foreground, 0.75))).fg(rgb(palette.background))
            }
            _ => bold.bg(color).fg(Color::Black),
        }
    }

    /// A background of `amount` of `color` over the terminal's background.
    fn washed(self, color: Color, amount: f32) -> Option<Style> {
        match (self.palette, color) {
            (Some(palette), Color::Rgb(r, g, b)) => {
                Some(Style::new().bg(palette.wash((r, g, b), amount)))
            }
            _ => None,
        }
    }

    /// A colored label: the color as bold text on a faint wash of itself.
    #[must_use]
    pub fn tint(self, color: Color) -> Style {
        let style = Style::new().add_modifier(Modifier::BOLD);
        match self.washed(color, 0.2) {
            Some(wash) => style.fg(color).patch(wash),
            None => style.fg(Color::Black).bg(color),
        }
    }

    /// Whether highlights are faint washes, on which other colors read too.
    #[must_use]
    pub fn is_washed(self) -> bool {
        self.washed(self.accent, 0.2).is_some()
    }

    /// Text that reads on a solid hue, e.g. a check mark on a swatch.
    #[must_use]
    pub fn ink(self) -> Color {
        if self.tone.lightness > 0.65 { Color::Black } else { Color::White }
    }

    /// The color of the series `at` of a chart. Areas are deeper than text
    /// on dark backgrounds. Neighbors differ for the color blind too, as
    /// measured: on dark ones that takes two lightnesses in turn.
    #[must_use]
    pub fn series(self, at: usize) -> Color {
        let at = at % SERIES.len();
        let dark = self.tone.lightness > 0.65;
        let lightness = match (dark, at % 2) {
            (false, _) => self.tone.lightness,
            (true, 0) => 0.66,
            (true, _) => 0.6,
        };
        rgb(oklch(Tone { lightness, ..self.tone }, SERIES[at]))
    }

    /// Project colors share the lightness of the theme's other hues.
    #[must_use]
    pub fn project_color(self, color: ProjectColor) -> Color {
        let hue = match color {
            ProjectColor::Red => hue::RED,
            ProjectColor::Orange => hue::ORANGE,
            ProjectColor::Amber => hue::AMBER,
            ProjectColor::Yellow => hue::YELLOW,
            ProjectColor::Lime => hue::LIME,
            ProjectColor::Green => hue::GREEN,
            ProjectColor::Emerald => hue::EMERALD,
            ProjectColor::Teal => hue::TEAL,
            ProjectColor::Cyan => hue::CYAN,
            ProjectColor::Sky => hue::SKY,
            ProjectColor::Blue => hue::BLUE,
            ProjectColor::Indigo => hue::INDIGO,
            ProjectColor::Violet => hue::VIOLET,
            ProjectColor::Purple => hue::PURPLE,
            ProjectColor::Fuchsia => hue::FUCHSIA,
            ProjectColor::Pink => hue::PINK,
        };
        rgb(oklch(self.tone, hue))
    }
}

/// Whether floon runs in the Terminal that comes with macOS.
fn in_apples_terminal() -> bool {
    cfg!(target_os = "macos")
        && std::env::var_os("TERM_PROGRAM").is_some_and(|name| name == "Apple_Terminal")
}

/// Which of the terminal's 16 colors `color` is.
fn named(color: Color) -> Option<usize> {
    Some(match color {
        Color::Black => 0,
        Color::Red => 1,
        Color::Green => 2,
        Color::Yellow => 3,
        Color::Blue => 4,
        Color::Magenta => 5,
        Color::Cyan => 6,
        Color::Gray => 7,
        Color::DarkGray => 8,
        Color::LightRed => 9,
        Color::LightGreen => 10,
        Color::LightYellow => 11,
        Color::LightBlue => 12,
        Color::LightMagenta => 13,
        Color::LightCyan => 14,
        Color::White => 15,
        Color::Indexed(index @ 0..16) => usize::from(index),
        _ => return None,
    })
}

/// The hues of a chart's series, in their order.
const SERIES: [f32; 6] =
    [hue::ACCENT, hue::ORANGE, hue::EMERALD, hue::FUCHSIA, hue::YELLOW, hue::CYAN];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_terminals_get_deeper_colors() {
        let dark = Palette { foreground: (220, 220, 220), background: (30, 30, 30) };
        let light = Palette { foreground: (30, 30, 30), background: (250, 250, 250) };
        assert!(dark.is_dark() && !light.is_dark());
        let lum = |c: Color| match c {
            Color::Rgb(r, g, b) => u32::from(r) + u32::from(g) + u32::from(b),
            _ => 0,
        };
        assert!(lum(Theme::new(Some(light)).accent) < lum(Theme::new(Some(dark)).accent));
    }

    #[test]
    fn a_theme_leaves_nothing_to_the_terminal() {
        let scheme = scheme::tests::trial();
        let terminal = Palette { foreground: (0, 0, 0), background: (255, 255, 255) };
        let theme = Theme::of(&scheme, Some(terminal));
        let ground = Color::Rgb(0x10, 0x20, 0x30);
        assert_eq!(theme.background(), Some(ground), "it is dark only, also in a light terminal");
        let mut frame = Buffer::empty(ratatui::layout::Rect::new(0, 0, 4, 1));
        frame[(1, 0)].set_fg(Color::Indexed(1)).set_bg(Color::LightBlue);
        frame[(2, 0)].set_fg(Color::Indexed(200)).set_bg(Color::Rgb(1, 2, 3));
        theme.paint(&mut frame);
        let text = Color::Rgb(0xe0, 0xe0, 0xe0);
        let colors: Vec<_> = frame.content.iter().map(|cell| (cell.fg, cell.bg)).collect();
        let program = (Color::Rgb(0x11, 0x11, 0x11), Color::Rgb(0xcc, 0xcc, 0xcc));
        let exact = (Color::Indexed(200), Color::Rgb(1, 2, 3));
        assert_eq!(colors, [(text, ground), program, exact, (text, ground)]);
    }

    #[test]
    fn floons_own_look_leaves_the_ground_to_the_terminal() {
        let terminal = Palette { foreground: (220, 220, 220), background: (30, 30, 30) };
        let mut frame = Buffer::empty(ratatui::layout::Rect::new(0, 0, 2, 1));
        let before = frame.clone();
        Theme::new(Some(terminal)).paint(&mut frame);
        assert_eq!(frame, before);
        assert_eq!(Theme::new(Some(terminal)).cursor(), None);
    }
}
