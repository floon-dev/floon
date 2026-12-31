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

use model::ProjectColor;
use ratatui::{
    buffer::Cell,
    style::{Color, Modifier, Style},
};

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
    fn neutral(self, amount: f32) -> Color {
        rgb(mix(self.foreground, self.background, amount))
    }

    /// `color` washed `amount` (0..=1) over the background.
    fn wash(self, color: Rgb, amount: f32) -> Color {
        rgb(mix(color, self.background, amount))
    }

    fn is_dark(self) -> bool {
        let (r, g, b) = self.background;
        0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b) < 128.0
    }
}

/// Hues on the OKLCH color wheel, in degrees.
mod hue {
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
struct Tone {
    lightness: f32,
    chroma: f32,
}

const DARK: Tone = Tone { lightness: 0.79, chroma: 0.12 };
const LIGHT: Tone = Tone { lightness: 0.56, chroma: 0.15 };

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
}

impl Default for Theme {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Theme {
    #[must_use]
    pub fn new(palette: Option<Palette>) -> Self {
        let tone = if palette.is_none_or(Palette::is_dark) { DARK } else { LIGHT };
        let accent = rgb(oklch(tone, hue::ACCENT));
        // Softer than the other hues: noticeable, not loud.
        let ignored_tone = Tone { lightness: tone.lightness - 0.06, chroma: tone.chroma * 0.7 };
        let base = Self {
            accent,
            busy: rgb(oklch(tone, hue::SUCCESS)),
            attention: rgb(oklch(tone, hue::ATTENTION)),
            danger: rgb(oklch(tone, hue::DANGER)),
            muted: Style::new().add_modifier(Modifier::DIM),
            secondary: Style::new(),
            ignored: Style::new().fg(rgb(oklch(ignored_tone, hue::IGNORED))),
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
        };
        let Some(palette) = palette else { return base };
        let accent_rgb = oklch(tone, hue::ACCENT);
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

    /// The outer terminal's background, if known.
    #[must_use]
    pub fn background(&self) -> Option<Color> {
        self.palette.map(|palette| rgb(palette.background))
    }

    /// The same theme for a terminal with other colors.
    #[must_use]
    pub fn on(self, palette: Palette) -> Self {
        Self::new(Some(palette)).with_icons(self.icons)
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

/// The hues of a chart's series, in their order.
const SERIES: [f32; 6] =
    [hue::ACCENT, hue::ORANGE, hue::EMERALD, hue::FUCHSIA, hue::YELLOW, hue::CYAN];

fn rgb((r, g, b): Rgb) -> Color {
    Color::Rgb(r, g, b)
}

/// `amount` (0..=1) of `color` over `base`.
fn mix(color: Rgb, base: Rgb, amount: f32) -> Rgb {
    let channel = |c: u8, b: u8| to_u8(f32::from(b) + (f32::from(c) - f32::from(b)) * amount);
    (channel(color.0, base.0), channel(color.1, base.1), channel(color.2, base.2))
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=255")]
fn to_u8(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

/// The sRGB color of a hue at `tone` (`OKLCH` → `OKLab` → linear `sRGB` → `sRGB`).
fn oklch(tone: Tone, hue: f32) -> Rgb {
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

/// Symbols that are the same in every icon set.
pub mod symbols {
    pub const DOT: &str = "●";
    /// Frames of the spinner for working agents.
    pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
}

/// Glyphs of buttons and markers, from the configured icon set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Icons {
    pub expanded: &'static str,
    pub collapsed: &'static str,
    pub branch: &'static str,
    pub add: &'static str,
    pub close: &'static str,
    /// Opens the menu to split a pane.
    pub split: &'static str,
    /// Shares a session.
    pub share: &'static str,
    pub panel_left: &'static str,
    pub panel_right: &'static str,
    pub quit: &'static str,
    pub scroll_back: &'static str,
    pub scroll_forward: &'static str,
    /// Opens a list, e.g. of all tabs.
    pub list: &'static str,
    /// Saved agent sessions.
    pub history: &'static str,
    /// A session that syncs.
    pub sync: &'static str,
    /// Something went wrong, e.g. a sync.
    pub alert: &'static str,
    /// A plain terminal.
    pub terminal: &'static str,
    /// Marks a search field.
    pub search: &'static str,
    /// Expands or collapses every project.
    pub expand_all: &'static str,
    pub collapse_all: &'static str,
    /// Lists files in their folders.
    pub folders: &'static str,
    /// What the Database tool lists: a database, a folder of its tables,
    /// a table, a view and a key column.
    pub database: &'static str,
    pub folder: &'static str,
    pub table: &'static str,
    pub view: &'static str,
    pub key: &'static str,
    /// A plugin's tab.
    pub plugin: &'static str,
    /// Marks a table's filter, and its order.
    pub filter: &'static str,
    /// Runs a statement; a query console; what may only be read.
    pub run: &'static str,
    pub console: &'static str,
    pub lock: &'static str,
    /// What may be changed.
    pub edit: &'static str,
    pub sort_up: &'static str,
    pub sort_down: &'static str,
    /// Whether project badges are letter tiles of the icon font.
    pub letter_tiles: bool,
    /// Whether the file browser shows what kind each entry is, with the
    /// icon font's file icons.
    pub file_kinds: bool,
}

impl Icons {
    /// Symbols every font has.
    pub const UNICODE: Self = Self {
        expanded: "▾",
        collapsed: "▸",
        branch: "⑂",
        add: "+",
        close: "×",
        split: "⊞",
        share: "⚇",
        panel_left: "◧",
        panel_right: "◨",
        quit: "⏻",
        scroll_back: "‹",
        scroll_forward: "›",
        list: "⋯",
        history: "↺",
        sync: "⇅",
        alert: "!",
        terminal: "❯",
        search: "⌕",
        expand_all: "⌄",
        collapse_all: "⌃",
        folders: "▤",
        database: "◎",
        folder: "▭",
        table: "▦",
        view: "◇",
        key: "⚷",
        plugin: "❖",
        filter: "▿",
        run: "▶",
        console: "⌨",
        lock: "⚿",
        edit: "✎",
        sort_up: "↑",
        sort_down: "↓",
        letter_tiles: false,
        file_kinds: false,
    };

    /// Octicons, from floon's icon font (`scripts/icon-font.py` lists the
    /// same code points); every Nerd Font has them at the same places.
    pub const OCTICONS: Self = Self {
        expanded: "\u{f47c}",       // oct-chevron_down
        collapsed: "\u{f460}",      // oct-chevron_right
        branch: "\u{f418}",         // oct-git_branch
        add: "\u{f44d}",            // oct-plus
        close: "\u{f467}",          // oct-x
        split: "\u{f4b4}",          // oct-columns
        share: "\u{f415}",          // oct-person
        panel_left: "\u{f514}",     // oct-sidebar_collapse
        panel_right: "\u{f515}",    // oct-sidebar_expand
        quit: "\u{f426}",           // oct-sign_out
        scroll_back: "\u{f47d}",    // oct-chevron_left
        scroll_forward: "\u{f460}", // oct-chevron_right
        list: "\u{f4eb}",           // oct-kebab_horizontal
        history: "\u{f464}",        // oct-history
        sync: "\u{f46a}",           // oct-sync
        alert: "\u{f421}",          // oct-alert
        terminal: "\u{f489}",       // oct-terminal
        search: "\u{f422}",         // oct-search
        expand_all: "\u{f42d}",     // oct-unfold
        collapse_all: "\u{f48c}",   // oct-fold
        folders: "\u{f413}",        // oct-file_directory
        database: "\u{f472}",       // oct-database
        folder: "\u{f413}",         // oct-file_directory
        table: "\u{f525}",          // oct-table
        view: "\u{f441}",           // oct-eye
        key: "\u{f43d}",            // oct-key
        plugin: "\u{f492}",         // oct-plug
        filter: "\u{f4d7}",         // oct-filter
        run: "\u{f500}",            // oct-play
        console: "\u{f44f}",        // oct-code
        lock: "\u{f456}",           // oct-lock
        edit: "\u{f448}",           // oct-pencil
        sort_up: "\u{f519}",        // oct-sort_asc
        sort_down: "\u{f51a}",      // oct-sort_desc
        letter_tiles: true,
        file_kinds: true,
    };

    /// Where the icon font keeps its letter tiles (a rounded square with
    /// the letter cut out): U+E100 plus the distance from "0", for 0-9 and
    /// A-Z.
    const TILE_BASE: u32 = 0xE100;

    /// The badge tile of a letter or digit, if this set has tiles for it.
    #[must_use]
    pub fn tile(&self, letter: char) -> Option<char> {
        let letter = letter.to_ascii_uppercase();
        if !self.letter_tiles || !(letter.is_ascii_uppercase() || letter.is_ascii_digit()) {
            return None;
        }
        char::from_u32(Self::TILE_BASE + u32::from(letter) - u32::from('0'))
    }

    #[must_use]
    pub fn of(set: config::IconSet) -> &'static Self {
        match set {
            config::IconSet::Auto if meta::icon_font_installed() => &Self::OCTICONS,
            config::IconSet::Auto | config::IconSet::Unicode => &Self::UNICODE,
            config::IconSet::Icons => &Self::OCTICONS,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_font_has_every_icon() {
        let font = include_bytes!("../../../assets/fonts/floon-icons.ttf");
        let face = ttf_parser::Face::parse(font, 0).unwrap();
        // Destructured, so a new icon cannot be left out here.
        let Icons {
            expanded,
            collapsed,
            branch,
            add,
            close,
            split,
            share,
            panel_left,
            panel_right,
            quit,
            scroll_back,
            scroll_forward,
            list,
            history,
            sync,
            alert,
            terminal,
            search,
            expand_all,
            collapse_all,
            folders,
            database,
            folder,
            table,
            view,
            key,
            plugin,
            filter,
            run,
            console,
            lock,
            edit,
            sort_up,
            sort_down,
            letter_tiles: _,
            file_kinds: _,
        } = Icons::OCTICONS;
        let icons = [
            expanded,
            collapsed,
            branch,
            add,
            close,
            split,
            share,
            panel_left,
            panel_right,
            quit,
            scroll_back,
            scroll_forward,
            list,
            history,
            sync,
            alert,
            terminal,
            search,
            expand_all,
            collapse_all,
            folders,
            database,
            folder,
            table,
            view,
            key,
            plugin,
            filter,
            run,
            console,
            lock,
            edit,
            sort_up,
            sort_down,
        ];
        for icon in icons.iter().flat_map(|icon| icon.chars()) {
            assert!(
                face.glyph_index(icon).is_some(),
                "U+{:04X} is not in the icon font",
                u32::from(icon)
            );
        }
        for letter in ('A'..='Z').chain('0'..='9') {
            let tile = Icons::OCTICONS.tile(letter).unwrap();
            assert!(face.glyph_index(tile).is_some(), "no tile for {letter}");
        }
        assert_eq!(Icons::OCTICONS.tile('é'), None);
        assert_eq!(Icons::UNICODE.tile('A'), None);
    }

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
}
