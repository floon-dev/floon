//! What floon counts of itself: how often it was installed and opened, and
//! which plugins of the public list were installed. Nothing says whose
//! numbers they are. `docs/design/stats.md` has the whole.

mod counter;
mod day;
mod report;

pub use counter::{Counter, Counting, Sent};
pub use day::Day;
pub use report::{App, Event, EventName, Period, REPORT_PATH, Report, Source};
