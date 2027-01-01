//! The user configuration (`config.toml`).
//!
//! Every field has a default, so an empty or partial file is valid and new
//! settings never break existing configurations.
//!
//! One file for all of floon: `ui` and `keys` are the terminal interface's,
//! the rest is the service's. Each reads and follows its own part.

mod watch;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use watch::{FileWatcher, watch_file};

/// Configuration of the application.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub ui: UiConfig,
    pub keys: KeyConfig,
    pub screenshots: ScreenshotConfig,
    pub updates: UpdateConfig,
    pub remote: RemoteConfig,
    pub plugins: PluginsConfig,
}

/// Where floon finds plugins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PluginsConfig {
    /// The address of the git repository with the list of plugins that
    /// Discover searches: the public one, or one of your own.
    pub list: String,
}

impl Default for PluginsConfig {
    fn default() -> Self {
        Self { list: "https://github.com/floon-dev/plugins".into() }
    }
}

/// The screenshots listed to paste into terminals.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ScreenshotConfig {
    /// The folder screenshots are saved in, and the folders right inside
    /// it. Empty: where the system saves them (the pictures folder on
    /// Linux, the folder set in the screenshot app on macOS).
    pub folder: String,
}

/// Appearance and behaviour of the user interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct UiConfig {
    /// The colors of floon: `"terminal"` takes the text and the background
    /// of your terminal, dark or light; other themes bring colors of their
    /// own.
    pub theme: String,
    /// Short animations for menus, dialogs, panels and tabs.
    /// Always off over SSH.
    pub animations: bool,
    /// Icons of buttons: `"auto"` uses the icon font when it is installed
    /// (`floon font install`), `"icons"` always uses it, `"unicode"` uses
    /// symbols every font has.
    pub icons: IconSet,
    /// A desktop notification when an agent needs you or finishes its
    /// work while the terminal window is in the background.
    pub notifications: bool,
    /// The editor the file browser opens files in, as typed into a shell,
    /// e.g. `"micro"` or `"hx"`; the file's path follows it.
    pub editor: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            theme: TERMINAL_THEME.into(),
            animations: true,
            icons: IconSet::default(),
            notifications: true,
            editor: "nano".into(),
        }
    }
}

/// The theme that takes the terminal's colors.
pub const TERMINAL_THEME: &str = "terminal";

/// Which glyphs buttons use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IconSet {
    /// The icon font's icons when it is installed, else symbols.
    #[default]
    Auto,
    /// The icon font's icons (Octicons; any Nerd Font has them too).
    Icons,
    /// Symbols every font has.
    Unicode,
}

/// Keyboard shortcuts. Everything is also reachable with the mouse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct KeyConfig {
    /// Opens the quit dialog, e.g. `"ctrl+q"`. Empty disables the shortcut.
    pub quit: String,
    /// Switches to the project's tab shown before, e.g.
    /// `"ctrl+space"`. Pressed again within a moment, it goes on to the
    /// tabs shown before that, in a list; the tab is chosen after a short
    /// pause, with Enter, or with Esc for the one shown at first. Empty
    /// disables the shortcut.
    pub switch_tab: String,
    /// Opens a new tab in the project shown, like its "+" button, e.g.
    /// `"alt+n"`. Empty disables the shortcut.
    pub new_tab: String,
    /// Closes the active terminal, and with the last one its tab; asks
    /// first if something still runs in it, e.g. `"alt+w"`. Empty
    /// disables the shortcut.
    pub close_terminal: String,
    /// Splits the active terminal, the new one to the right, e.g.
    /// `"alt+r"`. Empty disables the shortcut.
    pub split_right: String,
    /// Splits the active terminal, the new one below, e.g. `"alt+d"`.
    /// Empty disables the shortcut.
    pub split_down: String,
    /// Moves to the split terminal on the left, e.g. `"alt+left"`. Where
    /// there is none, the key goes to the terminal, e.g. to jump between
    /// words. Empty disables the shortcut.
    pub focus_left: String,
    /// The same to the right, e.g. `"alt+right"`.
    pub focus_right: String,
    /// The same upwards, e.g. `"alt+up"`.
    pub focus_up: String,
    /// The same downwards, e.g. `"alt+down"`.
    pub focus_down: String,
    /// Scrolls an agent's terminal to your last prompt, to read the answer
    /// from its beginning, e.g. `"ctrl+up"`; pressed again, to the prompt
    /// before. In other terminals the key goes to the program. Empty
    /// disables the shortcut.
    pub previous_prompt: String,
    /// Scrolls on to the prompt after that, and after the last one to the
    /// end, e.g. `"ctrl+down"`. Empty disables the shortcut.
    pub next_prompt: String,
    /// Shows or hides the left sidebar, e.g. `"ctrl+shift+left"`. Empty disables
    /// the shortcut.
    pub toggle_left: String,
    /// Shows or hides the right sidebar, e.g. `"ctrl+shift+right"`. Empty disables
    /// the shortcut.
    pub toggle_right: String,
    /// Hides both sidebars, or shows them if both are hidden, e.g.
    /// `"ctrl+shift+up"`. Empty disables the shortcut.
    pub toggle_sides: String,
    /// Hides the projects marked to hide in their settings, or shows them
    /// again, e.g. `"ctrl+shift+down"`. Empty disables the
    /// shortcut.
    pub hide_projects: String,
    /// Shows or hides the screenshots taken since floon started, to paste
    /// them with a click, e.g. `"alt+s"`. Empty disables the shortcut.
    pub screenshots: String,
    /// Opens the Connect dialog: the devices paired, and the ways to connect,
    /// e.g. `"alt+p"`. Empty disables the shortcut.
    pub phone: String,
    /// Opens the list of your plugins' commands, e.g. `"alt+x"`; without
    /// such commands, the key goes to the terminal. Empty disables the
    /// shortcut.
    pub plugin_commands: String,
    /// Shortcuts of your plugins' commands, each as `<plugin>.<command>`,
    /// e.g. `"test-runner.run" = "alt+t"`.
    pub plugins: BTreeMap<String, String>,
}

impl Default for KeyConfig {
    fn default() -> Self {
        Self::on(cfg!(target_os = "macos"))
    }
}

impl KeyConfig {
    /// The shortcuts floon has on macOS, or elsewhere.
    #[must_use]
    pub fn on(macos: bool) -> Self {
        Self {
            quit: "ctrl+q".into(),
            switch_tab: "ctrl+space".into(),
            new_tab: "alt+n".into(),
            close_terminal: "alt+w".into(),
            split_right: "alt+r".into(),
            split_down: "alt+d".into(),
            focus_left: "alt+left".into(),
            focus_right: "alt+right".into(),
            focus_up: "alt+up".into(),
            focus_down: "alt+down".into(),
            // macOS keeps Ctrl+arrows for itself.
            previous_prompt: if macos { "alt+shift+up" } else { "ctrl+up" }.into(),
            next_prompt: if macos { "alt+shift+down" } else { "ctrl+down" }.into(),
            toggle_left: "ctrl+shift+left".into(),
            toggle_right: "ctrl+shift+right".into(),
            toggle_sides: "ctrl+shift+up".into(),
            hide_projects: "ctrl+shift+down".into(),
            screenshots: "alt+s".into(),
            phone: "alt+p".into(),
            plugin_commands: "alt+x".into(),
            plugins: BTreeMap::new(),
        }
    }
}

/// Update behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct UpdateConfig {
    /// Look for new versions in the background, on every start and every
    /// hour; for those of plugins once a day.
    pub check: bool,
    /// Install new versions in the background; they run from the next
    /// start.
    pub auto_install: bool,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self { check: true, auto_install: true }
    }
}

/// Working with floon's agents from other devices, such as a phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RemoteConfig {
    /// The relay floon and its devices reach each other through, floon's
    /// own unless changed for development and tests. It passes on only
    /// what is encrypted end to end. Devices paired through another relay
    /// pair again.
    pub relay: String,
}

impl Default for RemoteConfig {
    fn default() -> Self {
        Self { relay: meta::RELAY.to_owned() }
    }
}

/// The configuration file could not be used.
#[derive(Debug, thiserror::Error)]
#[error("invalid configuration in {path}:\n{message}")]
pub struct ConfigError {
    pub path: PathBuf,
    pub message: String,
}

impl Config {
    /// Loads `path`; a missing file yields the defaults.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let error = |message: String| ConfigError { path: path.to_owned(), message };
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|err| error(err.to_string())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(error(err.to_string())),
        }
    }

    /// JSON schema of the file, for editor completion and validation.
    #[must_use]
    pub fn json_schema() -> String {
        let schema = schemars::schema_for!(Config);
        serde_json::to_string_pretty(&schema).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Config, toml::de::Error> {
        toml::from_str(text)
    }

    #[test]
    fn partial_files_use_defaults() {
        let config = parse("[updates]\nauto_install = false\n").unwrap();
        assert!(!config.updates.auto_install);
        assert!(config.updates.check);
        assert_eq!(config.keys.quit, "ctrl+q");
    }

    #[test]
    fn a_theme_can_be_chosen() {
        assert_eq!(parse("").unwrap().ui.theme, TERMINAL_THEME);
        assert_eq!(parse("[ui]\ntheme = \"nord\"\n").unwrap().ui.theme, "nord");
    }

    #[test]
    fn icons_can_be_chosen() {
        let config = parse("[ui]\nicons = \"icons\"\nnotifications = false\n").unwrap();
        assert_eq!(config.ui.icons, IconSet::Icons);
        assert!(!config.ui.notifications);
        assert!(parse("[ui]\nicons = \"emoji\"\n").is_err());
    }

    #[test]
    fn commands_of_plugins_can_have_keys() {
        let config = parse("[keys.plugins]\n\"test-runner.run\" = \"alt+t\"\n").unwrap();
        assert_eq!(config.keys.plugins["test-runner.run"], "alt+t");
        assert_eq!(config.keys.quit, "ctrl+q");
    }

    #[test]
    fn unknown_keys_are_rejected() {
        assert!(parse("[ui]\nanimation = false\n").is_err());
    }

    #[test]
    fn missing_file_yields_defaults() {
        let config = Config::load(Path::new("/nonexistent/config.toml")).unwrap();
        assert_eq!(config, Config::default());
    }

    #[test]
    fn schema_describes_sections() {
        assert!(Config::json_schema().contains("auto_install"));
    }
}
