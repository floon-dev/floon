//! What an app sends. The phone app sends the same (`src/phone/stats.ts` in
//! `floon-mobile`); both test that they read and write `EXAMPLE`.

use serde::{Deserialize, Serialize};

/// Where the server takes reports.
pub const REPORT_PATH: &str = "/v1/report";

/// Most events in a report.
const MOST_EVENTS: usize = 128;

/// What an app counted since it last reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub app: App,
    /// The app's, e.g. `0.7.0`.
    pub version: String,
    /// As Rust calls it: `linux`, `macos`, `android` or `ios`.
    pub os: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    pub events: Vec<Event>,
}

/// Which app counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum App {
    Terminal,
    Android,
    Ios,
}

/// Where an app was installed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// The command on the website.
    InstallCommand,
    /// A file from the release page, by hand.
    Download,
    Apk,
    PlayStore,
    AppStore,
    /// One that a newer app knows.
    #[serde(other)]
    Other,
}

/// Something that happened `count` times.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub name: EventName,
    /// Which of a fixed list, where the name alone does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default = "once")]
    pub count: u32,
}

fn once() -> u32 {
    1
}

/// What can be counted. A new one is added here and, in
/// [`Event::is_right`], with the values it may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventName {
    /// The app is new on this computer or phone.
    #[serde(rename = "installed")]
    Installed,
    /// The app was open, for the first time in a [`Period`].
    #[serde(rename = "opened")]
    Opened,
    /// A plugin of the public list, by its id.
    #[serde(rename = "plugin.installed")]
    PluginInstalled,
    /// One that a newer app knows.
    #[serde(other, rename = "unknown")]
    Unknown,
}

/// What `opened` is the first time in. Summed up over all who report, they
/// say how many used floon in it, without an id that tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Day,
    Week,
    Month,
}

impl Period {
    pub const ALL: [Self; 3] = [Self::Day, Self::Week, Self::Month];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }
}

impl App {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Android => "android",
            Self::Ios => "ios",
        }
    }
}

impl Source {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::InstallCommand => "install-command",
            Self::Download => "download",
            Self::Apk => "apk",
            Self::PlayStore => "play-store",
            Self::AppStore => "app-store",
            Self::Other => "other",
        }
    }
}

impl EventName {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Installed => "installed",
            Self::Opened => "opened",
            Self::PluginInstalled => "plugin.installed",
            Self::Unknown => "unknown",
        }
    }
}

impl Event {
    #[must_use]
    pub fn installed() -> Self {
        Self { name: EventName::Installed, value: None, count: 1 }
    }

    #[must_use]
    pub fn opened(period: Period) -> Self {
        Self { name: EventName::Opened, value: Some(period.name().to_owned()), count: 1 }
    }

    #[must_use]
    pub fn plugin_installed(id: &str) -> Self {
        Self { name: EventName::PluginInstalled, value: Some(id.to_owned()), count: 1 }
    }

    /// Whether it is one an app sends. Whether a plugin is in the public
    /// list is for the server to find out.
    #[must_use]
    pub fn is_right(&self) -> bool {
        match (self.name, self.value.as_deref()) {
            (EventName::Installed, None) => self.count == 1,
            (EventName::Opened, Some(value)) => {
                self.count == 1 && Period::ALL.iter().any(|period| period.name() == value)
            }
            (EventName::PluginInstalled, Some(id)) => self.count == 1 && is_id(id),
            _ => false,
        }
    }
}

/// Whether `text` could be a plugin's id.
fn is_id(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// As it is sent, over several lines.
impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&serde_json::to_string_pretty(self).map_err(|_| std::fmt::Error)?)
    }
}

impl Report {
    /// Whether it says what an app would: nothing else is ever stored.
    #[must_use]
    pub fn is_right(&self) -> bool {
        let numbers: Vec<&str> = self.version.split('.').collect();
        let number = |text: &&str| {
            (1..=4).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
        };
        numbers.len() == 3
            && numbers.iter().all(number)
            && ["linux", "macos", "android", "ios"].contains(&self.os.as_str())
            && self.events.len() <= MOST_EVENTS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The phone app's tests have the same text.
    const EXAMPLE: &str = r#"{"app":"android","version":"0.3.0","os":"android","source":"apk","events":[{"name":"installed","count":1},{"name":"opened","value":"day","count":1}]}"#;

    #[test]
    fn the_phone_app_and_floon_write_the_same() {
        let report = Report {
            app: App::Android,
            version: "0.3.0".into(),
            os: "android".into(),
            source: Some(Source::Apk),
            events: vec![Event::installed(), Event::opened(Period::Day)],
        };
        assert_eq!(serde_json::to_string(&report).unwrap(), EXAMPLE);
        assert_eq!(serde_json::from_str::<Report>(EXAMPLE).unwrap(), report);
        assert!(report.is_right());
    }

    #[test]
    fn what_a_newer_app_sends_is_read_and_left_out() {
        let text = r#"{"app":"terminal","version":"9.0.0","os":"linux","source":"brew","events":[{"name":"agent.used","value":"claude","count":3},{"name":"installed"}]}"#;
        let report: Report = serde_json::from_str(text).unwrap();
        assert_eq!(report.source, Some(Source::Other));
        let right: Vec<bool> = report.events.iter().map(Event::is_right).collect();
        assert_eq!(right, [false, true]);
    }

    #[test]
    fn only_what_an_app_says_is_right() {
        let report = |version: &str, os: &str| Report {
            app: App::Terminal,
            version: version.into(),
            os: os.into(),
            source: None,
            events: Vec::new(),
        };
        assert!(report("0.7.0", "linux").is_right());
        for (version, os) in [("0.7", "linux"), ("0.7.x", "linux"), ("0.7.0", "my laptop")] {
            assert!(!report(version, os).is_right(), "{version} {os}");
        }
        let many = Event { count: 1_000, ..Event::installed() };
        assert!(!many.is_right());
        assert!(!Event::plugin_installed("../etc").is_right());
        assert!(Event::plugin_installed("high-floon").is_right());
    }
}
