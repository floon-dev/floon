//! What the user set for their plugins. Kept apart from the list of
//! plugins, as secrets are among it, in a file only the user can read.

use std::{collections::BTreeMap, io, path::PathBuf};

use protocol::{PluginId, PluginSetting, PluginSettingKind, PluginValue};

/// The longest text of a setting.
const MOST_TEXT: usize = 4000;

/// A plugin's settings by id, as the plugin is told them.
pub(crate) type Values = BTreeMap<String, PluginValue>;

/// What the user set, for each plugin.
#[derive(Debug)]
pub(crate) struct Settings {
    path: PathBuf,
    set: BTreeMap<PluginId, Values>,
}

impl Settings {
    /// Those kept at `path`; none where there is no such file.
    pub(crate) fn load(path: PathBuf) -> io::Result<Self> {
        let set = match std::fs::read(&path) {
            Ok(json) => serde_json::from_slice(&json)?,
            Err(err) if err.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(err) => return Err(err),
        };
        Ok(Self { path, set })
    }

    /// Sets `setting` of `plugin`, or unsets it. Nothing changed if it
    /// cannot be saved.
    pub(crate) fn set(
        &mut self,
        plugin: &PluginId,
        setting: &str,
        value: Option<PluginValue>,
    ) -> io::Result<()> {
        let mut set = self.set.clone();
        let of = set.entry(plugin.clone()).or_default();
        match value {
            Some(value) => of.insert(setting.to_owned(), value),
            None => of.remove(setting),
        };
        self.save(set)
    }

    /// Forgets all that was set for `plugin`.
    pub(crate) fn forget(&mut self, plugin: &PluginId) -> io::Result<()> {
        if !self.set.contains_key(plugin) {
            return Ok(());
        }
        let mut set = self.set.clone();
        set.remove(plugin);
        self.save(set)
    }

    fn save(&mut self, mut set: BTreeMap<PluginId, Values>) -> io::Result<()> {
        set.retain(|_, values| !values.is_empty());
        // The file is one only the user can read: `write_atomic` makes it so.
        store::write_atomic(&self.path, &serde_json::to_vec_pretty(&set)?)?;
        self.set = set;
        Ok(())
    }

    /// What counts for `plugin`, whose `settings` are at their defaults.
    pub(crate) fn values(&self, plugin: &PluginId, settings: &[PluginSetting]) -> Values {
        let value = |setting: &PluginSetting| {
            let value = self.of(plugin, setting).or(setting.value.as_ref())?;
            Some((setting.id.clone(), value.clone()))
        };
        settings.iter().filter_map(value).collect()
    }

    /// `settings`, at their defaults, as interfaces are told of them: a
    /// secret only as set or not.
    pub(crate) fn told(&self, plugin: &PluginId, settings: &[PluginSetting]) -> Vec<PluginSetting> {
        let told = |setting: &PluginSetting| {
            let mut told = setting.clone();
            let set = self.of(plugin, setting);
            told.is_set = set.is_some();
            if setting.kind != PluginSettingKind::Secret && set.is_some() {
                told.value = set.cloned();
            }
            told
        };
        settings.iter().map(told).collect()
    }

    /// What the user set `setting` to. What no longer fits, after the
    /// plugin changed, counts as not set.
    fn of(&self, plugin: &PluginId, setting: &PluginSetting) -> Option<&PluginValue> {
        let value = self.set.get(plugin)?.get(&setting.id)?;
        fits(setting.kind, &setting.options, value).is_ok().then_some(value)
    }
}

/// Whether something of this `kind` can be `value`; else what it can be.
pub(crate) fn fits(
    kind: PluginSettingKind,
    options: &[String],
    value: &PluginValue,
) -> Result<(), String> {
    match (kind, value) {
        (PluginSettingKind::Switch, PluginValue::Switch(_))
        | (PluginSettingKind::Number, PluginValue::Number(_)) => Ok(()),
        (PluginSettingKind::Choice, PluginValue::Text(text)) if options.contains(text) => Ok(()),
        (PluginSettingKind::Text | PluginSettingKind::Secret, PluginValue::Text(text)) => {
            if text.is_empty() || text.chars().any(char::is_control) {
                Err("one line of text".to_owned())
            } else if text.len() > MOST_TEXT {
                Err(format!("at most {MOST_TEXT} characters"))
            } else {
                Ok(())
            }
        }
        (PluginSettingKind::Switch, _) => Err("on or off".to_owned()),
        (PluginSettingKind::Number, _) => Err("a whole number".to_owned()),
        (PluginSettingKind::Choice, _) => Err(format!("one of {}", options.join(", "))),
        (PluginSettingKind::Text | PluginSettingKind::Secret, _) => Err("text".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(id: &str, kind: PluginSettingKind, value: Option<PluginValue>) -> PluginSetting {
        PluginSetting {
            id: id.into(),
            title: id.into(),
            description: None,
            kind,
            options: Vec::new(),
            value,
            is_set: false,
        }
    }

    #[test]
    fn what_is_set_counts_and_a_secret_is_told_to_the_plugin_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        let plugin = PluginId("one".into());
        let number = |n| Some(PluginValue::Number(n));
        let settings = [
            setting("often", PluginSettingKind::Number, number(5)),
            setting("token", PluginSettingKind::Secret, None),
        ];
        let mut kept = Settings::load(path.clone()).unwrap();
        assert_eq!(kept.values(&plugin, &settings).len(), 1);
        kept.set(&plugin, "often", number(7)).unwrap();
        kept.set(&plugin, "token", Some(PluginValue::Text("s3cret".into()))).unwrap();

        let mut kept = Settings::load(path.clone()).unwrap();
        let values = kept.values(&plugin, &settings);
        assert_eq!(values["often"], PluginValue::Number(7));
        assert_eq!(values["token"], PluginValue::Text("s3cret".into()));
        let told = kept.told(&plugin, &settings);
        assert_eq!((told[0].value.clone(), told[0].is_set), (number(7), true));
        assert_eq!((told[1].value.clone(), told[1].is_set), (None, true));

        kept.set(&plugin, "often", None).unwrap();
        assert_eq!(kept.values(&plugin, &settings)["often"], PluginValue::Number(5));
        kept.forget(&plugin).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("s3cret"));
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_them() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        let mut kept = Settings::load(path.clone()).unwrap();
        kept.set(&PluginId("one".into()), "on", Some(PluginValue::Switch(true))).unwrap();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn what_no_longer_fits_counts_as_not_set() {
        let folder = tempfile::tempdir().unwrap();
        let mut kept = Settings::load(folder.path().join("settings.json")).unwrap();
        let plugin = PluginId("one".into());
        kept.set(&plugin, "often", Some(PluginValue::Text("daily".into()))).unwrap();
        let number = setting("often", PluginSettingKind::Number, Some(PluginValue::Number(1)));
        assert_eq!(
            kept.values(&plugin, std::slice::from_ref(&number))["often"],
            PluginValue::Number(1)
        );
        assert!(!kept.told(&plugin, &[number])[0].is_set);
    }
}
