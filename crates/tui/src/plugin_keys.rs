//! The keys the user gave to plugins' commands. A plugin cannot choose one:
//! what a terminal needs stays the terminal's.

use std::collections::BTreeMap;

use crossterm::event::KeyEvent;
use protocol::PluginId;

use crate::keys::{KeyBinding, label};

/// Bindings by `<plugin>.<command>`, as in `[keys.plugins]`.
#[derive(Debug, Default)]
pub struct PluginKeys(BTreeMap<String, (KeyBinding, String)>);

impl PluginKeys {
    /// Those of `keys` that can be read.
    #[must_use]
    pub fn of(keys: &BTreeMap<String, String>) -> Self {
        let read = |(command, key): (&String, &String)| match KeyBinding::parse(key) {
            Ok(binding) => Some((command.clone(), (binding?, label(key)))),
            Err(err) => {
                tracing::warn!(%err, command, "invalid key binding ignored");
                None
            }
        };
        Self(keys.iter().filter_map(read).collect())
    }

    fn get(&self, plugin: &PluginId, command: &str) -> Option<&(KeyBinding, String)> {
        self.0.get(&format!("{plugin}.{command}"))
    }

    /// The key of a command, as people read it.
    #[must_use]
    pub fn label_of(&self, plugin: &PluginId, command: &str) -> Option<&str> {
        self.get(plugin, command).map(|(_, label)| label.as_str())
    }

    #[must_use]
    pub fn matches(&self, key: &KeyEvent, plugin: &PluginId, command: &str) -> bool {
        self.get(plugin, command).is_some_and(|(binding, _)| binding.matches(key))
    }
}

#[test]
fn a_key_is_a_commands_of_one_plugin() {
    use crossterm::event::{KeyCode, KeyModifiers};
    let keys = [("tests.run", "alt+t"), ("tests.stop", "nokey+x"), ("tests.watch", "")];
    let keys = keys.map(|(command, key)| (command.to_owned(), key.to_owned()));
    let keys = PluginKeys::of(&keys.into());
    let (tests, other) = (PluginId("tests".into()), PluginId("other".into()));
    let pressed = KeyEvent::new(KeyCode::Char('t'), KeyModifiers::ALT);
    assert!(keys.matches(&pressed, &tests, "run") && !keys.matches(&pressed, &other, "run"));
    assert_eq!(keys.label_of(&tests, "run"), Some("Alt+T"));
    assert!(keys.label_of(&tests, "stop").is_none() && keys.label_of(&tests, "watch").is_none());
}
