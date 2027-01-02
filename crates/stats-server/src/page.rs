//! The dashboard with all numbers, for floon's makers: `page/`, with the
//! numbers in it. Its script draws them.

use rusqlite::Result;
use serde::Serialize;
use stats::{Day, EventName, Period};

use crate::numbers::{By, Numbers, Series};

/// Where it is, and what it is made of below.
pub const PATH: &str = "/dashboard";

const HTML: &str = include_str!("page/index.html");

/// What the page shows: counts for each day `from` the first to `today`.
#[derive(Debug, Serialize)]
pub struct Shown {
    from: Day,
    today: Day,
    installs: Series,
    sources: Series,
    plugins: Series,
    /// Opened for the first time on a day, in a week and in a month.
    users: Series,
    weeks: Series,
    months: Series,
    systems: Series,
    versions: Series,
}

impl Shown {
    /// Everything up to `today`.
    pub fn of(numbers: &Numbers, today: Day) -> Result<Self> {
        let from = numbers.first_day()?.map_or(today, |first| first.min(today));
        let installs = |by| numbers.series(EventName::Installed, None, by, from, today);
        let opened = |period, by| numbers.series(EventName::Opened, Some(period), by, from, today);
        Ok(Self {
            from,
            today,
            installs: installs(By::App)?,
            sources: installs(By::Source)?,
            plugins: numbers.series(EventName::PluginInstalled, None, By::Value, from, today)?,
            users: opened(Period::Day, By::App)?,
            weeks: opened(Period::Week, By::App)?,
            months: opened(Period::Month, By::App)?,
            systems: opened(Period::Day, By::System)?,
            versions: opened(Period::Day, By::Version)?,
        })
    }

    pub fn page(&self) -> serde_json::Result<String> {
        // So that no name could end the element the numbers are in.
        let numbers = serde_json::to_string(self)?.replace('<', "\\u003c");
        Ok(HTML.replace("{{numbers}}", &numbers))
    }
}

/// A file the page uses, and its type. They hold no numbers.
#[derive(Debug, Clone, Copy)]
pub struct File {
    pub kind: &'static str,
    pub content: &'static [u8],
}

pub fn file(path: &str) -> Option<File> {
    /// One of the website's: floon's look is in one place.
    macro_rules! website {
        ($name:literal) => {
            include_bytes!(concat!("../../../website/", $name))
        };
    }
    let (kind, content): (_, &[u8]) = match path.strip_prefix(PATH)? {
        "/page.css" => ("text/css; charset=utf-8", include_bytes!("page/page.css")),
        "/page.js" => ("text/javascript; charset=utf-8", include_bytes!("page/page.js")),
        "/balloon.svg" => ("image/svg+xml", website!("favicon.svg")),
        "/flex.woff2" => ("font/woff2", website!("fonts/flex.woff2")),
        "/flex-round.woff2" => ("font/woff2", website!("fonts/flex-round.woff2")),
        _ => return None,
    };
    Some(File { kind, content })
}

#[test]
fn all_the_page_uses_is_there() {
    let style = String::from_utf8(file("/dashboard/page.css").unwrap().content.to_vec()).unwrap();
    let used: Vec<_> = [HTML, &style]
        .into_iter()
        .flat_map(|text| text.split(['"', '(', ')']))
        .filter(|part| part.starts_with('/') && part.contains('.') && !part.contains(' '))
        .collect();
    assert!(used.len() >= 5, "{used:?}");
    for path in used {
        assert!(file(path).is_some(), "{path}");
    }
}
