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
    [
        configured(&keys.new_tab, "Open a new tab"),
        configured(&keys.close_tab, "Close the tab shown"),
        configured(&keys.switch_tab, "Switch to the previous tab"),
        configured(&keys.toggle_left, "Show or hide the projects panel"),
        configured(&keys.toggle_right, "Show or hide the files and git panel"),
        configured(&keys.toggle_sides, "Show or hide both side panels"),
        fixed("F2 or Shift+F6", "Rename the file selected in the tree"),
        fixed("Ctrl+D", "Show the diff of the file selected in git"),
        fixed("F7 / Shift+F7", "Next / previous change in the diff view"),
        configured(&keys.quit, "Quit floon"),
    ]
    .into_iter()
    .flatten()
    .collect()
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
}
