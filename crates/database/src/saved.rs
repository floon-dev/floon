//! The connections the user saved for projects that name none in a
//! `.env`, or more than it names. Kept in a file of their own, readable
//! only by the user, by project folder; never in the workspace, which
//! goes to other devices.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

use protocol::{ConnectionSettings, DatabaseKind, SshAuth, SshSettings};
use serde::{Deserialize, Serialize};

use crate::target::{Hop, HopAuth, Place, Server, Target};

/// A saved connection, password and all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Saved {
    pub id: String,
    pub name: String,
    pub kind: DatabaseKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default)]
    pub database: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub user: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<SavedSsh>,
}

/// The SSH server a saved connection goes through, secret and all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedSsh {
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub user: String,
    #[serde(default)]
    pub auth: SshAuth,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key_file: String,
    /// The password, or the key's passphrase.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub secret: String,
}

impl SavedSsh {
    /// The SSH server `settings` describe, checked; with `kept` as its
    /// secret unless one is given.
    fn new(settings: SshSettings, kept: String) -> Result<Self, String> {
        let host = settings.host.trim().to_owned();
        if host.is_empty() {
            return Err("Enter the SSH host.".into());
        }
        let key_file = settings.key_file.trim().to_owned();
        Ok(Self {
            host,
            port: settings.port,
            user: settings.user.trim().to_owned(),
            auth: settings.auth,
            key_file: if settings.auth == SshAuth::Key { key_file } else { String::new() },
            secret: settings.secret.unwrap_or(kept),
        })
    }

    fn hop(&self) -> Hop {
        let auth = match self.auth {
            SshAuth::Key => HopAuth::Key {
                file: Some(&self.key_file)
                    .filter(|file| !file.is_empty())
                    .map(|file| crate::ssh::expand_home(file)),
                passphrase: self.secret.clone(),
            },
            SshAuth::Password => HopAuth::Password(self.secret.clone()),
        };
        Hop {
            host: self.host.clone(),
            port: self.port,
            user: Some(self.user.clone()).filter(|user| !user.is_empty()),
            auth,
        }
    }

    /// Its settings to change; the secret stays here.
    fn settings(&self) -> SshSettings {
        SshSettings {
            host: self.host.clone(),
            port: self.port,
            user: self.user.clone(),
            auth: self.auth,
            key_file: self.key_file.clone(),
            secret: None,
        }
    }
}

/// What a saved connection keeps unless given again.
#[derive(Default)]
struct Kept {
    password: String,
    ssh_secret: String,
}

impl Kept {
    fn of(saved: &Saved) -> Self {
        Self {
            password: saved.password.clone(),
            ssh_secret: saved.ssh.as_ref().map(|ssh| ssh.secret.clone()).unwrap_or_default(),
        }
    }
}

impl Saved {
    /// The connection `settings` describe, checked, still without an id;
    /// with `kept`'s secrets unless they are given.
    fn new(root: &Path, settings: ConnectionSettings, kept: Kept) -> Result<Self, String> {
        let kind = settings.kind.ok_or("Choose the type of database.")?;
        let database = settings.database.trim().to_owned();
        let host = settings.host.trim().to_owned();
        if kind.is_file() && database.is_empty() {
            return Err("Enter the database file.".into());
        }
        if !kind.is_file() && host.is_empty() {
            return Err("Enter the host.".into());
        }
        let server = !kind.is_file();
        let ssh = match settings.ssh.filter(|_| server) {
            Some(ssh) => Some(SavedSsh::new(*ssh, kept.ssh_secret)?),
            None => None,
        };
        let mut saved = Self {
            id: String::new(),
            name: settings.name.trim().to_owned(),
            kind,
            host: if server { host } else { String::new() },
            port: settings.port.filter(|_| server),
            database,
            user: if server { settings.user.trim().to_owned() } else { String::new() },
            password: settings.password.unwrap_or(kept.password),
            ssh,
        };
        if saved.name.is_empty() {
            saved.name = saved.target(root).database_name();
        }
        Ok(saved)
    }

    /// Where it is, files relative to the project at `root`.
    pub fn target(&self, root: &Path) -> Target {
        let place = if self.kind.is_file() {
            Place::File(root.join(&self.database))
        } else {
            Place::Server(Server {
                host: self.host.clone(),
                port: self.port.or(self.kind.default_port()).unwrap_or_default(),
                database: self.database.clone(),
                user: self.user.clone(),
                password: self.password.clone(),
                via: self.ssh.as_ref().map(SavedSsh::hop),
            })
        };
        Target { kind: self.kind, place }
    }

    /// Its settings to change; the password stays here.
    pub fn settings(&self) -> ConnectionSettings {
        ConnectionSettings {
            id: Some(self.id.clone()),
            name: self.name.clone(),
            kind: Some(self.kind),
            host: self.host.clone(),
            port: self.port,
            database: self.database.clone(),
            user: self.user.clone(),
            password: None,
            ssh: self.ssh.as_ref().map(|ssh| Box::new(ssh.settings())),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Contents {
    /// The connections of each project, by its folder.
    #[serde(default)]
    projects: BTreeMap<PathBuf, Vec<Saved>>,
}

/// The saved connections, and their file; in memory only without one.
#[derive(Debug)]
pub(crate) struct SavedConnections {
    file: Option<PathBuf>,
    contents: Mutex<Option<Contents>>,
}

impl SavedConnections {
    pub fn new(file: Option<PathBuf>) -> Self {
        Self { file, contents: Mutex::new(None) }
    }

    /// The connections saved for the project at `root`.
    pub fn of(&self, root: &Path) -> Vec<Saved> {
        self.with(|contents| contents.projects.get(root).cloned().unwrap_or_default())
    }

    pub fn find(&self, root: &Path, id: &str) -> Option<Saved> {
        self.of(root).into_iter().find(|saved| saved.id == id)
    }

    /// The connection `settings` describe, checked; a saved one's
    /// password where none is given.
    pub fn connection(&self, root: &Path, settings: ConnectionSettings) -> Result<Saved, String> {
        let kept = settings.id.as_ref().and_then(|id| self.find(root, id));
        Saved::new(root, settings, kept.as_ref().map(Kept::of).unwrap_or_default())
    }

    /// Saves `settings` for the project at `root`; returns its id.
    pub fn save(&self, root: &Path, settings: ConnectionSettings) -> Result<String, String> {
        let result = self.with(|contents| {
            let list = contents.projects.entry(root.to_owned()).or_default();
            let old = settings.id.as_ref().and_then(|id| list.iter().position(|s| &s.id == id));
            let kept = old.map(|index| Kept::of(&list[index])).unwrap_or_default();
            let mut saved = Saved::new(root, settings, kept)?;
            if let Some(index) = old {
                saved.id.clone_from(&list[index].id);
                list[index] = saved.clone();
            } else {
                saved.id = next_id(list);
                list.push(saved.clone());
            }
            Ok::<_, String>(saved.id)
        })?;
        self.write()?;
        Ok(result)
    }

    pub fn remove(&self, root: &Path, id: &str) -> Result<(), String> {
        self.with(|contents| {
            if let Some(list) = contents.projects.get_mut(root) {
                list.retain(|saved| saved.id != id);
                if list.is_empty() {
                    contents.projects.remove(root);
                }
            }
        });
        self.write()
    }

    fn with<T>(&self, f: impl FnOnce(&mut Contents) -> T) -> T {
        let mut contents = self.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let contents = contents.get_or_insert_with(|| self.read());
        f(contents)
    }

    fn read(&self) -> Contents {
        let Some(file) = &self.file else { return Contents::default() };
        match std::fs::read(file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|err| {
                tracing::warn!(%err, "saved databases not readable; starting without");
                Contents::default()
            }),
            Err(_) => Contents::default(),
        }
    }

    /// Writes the file, readable only by the user.
    fn write(&self) -> Result<(), String> {
        let Some(file) = &self.file else { return Ok(()) };
        let bytes = self
            .with(|contents| serde_json::to_vec_pretty(contents))
            .map_err(|err| err.to_string())?;
        store::write_atomic(file, &bytes).map_err(|err| format!("Could not save: {err}"))
    }
}

/// An id none had before: one removed is not given again, so nothing
/// kept for it, as a console's text, passes to another.
fn next_id(list: &[Saved]) -> String {
    let taken = |id: &str| list.iter().any(|saved| saved.id == id);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let first = now.map_or(0, |now| now.as_millis());
    // As many tries as there are ids taken, and one more, find a free one.
    (first..=first + list.len() as u128)
        .map(|n| format!("saved-{n:x}"))
        .find(|id| !taken(id))
        .expect("a free id")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mysql(name: &str, password: Option<&str>) -> ConnectionSettings {
        ConnectionSettings {
            name: name.into(),
            kind: Some(DatabaseKind::MySql),
            host: "127.0.0.1".into(),
            database: "shop".into(),
            user: "root".into(),
            password: password.map(Into::into),
            ..ConnectionSettings::default()
        }
    }

    #[test]
    fn saves_keeps_the_password_and_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("databases.json");
        let root = Path::new("/app");
        let saved = SavedConnections::new(Some(file.clone()));
        let id = saved.save(root, mysql("Shop", Some("secret"))).unwrap();
        let changed = ConnectionSettings { id: Some(id.clone()), ..mysql("Live", None) };
        assert_eq!(saved.save(root, changed).unwrap(), id);

        let again = SavedConnections::new(Some(file.clone()));
        let found = again.find(root, &id).unwrap();
        assert_eq!((found.name.as_str(), found.password.as_str()), ("Live", "secret"));
        assert_eq!(found.settings().password, None);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "readable by others: {mode:o}");
        }
        again.remove(root, &id).unwrap();
        assert_eq!(again.of(root), Vec::new());
    }

    #[test]
    fn asks_for_what_is_missing() {
        let saved = SavedConnections::new(None);
        let root = Path::new("/app");
        let no_host = ConnectionSettings { host: String::new(), ..mysql("x", None) };
        assert_eq!(saved.save(root, no_host), Err("Enter the host.".into()));
        let unnamed = ConnectionSettings { name: String::new(), ..mysql("", None) };
        let id = saved.save(root, unnamed).unwrap();
        assert_eq!(saved.find(root, &id).unwrap().name, "shop");
    }
}
