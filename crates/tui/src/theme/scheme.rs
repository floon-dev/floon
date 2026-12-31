//! Themes with colors of their own, each a small file in `themes/`.
//!
//! To add one, write its file and list it in [`BUILT_IN`];
//! `docs/design/themes.md` says what is in it. The tests check that it reads
//! well.

use serde::{Deserialize, Deserializer, de::Error as _};

use super::color::{Palette, Rgb};

/// The themes floon comes with, by the name `config.toml` has for them.
const BUILT_IN: &[(&str, &str)] = &[];

/// A theme, as its file says it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Written")]
pub struct Scheme {
    /// As people read it, e.g. in a list to choose from.
    pub name: String,
    modes: Modes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Modes {
    /// Dark or light, whatever the terminal is.
    One(Box<Colors>),
    /// Follows the terminal.
    Both { dark: Box<Colors>, light: Box<Colors> },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    name: String,
    dark: Option<Box<Colors>>,
    light: Option<Box<Colors>>,
}

/// The colors a theme is mixed from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Colors {
    #[serde(deserialize_with = "color")]
    pub foreground: Rgb,
    #[serde(deserialize_with = "color")]
    pub background: Rgb,
    /// What is chosen or has the keys.
    #[serde(deserialize_with = "color")]
    pub accent: Rgb,
    /// A program runs.
    #[serde(deserialize_with = "color")]
    pub busy: Rgb,
    /// Something needs the user.
    #[serde(deserialize_with = "color")]
    pub attention: Rgb,
    #[serde(deserialize_with = "color")]
    pub danger: Rgb,
    /// Files left out of version control; a soft amber if not said.
    #[serde(default, deserialize_with = "maybe_color")]
    pub ignored: Option<Rgb>,
    /// The 16 colors programs in a terminal use: black, red, green, yellow,
    /// blue, magenta, cyan, white, then the bright ones.
    #[serde(deserialize_with = "colors")]
    pub terminal: [Rgb; 16],
}

impl Colors {
    pub fn palette(&self) -> Palette {
        Palette { foreground: self.foreground, background: self.background }
    }
}

impl TryFrom<Written> for Scheme {
    type Error = &'static str;

    fn try_from(written: Written) -> Result<Self, Self::Error> {
        let modes = match (written.dark, written.light) {
            (Some(dark), Some(light)) => Modes::Both { dark, light },
            (Some(colors), None) | (None, Some(colors)) => Modes::One(colors),
            (None, None) => return Err("a theme needs [dark], [light] or both"),
        };
        Ok(Self { name: written.name, modes })
    }
}

impl Scheme {
    /// Its colors for a dark or a light terminal.
    pub fn colors(&self, dark: bool) -> &Colors {
        match &self.modes {
            Modes::One(colors) => colors,
            Modes::Both { dark: colors, .. } if dark => colors,
            Modes::Both { light, .. } => light,
        }
    }
}

/// The theme `config.toml` names `id`; none if there is no such theme.
pub fn find(id: &str) -> Option<Scheme> {
    let (_, file) = BUILT_IN.iter().find(|(name, _)| *name == id)?;
    toml::from_str(file).inspect_err(|err| tracing::error!(%err, id, "theme not read")).ok()
}

fn color<'de, D: Deserializer<'de>>(from: D) -> Result<Rgb, D::Error> {
    parse(&String::deserialize(from)?).map_err(D::Error::custom)
}

fn maybe_color<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Rgb>, D::Error> {
    color(from).map(Some)
}

fn colors<'de, D: Deserializer<'de>>(from: D) -> Result<[Rgb; 16], D::Error> {
    let written = <[String; 16]>::deserialize(from)?;
    let mut colors = [(0, 0, 0); 16];
    for (color, written) in colors.iter_mut().zip(&written) {
        *color = parse(written).map_err(D::Error::custom)?;
    }
    Ok(colors)
}

/// Reads `#2e3440`.
fn parse(color: &str) -> Result<Rgb, String> {
    let digits = color.strip_prefix('#').filter(|digits| digits.len() == 6);
    let number = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok());
    let [_, red, green, blue] =
        number.ok_or_else(|| format!("{color:?} is not a color like \"#2e3440\""))?.to_be_bytes();
    Ok((red, green, blue))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const TRIAL: &str = r##"
        name = "Trial"
        [dark]
        foreground = "#e0e0e0"
        background = "#102030"
        accent = "#80C0ff"
        busy = "#80d080"
        attention = "#e0a060"
        danger = "#e08080"
        terminal = [
            "#000000", "#111111", "#222222", "#333333", "#444444", "#555555", "#666666", "#777777",
            "#888888", "#999999", "#aaaaaa", "#bbbbbb", "#cccccc", "#dddddd", "#eeeeee", "#ffffff",
        ]
    "##;

    pub(in crate::theme) fn trial() -> Scheme {
        toml::from_str(TRIAL).unwrap()
    }

    #[test]
    fn a_theme_with_both_follows_the_terminal() {
        let dark = TRIAL.split_once("[dark]").unwrap().1;
        let light = dark.replace("#102030", "#ffffff").replace("#e0e0e0", "#202020");
        let both: Scheme = toml::from_str(&format!("{TRIAL}\n[light]\n{light}")).unwrap();
        assert_eq!(both.colors(true).background, (0x10, 0x20, 0x30));
        assert_eq!(both.colors(false).background, (255, 255, 255));
        assert_eq!(trial().colors(false), trial().colors(true));
    }

    #[test]
    fn mistakes_in_a_file_are_told() {
        let told = |file: &str| toml::from_str::<Scheme>(file).unwrap_err().to_string();
        assert!(told("name = \"Empty\"").contains("[dark], [light] or both"));
        assert!(told(&TRIAL.replace("#102030", "navy")).contains("\"navy\" is not a color"));
        assert!(told(&TRIAL.replace("accent", "acent")).contains("acent"));
        assert!(told(&TRIAL.replace("\"#ffffff\",", "")).contains("16"));
    }

    /// How well `a` reads on `b`, from 1 to 21, as WCAG measures it.
    fn contrast(a: Rgb, b: Rgb) -> f32 {
        let light = |(r, g, b): Rgb| {
            let [r, g, b] = [r, g, b].map(|channel| {
                let channel = f32::from(channel) / 255.0;
                if channel <= 0.04 {
                    channel / 12.92
                } else {
                    ((channel + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn hard_to_read(colors: &Colors) -> Vec<&'static str> {
        let on_ground = [
            ("foreground", colors.foreground, 4.5),
            ("accent", colors.accent, 3.0),
            ("busy", colors.busy, 3.0),
            ("attention", colors.attention, 3.0),
            ("danger", colors.danger, 3.0),
        ];
        let reads = |color, least| contrast(color, colors.background) >= least;
        on_ground.iter().filter(|(_, color, least)| !reads(*color, *least)).map(|c| c.0).collect()
    }

    #[test]
    fn every_built_in_theme_is_read_and_reads_well() {
        for (id, file) in BUILT_IN {
            let scheme: Scheme = toml::from_str(file).unwrap_or_else(|err| panic!("{id}: {err}"));
            for dark in [true, false] {
                let hard = hard_to_read(scheme.colors(dark));
                assert!(hard.is_empty(), "{id}: hard to read on its background: {hard:?}");
            }
        }
        // The check itself.
        assert_eq!(hard_to_read(trial().colors(true)), [] as [&str; 0]);
        let faint: Scheme = toml::from_str(&TRIAL.replace("#80C0ff", "#203040")).unwrap();
        assert_eq!(hard_to_read(faint.colors(true)), ["accent"]);
    }

    #[test]
    fn every_file_is_listed() {
        // No folder before the first theme.
        let files = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/themes"));
        let names = files.into_iter().flatten().map(|file| file.unwrap().path());
        for file in names.filter(|path| path.extension().is_some_and(|kind| kind == "toml")) {
            let id = file.file_stem().unwrap().to_str().unwrap();
            assert!(find(id).is_some(), "{id} is not in BUILT_IN");
        }
        assert_eq!(find(config::TERMINAL_THEME), None, "the name of floon's own look");
    }
}
