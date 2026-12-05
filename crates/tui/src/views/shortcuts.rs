//! The list of keyboard shortcuts, for the dialog the status bar opens.

use store::KeyConfig;

use crate::keys::label;

/// The shortcuts, a line each: the key, a tab, what it does, as
/// `Dialog::table` takes them. Shortcuts the configuration turned off are
/// left out.
#[must_use]
pub fn lines(keys: &KeyConfig) -> Vec<String> {
    let configured =
        |key: &str, what: &str| (!key.trim().is_empty()).then(|| format!("{}\t{what}", label(key)));
    let fixed = |key: &str, what: &str| Some(format!("{key}\t{what}"));
    // The keys that move between split terminals: one line, or one each
    // when they do not share their modifiers.
    let combined = arrows(keys);
    let each = combined.is_none();
    let apart = |key: &str, what: &str| each.then(|| configured(key, what)).flatten();
    [
        configured(&keys.new_tab, "Open a new tab"),
        configured(&keys.split_right, "Split the terminal to the right"),
        configured(&keys.split_down, "Split the terminal downwards"),
        configured(&keys.close_terminal, "Close the terminal (or tab, if last)"),
        combined,
        apart(&keys.focus_left, "Move to the split terminal on the left"),
        apart(&keys.focus_right, "Move to the split terminal on the right"),
        apart(&keys.focus_up, "Move to the split terminal above"),
        apart(&keys.focus_down, "Move to the split terminal below"),
        configured(&keys.switch_tab, "Switch to the previous tab"),
        configured(&keys.toggle_left, "Show or hide the projects panel"),
        configured(&keys.toggle_right, "Show or hide the files and git panel"),
        configured(&keys.toggle_sides, "Show or hide both side panels"),
        configured(&keys.screenshots, "Show or hide screenshots to paste"),
        fixed("F2 or Shift+F6", "Rename the file selected in the tree"),
        fixed("Ctrl+D", "Show the diff of the file selected in git"),
        fixed("F7 / Shift+F7", "Next / previous change in the diff view"),
        configured(&keys.quit, "Quit floon"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The keys that move between split terminals, on one line: `Alt+Arrows`
/// when they share their modifiers, as by default.
fn arrows(keys: &KeyConfig) -> Option<String> {
    let all = [&keys.focus_left, &keys.focus_right, &keys.focus_up, &keys.focus_down];
    let prefixes: Vec<Option<&str>> = all
        .iter()
        .zip(["left", "right", "up", "down"])
        .map(|(key, arrow)| {
            let key = key.trim();
            let prefix = key.len().checked_sub(arrow.len()).map(|at| key.split_at(at))?;
            prefix.1.eq_ignore_ascii_case(arrow).then_some(prefix.0)
        })
        .collect();
    let what = "Move to the split terminal that way";
    match prefixes.first() {
        Some(Some(prefix)) if prefixes.iter().all(|p| p == &Some(*prefix)) => {
            Some(format!("{}Arrows\t{what}", label(prefix)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_keys_are_listed_and_turned_off_ones_left_out() {
        let keys = KeyConfig { toggle_sides: String::new(), ..KeyConfig::default() };
        let lines = lines(&keys);
        assert_eq!(lines[0], "Alt+N\tOpen a new tab");
        assert!(!lines.iter().any(|line| line.contains("both side panels")));
        assert_eq!(lines.last().map(String::as_str), Some("Ctrl+Q\tQuit floon"));
    }

    #[test]
    fn arrows_that_share_their_modifiers_show_on_one_line() {
        let lines = lines(&KeyConfig::default());
        assert!(lines.contains(&"Alt+Arrows\tMove to the split terminal that way".to_owned()));
        let keys = KeyConfig { focus_up: "ctrl+k".into(), ..KeyConfig::default() };
        let lines = super::lines(&keys);
        assert!(lines.contains(&"Ctrl+K\tMove to the split terminal above".to_owned()));
        assert!(lines.contains(&"Alt+Left\tMove to the split terminal on the left".to_owned()));
    }
}
