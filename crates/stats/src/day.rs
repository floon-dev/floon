//! Days, all in UTC: the same for floon and the server.

use std::{
    fmt,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

const SECONDS: u64 = 24 * 60 * 60;

/// A day, as the number of days since 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Day(pub u64);

impl Day {
    #[must_use]
    pub fn today() -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Self(now.as_secs() / SECONDS)
    }

    #[must_use]
    pub fn before(self, days: u64) -> Self {
        Self(self.0.saturating_sub(days))
    }

    /// The first day of its week, a Monday: 1970 began on a Thursday.
    #[must_use]
    pub fn week(self) -> Self {
        self.before((self.0 + 3) % 7)
    }

    /// The first day of its month.
    #[must_use]
    pub fn month(self) -> Self {
        let (_, _, day) = self.date();
        self.before(day - 1)
    }

    /// Year, month and day (Howard Hinnant's algorithm), with the year
    /// starting in March so that leap days come last.
    fn date(self) -> (u64, u64, u64) {
        let days = self.0 + 719_468;
        let (era, day) = (days / 146_097, days % 146_097);
        let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
        let day = day - (365 * year + year / 4 - year / 100);
        let month = (5 * day + 2) / 153;
        let day = day - (153 * month + 2) / 5 + 1;
        let month = if month < 10 { month + 3 } else { month - 9 };
        (year + era * 400 + u64::from(month <= 2), month, day)
    }
}

/// As `2027-01-31`.
impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = self.date();
        write!(f, "{year:04}-{month:02}-{day:02}")
    }
}

#[test]
fn days_have_dates_weeks_and_months() {
    let dates = [(0, "1970-01-01"), (11_016, "2000-02-29"), (20_819, "2027-01-01")];
    for (day, date) in dates {
        assert_eq!(Day(day).to_string(), date);
    }
    // A Friday.
    assert_eq!(Day(20_819).week().to_string(), "2026-12-28");
    assert_eq!(Day(20_819).month(), Day(20_819));
    assert_eq!(Day(20_818).month().to_string(), "2026-12-01");
    assert_eq!(Day(20_819).week().week(), Day(20_819).week());
}
