//! The page with all numbers, for floon's makers.

use std::fmt::Write as _;

use rusqlite::Result;
use stats::{Day, EventName, Period};

use crate::numbers::{Line, Numbers};

const STYLE: &str = "body{font:16px/1.5 system-ui,sans-serif;max-width:860px;margin:40px auto;\
padding:0 20px;color:#211a17;background:#fbf8f5}h1{font-size:28px}h2{font-size:18px;margin:0 0 6px}\
main{display:grid;grid-template-columns:repeat(auto-fit,minmax(240px,1fr));gap:20px}\
section{background:#fff;border:1px solid #eadfd8;border-radius:14px;padding:16px 18px}\
table{width:100%;border-collapse:collapse}td{padding:3px 0}td+td{text-align:right;\
font-variant-numeric:tabular-nums}p{color:#7a6c65}\
@media(prefers-color-scheme:dark){body{background:#14161b;color:#e8e4e1}\
section{background:#1c1f26;border-color:#2c313b}p{color:#9a938f}}";

/// Everything up to `today`.
pub fn all(numbers: &Numbers, today: Day) -> Result<String> {
    let month = today.before(30);
    let installs = numbers.installs()?;
    let sums = |column, event, value, since| numbers.sums(column, event, value, since);
    let mut page = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\">\
         <meta name=\"robots\" content=\"noindex\"><title>floon in numbers</title>\
         <style>{STYLE}</style><h1>floon in numbers</h1><main>"
    );
    table(&mut page, "Installs", &installs.apps.into_iter().collect::<Vec<_>>());
    let new = sums("app", EventName::Installed, "", month)?;
    table(&mut page, "Installs, last 30 days", &new);
    let from = sums("source", EventName::Installed, "", Day(0))?;
    table(&mut page, "Installed from", &from);
    let mut plugins: Vec<Line> = installs.plugins.into_iter().collect();
    plugins.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    table(&mut page, "Plugins installed", &plugins);
    table(&mut page, "Users yesterday and today", &both(numbers, today)?);
    table(&mut page, "Users this week", &numbers.users(Period::Week, today)?);
    table(&mut page, "Users this month", &numbers.users(Period::Month, today)?);
    let day = Period::Day.name();
    let week = today.before(6);
    table(&mut page, "Opened by version, 7 days", &sums("version", EventName::Opened, day, week)?);
    table(&mut page, "Opened by system, 7 days", &sums("os", EventName::Opened, day, week)?);
    let mut days = sums("day", EventName::Opened, day, month)?;
    days.sort_by(|a, b| b.0.cmp(&a.0));
    table(&mut page, "Users by day", &days);
    let _ = write!(
        page,
        "</main><p>Until {today}, in UTC. A user is a device on which floon was opened in the \
         time, and did not turn counting off. Weeks begin on Monday.</p></html>"
    );
    Ok(page)
}

/// Yesterday is whole, today is not yet.
fn both(numbers: &Numbers, today: Day) -> Result<Vec<Line>> {
    let sum = |lines: Vec<Line>| lines.into_iter().map(|(_, count)| count).sum::<u64>();
    let today_alone = sum(numbers.users(Period::Day, today)?);
    let since_yesterday = sum(numbers.users(Period::Day, today.before(1))?);
    Ok(vec![("Yesterday".into(), since_yesterday - today_alone), ("Today".into(), today_alone)])
}

fn table(page: &mut String, title: &str, lines: &[Line]) {
    let _ = write!(page, "<section><h2>{title}</h2><table>");
    for (name, count) in lines {
        // Names are checked before they are stored; none needs escaping.
        let name = if name.is_empty() { "unknown" } else { name };
        let _ = write!(page, "<tr><td>{name}</td><td>{count}</td></tr>");
    }
    if lines.is_empty() {
        page.push_str("<tr><td>None yet</td></tr>");
    }
    page.push_str("</table></section>");
}
