//! The list of keyboard shortcuts, for the dialog the status bar opens.

use config::KeyConfig;
use protocol::Plugins;

use crate::keys::label;

/// The shortcuts in a few groups, a line each: the key, a tab, what it
/// does, under a heading, as `Dialog::table` takes them. Shortcuts the
/// configuration turned off are left out, and so are groups left empty.
#[must_use]
pub fn lines(keys: &KeyConfig, plugins: &Plugins) -> Vec<String> {
    let configured =
        |key: &str, what: &str| (!key.trim().is_empty()).then(|| format!("{}\t{what}", label(key)));
    let fixed = |key: &str, what: &str| Some(format!("{key}\t{what}"));
    // The keys that move between split terminals: one line, or one each
    // when they do not share their modifiers.
    let combined = arrows(keys);
    let each = combined.is_none();
    let apart = |key: &str, what: &str| each.then(|| configured(key, what)).flatten();
    let terminals = [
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
        configured(&keys.previous_prompt, "Scroll to your last prompt, then to earlier ones"),
        configured(&keys.next_prompt, "Scroll to the next prompt, then to the end"),
    ];
    let window = [
        configured(&keys.toggle_left, "Show or hide the left sidebar"),
        configured(&keys.toggle_right, "Show or hide the right sidebar"),
        configured(&keys.toggle_sides, "Show or hide both sidebars"),
        configured(&keys.hide_projects, "Hide or show the projects marked to hide"),
        configured(&keys.screenshots, "Show or hide screenshots to paste"),
        configured(&keys.phone, "Pair a phone or computer, or see those paired"),
        configured(&keys.quit, "Quit floon"),
    ];
    let files = [
        fixed("F2 or Shift+F6", "Rename the file selected in the tree"),
        fixed("Ctrl+D", "Show the diff of the file selected in git"),
        fixed("F7 / Shift+F7", "Next / previous change in the diff view"),
    ];
    let of_plugins = plugins.commands().map(|(plugin, command)| {
        let key = keys.plugins.get(&format!("{}.{}", plugin.id, command.id))?;
        configured(key, &command.title)
    });
    let list = (!plugins.plugins.is_empty()).then_some("List what plugins can do");
    let list = list.and_then(|what| configured(&keys.plugin_commands, what));
    let mut lines = Vec::new();
    for (heading, group) in [
        ("TERMINALS AND TABS", Vec::from(terminals)),
        ("WINDOW", Vec::from(window)),
        ("FILES AND GIT", Vec::from(files)),
        ("PLUGINS", std::iter::once(list).chain(of_plugins).collect()),
    ] {
        let group: Vec<String> = group.into_iter().flatten().collect();
        if group.is_empty() {
            continue;
        }
        // A blank line between groups.
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(heading.to_owned());
        lines.extend(group);
    }
    lines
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
        let lines = lines(&keys, &Plugins::default());
        assert_eq!(lines[..2], ["TERMINALS AND TABS", "Alt+N\tOpen a new tab"]);
        assert!(!lines.iter().any(|line| line.contains("both sidebars")));
        assert!(lines.contains(&"Ctrl+Q\tQuit floon".to_owned()));
    }

    #[test]
    fn groups_are_apart_and_empty_ones_left_out() {
        let lines = lines(&KeyConfig::default(), &Plugins::default());
        let at = lines.iter().position(|line| line == "WINDOW").unwrap();
        assert_eq!(lines[at - 1], "");
        let off = KeyConfig {
            toggle_left: String::new(),
            toggle_right: String::new(),
            toggle_sides: String::new(),
            hide_projects: String::new(),
            screenshots: String::new(),
            phone: String::new(),
            quit: String::new(),
            ..KeyConfig::default()
        };
        let lines = super::lines(&off, &Plugins::default());
        assert!(!lines.iter().any(|line| line == "WINDOW"));
        assert_eq!(lines.iter().filter(|line| line.is_empty()).count(), 1);
    }

    #[test]
    fn arrows_that_share_their_modifiers_show_on_one_line() {
        let lines = lines(&KeyConfig::default(), &Plugins::default());
        assert!(lines.contains(&"Alt+Arrows\tMove to the split terminal that way".to_owned()));
        let keys = KeyConfig { focus_up: "ctrl+k".into(), ..KeyConfig::default() };
        let lines = super::lines(&keys, &Plugins::default());
        assert!(lines.contains(&"Ctrl+K\tMove to the split terminal above".to_owned()));
        assert!(lines.contains(&"Alt+Left\tMove to the split terminal on the left".to_owned()));
    }
}
