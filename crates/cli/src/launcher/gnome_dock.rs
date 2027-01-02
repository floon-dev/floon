//! The GNOME dock's pinned apps: the `favorite-apps` setting, a list of
//! desktop ids such as `['firefox.desktop', 'floon.desktop']`.

use std::process::{Command, Stdio};

use miette::miette;

use super::desktop_id;

const SCHEMA: &str = "org.gnome.shell";
const KEY: &str = "favorite-apps";

fn read() -> Option<Vec<String>> {
    let output = Command::new("gsettings")
        .args(["get", SCHEMA, KEY])
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    parse(&String::from_utf8_lossy(&output.stdout))
}

fn store(ids: &[String]) -> bool {
    Command::new("gsettings")
        .args(["set", SCHEMA, KEY, &format(ids)])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Pins the app, at the end of the dock.
pub(super) fn pin() -> miette::Result<()> {
    let id = desktop_id(meta::APP_NAME);
    let mut ids = read().ok_or_else(|| miette!("this desktop has no GNOME dock to pin to"))?;
    if ids.contains(&id) {
        return Ok(());
    }
    ids.push(id);
    if store(&ids) { Ok(()) } else { Err(miette!("could not pin to the dock")) }
}

/// Unpins the app, if it is pinned.
pub(super) fn unpin() {
    let id = desktop_id(meta::APP_NAME);
    if let Some(mut ids) = read()
        && ids.contains(&id)
    {
        ids.retain(|pinned| *pinned != id);
        store(&ids);
    }
}

/// Puts the product `new` where `old` is pinned; returns whether `old` was.
pub(super) fn replace(old: &str, new: &str) -> bool {
    let (old, new) = (desktop_id(old), desktop_id(new));
    let Some(mut ids) = read() else { return false };
    let Some(at) = ids.iter().position(|id| *id == old) else { return false };
    ids[at] = new;
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    store(&ids)
}

/// The ids of a list as gsettings prints it: `['a.desktop', 'b.desktop']`,
/// or `@as []` when empty.
fn parse(text: &str) -> Option<Vec<String>> {
    let text = text.trim();
    let text = text.strip_prefix("@as").unwrap_or(text).trim();
    let inner = text.strip_prefix('[')?.strip_suffix(']')?;
    Some(
        inner
            .split(',')
            .map(|id| id.trim().trim_matches(|c| c == '\'' || c == '"').to_owned())
            .filter(|id| !id.is_empty())
            .collect(),
    )
}

fn format(ids: &[String]) -> String {
    let quoted: Vec<String> = ids.iter().map(|id| format!("'{id}'")).collect();
    format!("[{}]", quoted.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_apps_are_read_and_written_as_gsettings_lists() {
        assert_eq!(
            parse("['firefox.desktop', 'org.gnome.Nautilus.desktop']\n").unwrap(),
            ["firefox.desktop", "org.gnome.Nautilus.desktop"]
        );
        assert_eq!(parse("@as []").unwrap(), Vec::<String>::new());
        assert!(parse("No such schema").is_none());
        let ids = vec!["a.desktop".to_owned(), "floon.desktop".to_owned()];
        assert_eq!(format(&ids), "['a.desktop', 'floon.desktop']");
        assert_eq!(parse(&format(&ids)).unwrap(), ids);
    }
}
