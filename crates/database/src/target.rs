//! Where a database is and how to sign in: all a driver needs to open it.

use std::path::{Path, PathBuf};

use protocol::DatabaseKind;

/// A database to open.
#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    pub kind: DatabaseKind,
    pub place: Place,
}

/// Where a database is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Server(Server),
    File(PathBuf),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    pub password: String,
    /// The SSH server it is reached through: the host and port are then as
    /// that server sees them.
    pub via: Option<Hop>,
}

/// An SSH server between floon and a database server.
#[derive(Clone, PartialEq, Eq)]
pub struct Hop {
    /// As typed: a name, an address, or a `Host` of `~/.ssh/config`.
    pub host: String,
    /// None for 22, or as `~/.ssh/config` says.
    pub port: Option<u16>,
    /// None for the one `~/.ssh/config` names, else this computer's.
    pub user: Option<String>,
    pub auth: HopAuth,
}

/// How to sign in to an SSH server.
#[derive(Clone, PartialEq, Eq)]
pub enum HopAuth {
    /// A private key: none for those `~/.ssh/config` names, then the
    /// usual ones in `~/.ssh`.
    Key {
        file: Option<PathBuf>,
        passphrase: String,
    },
    Password(String),
}

impl Hop {
    /// As shown: `deploy@example.com`, or `example.com:2222`.
    #[must_use]
    pub fn describe(&self) -> String {
        let user = self.user.as_ref().map(|user| format!("{user}@")).unwrap_or_default();
        let port = self.port.map(|port| format!(":{port}")).unwrap_or_default();
        format!("{user}{}{port}", self.host)
    }
}

impl Target {
    /// Where it is, as shown: `root@127.0.0.1:3306/shop`, or the file.
    #[must_use]
    pub fn describe(&self) -> String {
        match &self.place {
            Place::Server(server) => {
                let user = if server.user.is_empty() {
                    String::new()
                } else {
                    format!("{}@", server.user)
                };
                let via = server.via.as_ref().map(|hop| format!(" via {}", hop.describe()));
                let via = via.unwrap_or_default();
                format!("{user}{}:{}/{}{via}", server.host, server.port, server.database)
            }
            Place::File(path) => path.display().to_string(),
        }
    }

    /// Where it is, in short: the host, with its port unless the usual
    /// one; the SSH server it is reached through; or the file, from
    /// `root` if in it.
    #[must_use]
    pub fn detail(&self, root: &Path) -> String {
        match &self.place {
            Place::Server(Server { via: Some(hop), .. }) => format!("via {}", hop.host),
            Place::Server(server) if Some(server.port) == self.kind.default_port() => {
                server.host.clone()
            }
            Place::Server(server) => format!("{}:{}", server.host, server.port),
            Place::File(path) => path.strip_prefix(root).unwrap_or(path).display().to_string(),
        }
    }

    /// What it is called unless named: the database, or the file's name.
    #[must_use]
    pub fn database_name(&self) -> String {
        match &self.place {
            Place::Server(server) if !server.database.is_empty() => server.database.clone(),
            Place::Server(server) => server.host.clone(),
            Place::File(path) => path
                .file_name()
                .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into()),
        }
    }
}

/// Never shows the password.
impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("database", &self.database)
            .field("user", &self.user)
            .field("via", &self.via)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Hop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hop")
            .field("at", &self.describe())
            .field("auth", &self.auth)
            .finish_non_exhaustive()
    }
}

/// Never shows the password or passphrase.
impl std::fmt::Debug for HopAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Key { file: Some(file), .. } => write!(f, "Key({})", file.display()),
            Self::Key { file: None, .. } => f.write_str("Key"),
            Self::Password(_) => f.write_str("Password"),
        }
    }
}

/// Never shows the password.
impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("kind", &self.kind)
            .field("at", &self.describe())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(port: u16, via: Option<Hop>) -> Target {
        let server = Server {
            host: "127.0.0.1".into(),
            port,
            database: "shop".into(),
            user: "root".into(),
            password: String::new(),
            via,
        };
        Target { kind: DatabaseKind::MySql, place: Place::Server(server) }
    }

    #[test]
    fn the_detail_tells_where_it_is_in_short() {
        let root = Path::new("/work/shop");
        assert_eq!(server(3306, None).detail(root), "127.0.0.1");
        assert_eq!(server(3307, None).detail(root), "127.0.0.1:3307");
        let hop = Hop {
            host: "box".into(),
            port: Some(2222),
            user: None,
            auth: HopAuth::Password(String::new()),
        };
        assert_eq!(server(3306, Some(hop)).detail(root), "via box");
        let file = |path: &str| Target {
            kind: DatabaseKind::Sqlite,
            place: Place::File(PathBuf::from(path)),
        };
        assert_eq!(file("/work/shop/database/app.sqlite").detail(root), "database/app.sqlite");
        assert_eq!(file("/data/app.sqlite").detail(root), "/data/app.sqlite");
    }
}
