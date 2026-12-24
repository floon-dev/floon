//! The database a project's `.env` names: `DB_*` as Laravel has them, or
//! a URL in `DB_URL` or `DATABASE_URL`. Read again every time it is used,
//! so that an edit counts at once; its password is kept only while the
//! database is open, in memory, never written elsewhere.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use protocol::DatabaseKind;
use url::Url;

use crate::target::{Place, Server, Target};

/// The environment file of a project.
#[must_use]
pub fn file(root: &Path) -> PathBuf {
    root.join(".env")
}

/// Whether the `.env` of the project at `root` says it runs in
/// production, as Laravel's `APP_ENV` does.
#[must_use]
pub fn production(root: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(file(root)) else { return false };
    parse(&text)
        .get("APP_ENV")
        .is_some_and(|env| matches!(env.to_ascii_lowercase().as_str(), "production" | "prod"))
}

/// The database the `.env` of the project at `root` names: none when it
/// names none, an error when it names one floon cannot read.
pub fn discover(root: &Path) -> Option<Result<Target, String>> {
    let text = std::fs::read_to_string(file(root)).ok()?;
    from_vars(&parse(&text), root)
}

/// The database `vars` name, files relative to `root`.
pub(crate) fn from_vars(
    vars: &HashMap<String, String>,
    root: &Path,
) -> Option<Result<Target, String>> {
    let get = |name: &str| vars.get(name).map(String::as_str).filter(|value| !value.is_empty());
    if let Some(url) = get("DB_URL").or_else(|| get("DATABASE_URL")) {
        return Some(from_url(url, root));
    }
    let connection = match get("DB_CONNECTION") {
        Some(connection) => connection.to_owned(),
        // Unset: Laravel's default, as the project's config has it.
        None => laravel_default(root).or_else(|| {
            let named = ["DB_HOST", "DB_DATABASE", "DB_USERNAME"];
            named.iter().any(|name| get(name).is_some()).then(|| "mysql".to_owned())
        })?,
    };
    let kind = match connection.as_str() {
        "mysql" => DatabaseKind::MySql,
        "mariadb" => DatabaseKind::MariaDb,
        "pgsql" | "postgres" | "postgresql" => DatabaseKind::Postgres,
        "sqlite" => DatabaseKind::Sqlite,
        other => return Some(Err(format!("{other} databases are not supported yet."))),
    };
    if kind.is_file() {
        let path = get("DB_DATABASE").unwrap_or("database/database.sqlite");
        return Some(Ok(Target { kind, place: Place::File(root.join(path)) }));
    }
    let default_port = kind.default_port().unwrap_or_default();
    let mut host = get("DB_HOST").unwrap_or("127.0.0.1").to_owned();
    let mut port = match get("DB_PORT").map(str::parse) {
        Some(Ok(port)) => port,
        Some(Err(_)) => return Some(Err("DB_PORT is not a port.".into())),
        None => default_port,
    };
    // Laravel Sail: the app reaches the database by its service's name,
    // the computer on the port forwarded to it.
    if is_service(&host) && root_has_compose(root) {
        host = "127.0.0.1".into();
        port = get("FORWARD_DB_PORT").and_then(|port| port.parse().ok()).unwrap_or(port);
    }
    let server = Server {
        host,
        port,
        database: get("DB_DATABASE").unwrap_or_default().to_owned(),
        user: get("DB_USERNAME").unwrap_or_default().to_owned(),
        password: get("DB_PASSWORD").unwrap_or_default().to_owned(),
        via: None,
    };
    Some(Ok(Target { kind, place: Place::Server(server) }))
}

/// The connection `config/database.php` takes when `DB_CONNECTION` is
/// unset: `'default' => env('DB_CONNECTION', 'mysql')`.
fn laravel_default(root: &Path) -> Option<String> {
    let config = std::fs::read_to_string(root.join("config/database.php")).ok()?;
    let after = &config[config.find("env('DB_CONNECTION'")? + "env('DB_CONNECTION'".len()..];
    let default = after.trim_start().strip_prefix(',')?.trim_start().strip_prefix('\'')?;
    Some(default[..default.find('\'')?].to_owned())
}

/// A database URL: `mysql://user:secret@host:3306/shop`, `sqlite:path`, …
pub(crate) fn from_url(text: &str, root: &Path) -> Result<Target, String> {
    let invalid = || "The database URL is not valid.".to_owned();
    if let Some(path) = text.strip_prefix("sqlite:") {
        let path = path.trim_start_matches("//");
        let path = path.split('?').next().unwrap_or_default();
        return Ok(Target { kind: DatabaseKind::Sqlite, place: Place::File(root.join(path)) });
    }
    let url = Url::parse(text).map_err(|_| invalid())?;
    let kind = match url.scheme() {
        "mysql" => DatabaseKind::MySql,
        "mariadb" => DatabaseKind::MariaDb,
        "postgres" | "postgresql" | "pgsql" => DatabaseKind::Postgres,
        other => return Err(format!("{other} databases are not supported yet.")),
    };
    let decode = |text: &str| percent_decode(text).ok_or_else(invalid);
    let server = Server {
        host: url.host_str().unwrap_or("127.0.0.1").trim_matches(['[', ']']).to_owned(),
        port: url.port().or(kind.default_port()).unwrap_or_default(),
        database: decode(url.path().trim_start_matches('/'))?,
        user: decode(url.username())?,
        password: decode(url.password().unwrap_or_default())?,
        via: None,
    };
    Ok(Target { kind, place: Place::Server(server) })
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A host named like a Docker Compose service: one word, not this computer.
fn is_service(host: &str) -> bool {
    !host.contains(['.', ':']) && host != "localhost"
}

fn root_has_compose(root: &Path) -> bool {
    ["docker-compose.yml", "docker-compose.yaml", "compose.yml", "compose.yaml"]
        .iter()
        .any(|name| root.join(name).is_file())
}

/// The variables of an environment file: `NAME=value`, with `export`,
/// quotes, comments and `${OTHER}` as dotenv has them.
#[must_use]
pub fn parse(text: &str) -> HashMap<String, String> {
    let mut vars = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line);
        if line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else { continue };
        let name = name.trim();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let value = value.trim();
        let value = if let Some(quoted) = value.strip_prefix('\'') {
            quoted.split('\'').next().unwrap_or_default().to_owned()
        } else if let Some(quoted) = value.strip_prefix('"') {
            let inner = quoted.rsplit_once('"').map_or(quoted, |(inner, _)| inner);
            expand(&inner.replace("\\n", "\n").replace("\\\"", "\""), &vars)
        } else {
            let bare = value.split(" #").next().unwrap_or_default().trim();
            expand(bare, &vars)
        };
        vars.insert(name.to_owned(), value);
    }
    vars
}

/// Fills in `${NAME}` from the variables before.
fn expand(value: &str, vars: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        out.push_str(vars.get(&after[..end]).map_or("", String::as_str));
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(target: &Target) -> &Server {
        match &target.place {
            Place::Server(server) => server,
            Place::File(_) => panic!("a file"),
        }
    }

    #[test]
    fn reads_laravel_settings() {
        let vars = parse(
            "APP_NAME=Shop\n# DB\nDB_CONNECTION=mysql\nDB_HOST=127.0.0.1\nDB_PORT=3307\n\
             DB_DATABASE=shop\nDB_USERNAME=root\nDB_PASSWORD=\"se cr#et\"\n",
        );
        let target = from_vars(&vars, Path::new("/app")).unwrap().unwrap();
        assert_eq!(target.kind, DatabaseKind::MySql);
        let server = server(&target);
        assert_eq!((server.port, server.password.as_str()), (3307, "se cr#et"));
        assert_eq!(target.describe(), "root@127.0.0.1:3307/shop");
    }

    #[test]
    fn sail_reaches_the_forwarded_port() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("compose.yaml"), "").unwrap();
        let vars = parse("DB_CONNECTION=pgsql\nDB_HOST=pgsql\nFORWARD_DB_PORT=54321\n");
        let target = from_vars(&vars, root.path()).unwrap().unwrap();
        assert_eq!((server(&target).host.as_str(), server(&target).port), ("127.0.0.1", 54321));
    }

    #[test]
    fn sqlite_defaults_to_laravels_file() {
        let vars = parse("DB_CONNECTION=sqlite\n");
        let target = from_vars(&vars, Path::new("/app")).unwrap().unwrap();
        assert_eq!(target.place, Place::File("/app/database/database.sqlite".into()));
    }

    #[test]
    fn reads_urls() {
        let vars = parse("DATABASE_URL=postgres://ana:p%40ss@db.example.com/app\n");
        let target = from_vars(&vars, Path::new("/app")).unwrap().unwrap();
        assert_eq!(target.kind, DatabaseKind::Postgres);
        assert_eq!(server(&target).password, "p@ss");
        assert_eq!(server(&target).port, 5432);
        let sqlite = from_url("sqlite:///data/app.db", Path::new("/app")).unwrap();
        assert_eq!(sqlite.place, Place::File("/data/app.db".into()));
    }

    #[test]
    fn expands_and_skips_comments() {
        let vars = parse("A=one # note\nB=${A}-two\n#C=x\nexport D='lit ${A}'\n");
        assert_eq!(vars["A"], "one");
        assert_eq!(vars["B"], "one-two");
        assert_eq!(vars["D"], "lit ${A}");
        assert!(!vars.contains_key("C"));
    }

    #[test]
    fn names_nothing_without_a_connection() {
        assert!(from_vars(&parse("APP_NAME=x\n"), Path::new("/app")).is_none());
        // Unset: as the project's config has it, else MySQL.
        let root = tempfile::tempdir().unwrap();
        let vars = parse("DB_HOST=127.0.0.1\nDB_DATABASE=umex\n");
        let target = from_vars(&vars, root.path()).unwrap().unwrap();
        assert_eq!(target.kind, DatabaseKind::MySql);
        std::fs::create_dir(root.path().join("config")).unwrap();
        let config = "<?php return [\n    'default' => env('DB_CONNECTION', 'pgsql'),\n];";
        std::fs::write(root.path().join("config/database.php"), config).unwrap();
        let target = from_vars(&vars, root.path()).unwrap().unwrap();
        assert_eq!(target.kind, DatabaseKind::Postgres);
        assert!(from_vars(&parse("APP_NAME=x\n"), Path::new("/nowhere")).is_none());

        let unsupported = from_vars(&parse("DB_CONNECTION=sqlsrv\n"), Path::new("/app"));
        assert!(unsupported.unwrap().is_err());
    }
}
