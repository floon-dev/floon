//! Reads real databases, named by the environment: run with `--ignored`
//! and
//!
//! - `FLOON_TEST_MYSQL`: a URL of a MySQL or MariaDB database, and
//!   `FLOON_TEST_MYSQL_IS_MARIADB` set for MariaDB,
//! - `FLOON_TEST_POSTGRES`: a URL of a PostgreSQL database,
//! - `FLOON_TEST_SQLITE`: the path of a SQLite file,
//! - `FLOON_TEST_SSH`: an SSH server, `user@host:port`, through which the
//!   `FLOON_TEST_MYSQL` database is reached, as that server sees it; with
//!   `FLOON_TEST_SSH_KEYS`, a folder of the keys it accepts: `client_plain`,
//!   `client_pass` (passphrase `open sesame`) and `client_rsa`. `HOME` is
//!   to be a folder of its own, without keys: its `~/.ssh` is written.
//!
//! each with a table `users` (`id` its key, `bio` text, `avatar` binary)
//! of more rows than one page, and a view.

use std::path::Path;

use database::{Databases, ENV_CONNECTION};
use protocol::{
    Access, Cell, ConnectionSettings, DatabaseKind, DatabaseReply, DatabaseRequest, Order,
    RowsQuery, SshAuth, SshSettings, Statement, StatementResult, TableKind, ValueOf,
};

async fn ask(databases: &Databases, root: &Path, request: DatabaseRequest) -> DatabaseReply {
    databases.answer(root, request).await
}

fn rows(table: &str, query: RowsQuery) -> DatabaseRequest {
    DatabaseRequest::Rows {
        project: model::ProjectId::default(),
        connection: ENV_CONNECTION.into(),
        table: table.into(),
        query,
    }
}

async fn browse(env: &str, table: &str) {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join(".env"), env).unwrap();
    let databases = Databases::new(None);

    let DatabaseReply::Connections { connections } = ask(
        &databases,
        root.path(),
        DatabaseRequest::Connections { project: model::ProjectId::default() },
    )
    .await
    else {
        panic!("no connections");
    };
    assert_eq!(connections.len(), 1);

    let tables = DatabaseRequest::Tables {
        project: model::ProjectId::default(),
        connection: ENV_CONNECTION.into(),
    };
    let DatabaseReply::Tables { tables } = ask(&databases, root.path(), tables).await else {
        panic!("no tables");
    };
    assert!(tables.iter().any(|t| t.name == table && t.kind == TableKind::Table), "{tables:?}");
    assert!(tables.iter().any(|t| t.kind == TableKind::View), "{tables:?}");

    let first = RowsQuery { offset: 0, limit: 500, order: Vec::new(), filter: String::new() };
    let started = std::time::Instant::now();
    let DatabaseReply::Rows { page } = ask(&databases, root.path(), rows(table, first)).await
    else {
        panic!("no rows");
    };
    eprintln!("{table}: first page in {:?}", started.elapsed());
    assert_eq!(page.rows.len(), 500);
    assert!(page.more);
    let id = page.columns.iter().position(|c| c.name == "id").unwrap();
    assert_eq!(page.key, vec![id]);
    assert!(page.columns[id].numeric);
    let bio = page.columns.iter().position(|c| c.name == "bio").unwrap();
    assert!(page.rows.iter().any(|row| matches!(row[bio], Cell::Cut { .. })), "no long text cut");
    assert!(page.rows.iter().any(|row| row[bio] == Cell::Null));
    let avatar = page.columns.iter().position(|c| c.name == "avatar").unwrap();
    assert!(page.rows.iter().any(|row| matches!(row[avatar], Cell::Bytes(n) if n >= 512)));

    read_whole(&databases, root.path(), table, &page).await;

    // Sorted, filtered and far into the table.
    let query = RowsQuery {
        offset: 10,
        limit: 5,
        order: vec![Order { column: "id".into(), descending: true }],
        filter: "id > 100 AND id <= 1000".into(),
    };
    let started = std::time::Instant::now();
    let DatabaseReply::Rows { page } = ask(&databases, root.path(), rows(table, query)).await
    else {
        panic!("no filtered rows");
    };
    eprintln!("{table}: a later page in {:?}", started.elapsed());
    let ids: Vec<_> = page.rows.iter().map(|row| row[id].text().unwrap().to_owned()).collect();
    assert_eq!(ids, ["990", "989", "988", "987", "986"]);

    // Nothing written, whatever the filter says.
    for filter in [
        "1 = 1; DELETE FROM users",
        "1 = 1); DELETE FROM users; SELECT (1",
        "1) INTO OUTFILE '/tmp/floon' LIMIT ? OFFSET ? -- ",
        "id IN (SELECT 1 INTO @a)",
    ] {
        let query = RowsQuery { filter: filter.into(), ..first_page() };
        let reply = ask(&databases, root.path(), rows(table, query)).await;
        assert!(matches!(reply, DatabaseReply::Failed { .. }), "{filter}: {reply:?}");
    }
    let sneaky = RowsQuery {
        order: vec![Order { column: "id; DROP TABLE users".into(), descending: false }],
        ..first_page()
    };
    let reply = ask(&databases, root.path(), rows(table, sneaky)).await;
    assert!(matches!(reply, DatabaseReply::Failed { .. }));
    let DatabaseReply::Rows { page } =
        ask(&databases, root.path(), rows(table, first_page())).await
    else {
        panic!("users gone");
    };
    assert_ne!(page.rows.len(), 0, "users gone");

    // Counted, filtered; a second statement is refused here too.
    let count = |filter: &str| DatabaseRequest::Count {
        project: model::ProjectId::default(),
        connection: ENV_CONNECTION.into(),
        table: table.into(),
        filter: filter.into(),
    };
    let reply = ask(&databases, root.path(), count("id <= 1000")).await;
    assert_eq!(reply, DatabaseReply::Count { rows: 1000, cursor: None });
    let reply = ask(&databases, root.path(), count("1 = 1; DELETE FROM users")).await;
    assert!(matches!(reply, DatabaseReply::Failed { .. }), "{reply:?}");

    // A typo says what the database says.
    let query = RowsQuery { filter: "no_such_column = 1".into(), ..first_page() };
    let DatabaseReply::Failed { message } = ask(&databases, root.path(), rows(table, query)).await
    else {
        panic!("a bad filter passed");
    };
    assert!(message.contains("no_such_column"), "{message}");
}

/// A long text of `page` whole, found by its key.
async fn read_whole(databases: &Databases, root: &Path, table: &str, page: &protocol::Page) {
    let id = page.columns.iter().position(|c| c.name == "id").unwrap();
    let bio = page.columns.iter().position(|c| c.name == "bio").unwrap();
    let cut = page.rows.iter().find(|row| matches!(row[bio], Cell::Cut { .. })).unwrap();
    let Cell::Cut { start, chars } = &cut[bio] else { unreachable!() };
    let of = ValueOf::Row {
        table: table.into(),
        key: vec![("id".into(), cut[id].text().unwrap().into())],
        column: "bio".into(),
    };
    let value = DatabaseRequest::Value {
        project: model::ProjectId::default(),
        connection: ENV_CONNECTION.into(),
        of,
    };
    let started = std::time::Instant::now();
    let reply = ask(databases, root, value).await;
    eprintln!("{table}: a value whole in {:?}", started.elapsed());
    let DatabaseReply::Value { cell: Cell::Text(whole), .. } = reply else { panic!("{reply:?}") };
    assert!(whole.starts_with(start.as_str()));
    assert_eq!(whole.chars().count() as u64, *chars);
}

fn run(sql: &str, cursor: Option<u64>, offset: u64, limit: u32) -> DatabaseRequest {
    DatabaseRequest::Run {
        project: model::ProjectId::default(),
        connection: ENV_CONNECTION.into(),
        statement: Statement { sql: sql.into(), access: Access::ReadOnly },
        cursor,
        offset,
        limit,
    }
}

/// The ids a run gave, and its cursor.
async fn ran(
    databases: &Databases,
    root: &Path,
    request: DatabaseRequest,
) -> (Vec<String>, bool, Option<u64>) {
    let reply = ask(databases, root, request).await;
    let DatabaseReply::Ran { cursor, result, .. } = reply else { panic!("{reply:?}") };
    let StatementResult::Rows { page } = &*result else { panic!("{result:?}") };
    let ids = page.rows.iter().map(|row| row[0].text().unwrap().to_owned()).collect();
    (ids, page.more, cursor)
}

/// Statements in the console: read on through a cursor, back again,
/// counted; whatever would change something is refused.
async fn console(env: &str, mysql: bool) {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join(".env"), env).unwrap();
    let databases = Databases::new(None);
    let root = root.path();
    let sql = "-- the first thousand\nSELECT id, bio FROM users WHERE id <= 1000 ORDER BY id;";

    let (ids, more, cursor) = ran(&databases, root, run(sql, None, 0, 3)).await;
    assert_eq!((ids, more), (vec!["1".to_owned(), "2".into(), "3".into()], true));
    let started = std::time::Instant::now();
    let (ids, _, again) = ran(&databases, root, run(sql, cursor, 500, 2)).await;
    eprintln!("read on in {:?}", started.elapsed());
    assert_eq!((ids, again), (vec!["501".to_owned(), "502".into()], cursor));
    let (ids, more, _) = ran(&databases, root, run(sql, cursor, 998, 5)).await;
    assert_eq!((ids, more), (vec!["999".to_owned(), "1000".into()], false));
    // Back: started again.
    let (ids, _, _) = ran(&databases, root, run(sql, cursor, 10, 1)).await;
    assert_eq!(ids, ["11"]);
    // A long text whole, from the rows the cursor read.
    for row in [993, 13] {
        let value = DatabaseRequest::Value {
            project: model::ProjectId::default(),
            connection: ENV_CONNECTION.into(),
            of: ValueOf::Result {
                statement: Statement { sql: sql.into(), access: Access::ReadOnly },
                cursor,
                row,
                column: 1,
            },
        };
        let started = std::time::Instant::now();
        let reply = ask(&databases, root, value).await;
        eprintln!("row {row}: a value whole in {:?}", started.elapsed());
        let DatabaseReply::Value { cell: Cell::Text(whole), .. } = reply else {
            panic!("{reply:?}")
        };
        assert!(whole.chars().count() > protocol::CELL_CHARS, "{whole}");
    }
    let count = DatabaseRequest::CountRun {
        project: model::ProjectId::default(),
        connection: ENV_CONNECTION.into(),
        statement: Statement { sql: sql.into(), access: Access::ReadOnly },
        cursor,
    };
    // Counted on the cursor the pages read.
    assert_eq!(ask(&databases, root, count).await, DatabaseReply::Count { rows: 1000, cursor });
    let release =
        DatabaseRequest::Release { project: model::ProjectId::default(), cursor: cursor.unwrap() };
    assert_eq!(ask(&databases, root, release).await, DatabaseReply::Done);
    // Released: a page starts it again.
    let (ids, _, fresh) = ran(&databases, root, run(sql, cursor, 5, 1)).await;
    assert_eq!(ids, ["6"]);
    assert_ne!(fresh, cursor);

    for refused in [
        "DELETE FROM users",
        "UPDATE users SET bio = NULL",
        "DROP TABLE users",
        "SELECT 1; DELETE FROM users",
        "COMMIT; DELETE FROM users",
        "COMMIT",
        "CALL p()",
        "SET @a = 1",
        "WITH x AS (SELECT 1) DELETE FROM users",
        "(SELECT * INTO OUTFILE '/tmp/floon' FROM users)",
        "PRAGMA query_only(0)",
        "EXPLAIN ANALYZE DELETE FROM users",
        "",
        "-- only a comment",
    ] {
        let reply = ask(&databases, root, run(refused, None, 0, 10)).await;
        assert!(matches!(reply, DatabaseReply::Failed { .. }), "{refused}: {reply:?}");
    }
    // MySQL runs what is in `/*! … */`: the server refuses a second
    // statement there as it prepares it.
    if mysql {
        for hidden in [
            "SELECT /*! 1; DELETE FROM users */ 1",
            "SELECT 1 /*!50000 , (SELECT 1) ; DROP TABLE users */",
        ] {
            let reply = ask(&databases, root, run(hidden, None, 0, 10)).await;
            assert!(matches!(reply, DatabaseReply::Failed { .. }), "{hidden}: {reply:?}");
        }
    }
    // A plan reads like a query.
    for explain in ["EXPLAIN SELECT * FROM users WHERE id = 1", "explain select * from users"] {
        let reply = ask(&databases, root, run(explain, None, 0, 10)).await;
        let DatabaseReply::Ran { result, .. } = &reply else { panic!("{explain}: {reply:?}") };
        let StatementResult::Rows { page } = &**result else { panic!("{explain}: {result:?}") };
        assert!(!page.columns.is_empty() && !page.rows.is_empty(), "{explain}: {page:?}");
    }
    // The database's own word: a typo.
    let reply = ask(&databases, root, run("SELECT nope FROM users", None, 0, 10)).await;
    let DatabaseReply::Failed { message } = reply else { panic!("{reply:?}") };
    assert!(message.contains("nope"), "{message}");
    let (ids, _, _) = ran(&databases, root, run("SELECT COUNT(*) FROM users", None, 0, 10)).await;
    assert_ne!(ids[0], "0", "users gone");
}

/// Tests the connection a URL names, then with a wrong password.
async fn test(kind: DatabaseKind, url: &str, server: &str) {
    let url = url::Url::parse(url).unwrap();
    let settings = ConnectionSettings {
        kind: Some(kind),
        host: url.host_str().unwrap().into(),
        port: url.port(),
        database: url.path().trim_start_matches('/').into(),
        user: url.username().into(),
        password: url.password().map(Into::into),
        ..ConnectionSettings::default()
    };
    let root = tempfile::tempdir().unwrap();
    let databases = Databases::new(None);
    let project = model::ProjectId::default();
    let request = DatabaseRequest::Test { project, settings: settings.clone() };
    let reply = ask(&databases, root.path(), request).await;
    let DatabaseReply::Tested { server: found, .. } = reply else { panic!("{reply:?}") };
    assert!(found.starts_with(server), "{found}");
    let wrong = ConnectionSettings { password: Some("wrong".into()), ..settings };
    let reply =
        ask(&databases, root.path(), DatabaseRequest::Test { project, settings: wrong }).await;
    assert_eq!(reply, DatabaseReply::Failed { message: "Wrong user or password.".into() });
}

/// The first page, unsorted, unfiltered.
fn first_page() -> RowsQuery {
    RowsQuery { offset: 0, limit: 50, order: Vec::new(), filter: String::new() }
}

/// The variable `name` of the environment, which the test needs.
fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}: see the top of this file"))
}

#[tokio::test]
#[ignore = "reads the database FLOON_TEST_MYSQL names"]
async fn mysql() {
    let url = env("FLOON_TEST_MYSQL");
    browse(&format!("DATABASE_URL={url}\n"), "users").await;
    console(&format!("DATABASE_URL={url}\n"), true).await;
    let maria = std::env::var("FLOON_TEST_MYSQL_IS_MARIADB").is_ok();
    test(DatabaseKind::MySql, &url, if maria { "MariaDB " } else { "MySQL " }).await;
}

#[tokio::test]
#[ignore = "reads the database FLOON_TEST_POSTGRES names"]
async fn postgres() {
    let url = env("FLOON_TEST_POSTGRES");
    browse(&format!("DATABASE_URL={url}\n"), "users").await;
    console(&format!("DATABASE_URL={url}\n"), false).await;
    test(DatabaseKind::Postgres, &url, "PostgreSQL ").await;
}

#[tokio::test]
#[ignore = "reads the file FLOON_TEST_SQLITE names"]
async fn sqlite() {
    let path = env("FLOON_TEST_SQLITE");
    let env = format!("DB_CONNECTION=sqlite\nDB_DATABASE={path}\n");
    browse(&env, "users").await;
    console(&env, false).await;
}

/// A database reached through SSH: trusted once, then read as any other;
/// each way to sign in, and what is said when something is wrong.
#[tokio::test]
#[ignore = "reads FLOON_TEST_MYSQL through the SSH server FLOON_TEST_SSH"]
#[allow(clippy::too_many_lines, reason = "one walk through it all, in order")]
async fn through_ssh() {
    let (ssh, keys, url) =
        (env("FLOON_TEST_SSH"), env("FLOON_TEST_SSH_KEYS"), env("FLOON_TEST_MYSQL"));
    let (user, at) = ssh.split_once('@').unwrap();
    let (ssh_host, ssh_port) = at.rsplit_once(':').unwrap();
    let url = url::Url::parse(&url).unwrap();
    let keys = Path::new(&keys);
    let project = model::ProjectId::default();
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let databases = Databases::new(None);
    let settings = |auth, key: &str, secret: Option<&str>, port: Option<u16>| ConnectionSettings {
        name: "remote".into(),
        kind: Some(DatabaseKind::MySql),
        host: url.host_str().unwrap().into(),
        port: port.or(url.port()),
        database: url.path().trim_start_matches('/').into(),
        user: url.username().into(),
        password: url.password().map(Into::into),
        ssh: Some(Box::new(SshSettings {
            host: ssh_host.into(),
            port: Some(ssh_port.parse().unwrap()),
            user: user.into(),
            auth,
            key_file: if key.is_empty() {
                String::new()
            } else {
                keys.join(key).display().to_string()
            },
            secret: secret.map(Into::into),
        })),
        ..ConnectionSettings::default()
    };
    let test = async |settings: ConnectionSettings| {
        ask(&databases, root, DatabaseRequest::Test { project, settings }).await
    };
    let plain = settings(SshAuth::Key, "client_plain", None, None);

    // Not known yet: shown, then trusted.
    let reply = test(plain.clone()).await;
    let DatabaseReply::UnknownHost { host, port, key, fingerprint } = reply else {
        panic!("{reply:?}")
    };
    assert!(fingerprint.starts_with("ED25519 SHA256:"), "{fingerprint}");
    let trust = DatabaseRequest::TrustHost { project, host, port, key };
    assert_eq!(ask(&databases, root, trust).await, DatabaseReply::Done);
    let reply = test(plain.clone()).await;
    assert!(matches!(reply, DatabaseReply::Tested { .. }), "{reply:?}");

    // Saved, and read as any database.
    let reply = ask(&databases, root, DatabaseRequest::Save { project, settings: plain }).await;
    let DatabaseReply::Saved { connection } = reply else { panic!("{reply:?}") };
    let request = DatabaseRequest::Connections { project };
    let DatabaseReply::Connections { connections } = ask(&databases, root, request).await else {
        panic!()
    };
    assert!(connections[0].target.ends_with(&format!(" via {ssh}")), "{connections:?}");
    let request = DatabaseRequest::Tables { project, connection: connection.clone() };
    let DatabaseReply::Tables { tables } = ask(&databases, root, request).await else { panic!() };
    assert!(tables.iter().any(|table| table.name == "users"));
    let query = RowsQuery { limit: 100, ..first_page() };
    let request = DatabaseRequest::Rows {
        project,
        connection: connection.clone(),
        table: "users".into(),
        query,
    };
    let DatabaseReply::Rows { page } = ask(&databases, root, request).await else { panic!() };
    assert_eq!((page.rows.len(), page.more), (100, true));
    let statement =
        Statement { sql: "SELECT id FROM users ORDER BY id".into(), access: Access::ReadOnly };
    let run = |cursor, offset| DatabaseRequest::Run {
        project,
        connection: connection.clone(),
        statement: statement.clone(),
        cursor,
        offset,
        limit: 2,
    };
    let reply = ask(&databases, root, run(None, 0)).await;
    let DatabaseReply::Ran { cursor, .. } = reply else { panic!("{reply:?}") };
    let reply = ask(&databases, root, run(cursor, 500)).await;
    let DatabaseReply::Ran { result, .. } = reply else { panic!("{reply:?}") };
    let StatementResult::Rows { page } = &*result else { panic!() };
    assert_eq!(page.rows[0][0], Cell::Number("501".into()));
    let count = DatabaseRequest::CountRun {
        project,
        connection: connection.clone(),
        statement: statement.clone(),
        cursor,
    };
    let DatabaseReply::Count { rows, .. } = ask(&databases, root, count).await else { panic!() };
    assert!(rows > 1000);

    // Each way to sign in.
    let passphrase = settings(SshAuth::Key, "client_pass", Some("open sesame"), None);
    assert!(matches!(test(passphrase).await, DatabaseReply::Tested { .. }));
    // No key file: the usual ones in ~/.ssh.
    let failed = |reply: DatabaseReply| match reply {
        DatabaseReply::Failed { message } => message,
        other => panic!("{other:?}"),
    };
    let usual = settings(SshAuth::Key, "", None, None);
    assert_eq!(failed(test(usual.clone()).await), "SSH: no key in ~/.ssh. Enter a key file.");
    let home = std::env::home_dir().unwrap().join(".ssh");
    std::fs::copy(keys.join("client_rsa"), home.join("id_rsa")).unwrap();
    assert!(matches!(test(usual).await, DatabaseReply::Tested { .. }));
    let message = failed(test(settings(SshAuth::Key, "client_pass", None, None)).await);
    assert_eq!(message, "SSH: the key file needs its passphrase.");
    let message = failed(test(settings(SshAuth::Key, "client_pass", Some("no"), None)).await);
    assert_eq!(message, "SSH: wrong passphrase, or not a private key.");
    let message = failed(test(settings(SshAuth::Key, "missing", None, None)).await);
    assert!(message.starts_with("SSH: there is no key file"), "{message}");
    let message = failed(test(settings(SshAuth::Password, "", Some("wrong"), None)).await);
    // The test server takes keys only.
    assert_eq!(message, "SSH: the server takes no passwords. Sign in with a key.");
    // The database is not where the SSH server looks.
    let message = failed(test(settings(SshAuth::Key, "client_plain", None, Some(1))).await);
    assert!(message.starts_with("Through SSH, nothing answers at"), "{message}");

    // The server's key changed since it was trusted.
    let known = std::env::home_dir().unwrap().join(".ssh/known_hosts");
    let line = std::fs::read_to_string(&known).unwrap();
    let other = std::fs::read_to_string(keys.join("client_plain.pub")).unwrap();
    let host = line.split(' ').next().unwrap();
    std::fs::write(&known, format!("{host} {other}")).unwrap();
    let message = failed(test(settings(SshAuth::Key, "client_plain", None, None)).await);
    assert!(message.contains("changed. It may be an attack"), "{message}");
}
