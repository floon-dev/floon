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
//! each with a table `users` (`id` its key, `name`, `email`, `bio` text,
//! `avatar` binary) of more rows than one page, `orders` (`user_id` a
//! foreign key of `users`, `tax` generated from `total`), `logs` without
//! a primary key, and a view; PostgreSQL also `events`, partitioned. Changes
//! are made: seed them afresh first.
//! `tests/seed/seed.sh up` starts such databases in Docker, and
//! `tests/seed/seed.sh` seeds them again.

use std::path::Path;

use database::{Databases, ENV_CONNECTION};
use protocol::{
    Access, Cell, ColumnChange, ConnectionSettings, DatabaseKind, DatabaseReply, DatabaseRequest,
    ForeignKey, Order, RowChange, RowsQuery, SshAuth, SshSettings, Statement, StatementResult,
    TableKind, Value, ValueOf,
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

    details(&databases, root.path(), table).await;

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
/// What the database knows of `table`, without reading its rows.
async fn known(databases: &Databases, root: &Path, table: &str) -> DatabaseReply {
    let request = DatabaseRequest::Details {
        project: model::ProjectId::default(),
        connection: ENV_CONNECTION.into(),
        table: table.into(),
    };
    ask(databases, root, request).await
}

async fn details(databases: &Databases, root: &Path, table: &str) {
    let started = std::time::Instant::now();
    let DatabaseReply::Details { details } = known(databases, root, table).await else {
        panic!("no details");
    };
    eprintln!("{table}: {details:?} in {:?}", started.elapsed());
    // 1200 rows, a third with a kilobyte of binary data.
    assert!(details.data.is_some_and(|size| (300_000..5_000_000).contains(&size)), "{details:?}");
    assert!(details.indexes.is_some_and(|size| size > 8_000), "{details:?}");
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    for at in [details.created, details.changed].into_iter().flatten() {
        assert!((now - 86_400..now + 60).contains(&at), "{at}, now {now}");
    }
    assert_eq!(details.engine.is_some(), details.created.is_some());
    let DatabaseReply::Details { details: view } = known(databases, root, "active_users").await
    else {
        panic!("no details of a view");
    };
    assert_eq!((view.rows, view.data, view.indexes, view.engine), (None, None, None, None));
    for table in ["gone", "users'; DROP TABLE users; --"] {
        let reply = known(databases, root, table).await;
        assert!(matches!(reply, DatabaseReply::Failed { .. }), "{reply:?}");
    }
}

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
        statement: Statement::read(sql),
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
    let StatementResult::Rows { page, .. } = &*result else { panic!("{result:?}") };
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
            of: ValueOf::Result { statement: Statement::read(sql), cursor, row, column: 1 },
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
        statement: Statement::read(sql),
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
        let StatementResult::Rows { page, .. } = &**result else { panic!("{explain}: {result:?}") };
        assert!(!page.columns.is_empty() && !page.rows.is_empty(), "{explain}: {page:?}");
    }
    // The database's own word: a typo.
    let reply = ask(&databases, root, run("SELECT nope FROM users", None, 0, 10)).await;
    let DatabaseReply::Failed { message } = reply else { panic!("{reply:?}") };
    assert!(message.contains("nope"), "{message}");
    let (ids, _, _) = ran(&databases, root, run("SELECT COUNT(*) FROM users", None, 0, 10)).await;
    assert_ne!(ids[0], "0", "users gone");
}

/// A request of the `.env`'s database.
fn project() -> model::ProjectId {
    model::ProjectId::default()
}

/// Runs `sql` to change the database: in `transaction`, if given.
fn write(sql: &str, confirmed: bool, transaction: Option<u64>) -> DatabaseRequest {
    DatabaseRequest::Run {
        project: project(),
        connection: ENV_CONNECTION.into(),
        statement: Statement { sql: sql.into(), access: Access::ReadWrite, confirmed, transaction },
        cursor: None,
        offset: 0,
        limit: 100,
    }
}

/// The first value a statement that reads gives, as text; `None` for
/// NULL.
async fn one(
    databases: &Databases,
    root: &Path,
    sql: &str,
    transaction: Option<u64>,
) -> Option<String> {
    let mut request = run(sql, None, 0, 1);
    if let DatabaseRequest::Run { statement, .. } = &mut request {
        statement.transaction = transaction;
    }
    let reply = ask(databases, root, request).await;
    let DatabaseReply::Ran { result, .. } = reply else { panic!("{sql}: {reply:?}") };
    let StatementResult::Rows { page, .. } = &*result else { panic!("{sql}: {result:?}") };
    page.rows[0][0].text().map(str::to_owned)
}

/// How many rows a statement that writes changed.
async fn changed(databases: &Databases, root: &Path, request: DatabaseRequest) -> u64 {
    let reply = ask(databases, root, request).await;
    let DatabaseReply::Ran { result, cursor: None, .. } = &reply else { panic!("{reply:?}") };
    let StatementResult::Done { changed } = **result else { panic!("{result:?}") };
    changed
}

fn edit(table: &str, changes: Vec<RowChange>) -> DatabaseRequest {
    DatabaseRequest::Edit {
        project: project(),
        connection: ENV_CONNECTION.into(),
        table: table.into(),
        changes,
        confirmed: false,
        preview: false,
    }
}

fn key(id: &str) -> Vec<(String, String)> {
    vec![("id".into(), id.into())]
}

fn set(id: &str, column: &str, value: Value, was: Option<Value>) -> RowChange {
    RowChange::Update {
        key: key(id),
        set: vec![ColumnChange { column: column.into(), value, was }],
    }
}

fn text(text: &str) -> Value {
    Value::Text(text.into())
}

/// The `.env`'s database, as listed.
async fn listed(databases: &Databases, root: &Path) -> protocol::DatabaseConnection {
    let reply = ask(databases, root, DatabaseRequest::Connections { project: project() }).await;
    let DatabaseReply::Connections { connections } = reply else { panic!("{reply:?}") };
    connections.into_iter().next().unwrap()
}

/// Changes: refused until allowed; statements run once, each, the
/// destructive confirmed first; rows edited in one transaction, each
/// found by its key and as it was read; transactions kept open.
async fn writes(env: &str, kind: DatabaseKind) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".env"), env).unwrap();
    let databases = Databases::new(Some(dir.path().join("connections.json")));
    let root = dir.path();
    assert!(!listed(&databases, root).await.writable, "read only at first");
    let update = "UPDATE users SET name = 'Changed' WHERE id = 1";
    let reply = ask(&databases, root, write(update, false, None)).await;
    assert_eq!(
        reply,
        DatabaseReply::Failed {
            message: "Read only: allow changes to this database first.".into()
        }
    );
    let allow = |writable| DatabaseRequest::SetWritable {
        project: project(),
        connection: ENV_CONNECTION.into(),
        writable,
    };
    assert_eq!(ask(&databases, root, allow(true)).await, DatabaseReply::Done);
    assert!(listed(&databases, root).await.writable);
    // Kept: a new engine knows it.
    let again = Databases::new(Some(dir.path().join("connections.json")));
    assert!(listed(&again, root).await.writable);

    // A statement that writes runs once.
    assert_eq!(changed(&databases, root, write(update, false, None)).await, 1);
    assert_eq!(
        one(&databases, root, "SELECT name FROM users WHERE id = 1", None).await.unwrap(),
        "Changed"
    );
    let insert = "INSERT INTO logs (message) VALUES ('once')";
    let count = "SELECT COUNT(*) FROM logs";
    let before = one(&databases, root, count, None).await.unwrap();
    for (cursor, offset) in [(None, 100), (Some(424_242), 0), (Some(424_242), 100)] {
        let mut again = write(insert, false, None);
        if let DatabaseRequest::Run { cursor: asked, offset: from, .. } = &mut again {
            (*asked, *from) = (cursor, offset);
        }
        let reply = ask(&databases, root, again).await;
        assert!(matches!(reply, DatabaseReply::Failed { .. }), "{reply:?}");
    }
    assert_eq!(one(&databases, root, count, None).await.unwrap(), before, "never run again");

    // What destroys data asks first.
    let reply = ask(&databases, root, write("DELETE FROM logs", false, None)).await;
    let DatabaseReply::Confirm { message } = reply else { panic!("{reply:?}") };
    assert_eq!(message, "This deletes every row: it has no WHERE.");
    assert_eq!(one(&databases, root, count, None).await.unwrap(), before);
    assert_eq!(changed(&databases, root, write("DELETE FROM logs", true, None)).await, 1);
    // The database's own word, when it refuses.
    let bad = "INSERT INTO orders (user_id, total) VALUES (999999, 1)";
    let reply = ask(&databases, root, write(bad, false, None)).await;
    let DatabaseReply::Failed { message } = reply else { panic!("{reply:?}") };
    assert!(message.to_lowercase().contains("foreign key"), "{message}");

    // Rows a statement that writes gives, read from memory.
    if kind != DatabaseKind::MySql {
        let returning =
            "INSERT INTO logs (message) SELECT name FROM users WHERE id <= 300 RETURNING message";
        let reply = ask(&databases, root, write(returning, false, None)).await;
        let DatabaseReply::Ran { cursor: Some(cursor), result, .. } = reply else {
            panic!("{reply:?}")
        };
        let StatementResult::Rows { page, .. } = &*result else { panic!("{result:?}") };
        assert_eq!((page.rows.len(), page.more), (100, true));
        let mut next = write(returning, false, None);
        if let DatabaseRequest::Run { cursor: asked, offset, .. } = &mut next {
            (*asked, *offset) = (Some(cursor), 250);
        }
        let reply = ask(&databases, root, next).await;
        let DatabaseReply::Ran { result, .. } = reply else { panic!("{reply:?}") };
        let StatementResult::Rows { page, .. } = &*result else { panic!("{result:?}") };
        assert_eq!((page.rows.len(), page.more), (50, false));
        assert_eq!(one(&databases, root, count, None).await.unwrap(), "300", "inserted once");
    }

    edits(&databases, root, kind).await;
    transactions(&databases, root).await;
    // Read only again.
    assert_eq!(ask(&databases, root, allow(false)).await, DatabaseReply::Done);
    let reply = ask(&databases, root, edit("users", vec![set("6", "name", text("x"), None)])).await;
    assert!(matches!(reply, DatabaseReply::Failed { .. }), "{reply:?}");
    // In production, every change asks first.
    std::fs::write(dir.path().join(".env"), format!("APP_ENV=production\n{env}")).unwrap();
    assert!(listed(&databases, root).await.production);
    ask(&databases, root, allow(true)).await;
    let reply = ask(&databases, root, edit("users", vec![set("6", "name", text("x"), None)])).await;
    assert_eq!(
        reply,
        DatabaseReply::Confirm {
            message: "This project runs in production: change its database?".into()
        }
    );
    let reply =
        ask(&databases, root, write("UPDATE users SET name = 'x' WHERE id = 6", false, None)).await;
    assert!(matches!(reply, DatabaseReply::Confirm { .. }), "{reply:?}");
}

/// The columns say what they refer to, and what the database fills.
async fn columns(databases: &Databases, root: &Path) {
    let columns = DatabaseRequest::Columns {
        project: project(),
        connection: ENV_CONNECTION.into(),
        table: "orders".into(),
    };
    let reply = ask(databases, root, columns).await;
    let DatabaseReply::Columns { columns } = reply else { panic!("{reply:?}") };
    let column = |name: &str| columns.iter().find(|column| column.name == name).unwrap().clone();
    let refers = ForeignKey { table: "users".into(), column: "id".into() };
    assert_eq!(column("user_id").refers, Some(refers));
    assert!(column("tax").generated, "{:?}", column("tax"));
    assert!(column("id").auto && column("id").key);
    assert!(!column("total").generated && !column("total").auto);
}

/// Rows edited: each found by its key and as it was read, all in one
/// transaction or none; and what can't be edited says why.
async fn edits(databases: &Databases, root: &Path, kind: DatabaseKind) {
    columns(databases, root).await;
    // Previewed: said, not made.
    let mut preview = edit("users", vec![set("2", "name", text("Seen"), Some(text("User 2")))]);
    if let DatabaseRequest::Edit { preview: asked, .. } = &mut preview {
        *asked = true;
    }
    let reply = ask(databases, root, preview).await;
    assert!(
        matches!(&reply, DatabaseReply::Edited { statements, .. } if statements.len() == 1),
        "{reply:?}"
    );
    let name2 = one(databases, root, "SELECT name FROM users WHERE id = 2", None).await;
    assert_eq!(name2.as_deref(), Some("User 2"));
    // Edits: made and said as written.
    let reply = ask(
        databases,
        root,
        edit("users", vec![set("2", "name", text("O'Neil"), Some(text("User 2")))]),
    )
    .await;
    let DatabaseReply::Edited { statements, .. } = reply else { panic!("{reply:?}") };
    let q = |name: &str| kind.dialect().quote(name);
    assert_eq!(
        statements,
        [format!("UPDATE {} SET {} = 'O''Neil' WHERE {} = 2", q("users"), q("name"), q("id"))]
    );
    assert_eq!(
        one(databases, root, "SELECT name FROM users WHERE id = 2", None).await.unwrap(),
        "O'Neil"
    );
    // Changed since it was read: left as it is.
    let stale = edit("users", vec![set("2", "name", text("Mine"), Some(text("User 2")))]);
    let reply = ask(databases, root, stale).await;
    let DatabaseReply::EditFailed { change: 0, message, .. } = reply else { panic!("{reply:?}") };
    assert_eq!(message, "The row changed or is gone since it was read: reload to see it.");
    // A value set as it already is: one row found, as it should.
    let same = edit("users", vec![set("2", "name", text("O'Neil"), Some(text("O'Neil")))]);
    assert!(matches!(ask(databases, root, same).await, DatabaseReply::Edited { .. }));
    // NULL, and a case that only differs in case.
    let null = edit("users", vec![set("4", "bio", Value::Null, Some(text("Bio of user 4")))]);
    assert!(matches!(ask(databases, root, null).await, DatabaseReply::Edited { .. }));
    assert_eq!(one(databases, root, "SELECT bio FROM users WHERE id = 4", None).await, None);
    let case = edit("users", vec![set("3", "name", text("x"), Some(text("USER 3")))]);
    assert!(matches!(ask(databases, root, case).await, DatabaseReply::EditFailed { .. }));
    // All or none: the second fails, and the first is not made.
    let both = edit(
        "orders",
        vec![
            set("1", "note", text("first"), Some(Value::Null)),
            RowChange::Insert {
                values: vec![("user_id".into(), text("999999")), ("total".into(), text("1"))],
            },
        ],
    );
    let reply = ask(databases, root, both).await;
    let DatabaseReply::EditFailed { change: 1, message, statement, .. } = reply else {
        panic!("{reply:?}")
    };
    assert!(message.to_lowercase().contains("foreign key"), "{message}");
    assert!(statement.starts_with("INSERT INTO "), "{statement}");
    assert_eq!(one(databases, root, "SELECT note FROM orders WHERE id = 1", None).await, None);
    // A row added, the rest its defaults, then deleted.
    let add = edit(
        "orders",
        vec![RowChange::Insert {
            values: vec![("user_id".into(), text("7")), ("total".into(), text("10"))],
        }],
    );
    assert!(matches!(ask(databases, root, add).await, DatabaseReply::Edited { .. }));
    let id = one(databases, root, "SELECT MAX(id) FROM orders", None).await.unwrap();
    let tax = one(databases, root, &format!("SELECT tax FROM orders WHERE id = {id}"), None)
        .await
        .unwrap();
    assert!(tax.starts_with("1.9"), "{tax}");
    let delete = edit("orders", vec![RowChange::Delete { key: key(&id), was: vec![] }]);
    assert!(matches!(ask(databases, root, delete).await, DatabaseReply::Edited { .. }));
    let gone = edit("orders", vec![RowChange::Delete { key: key(&id), was: vec![] }]);
    assert!(matches!(
        ask(databases, root, gone).await,
        DatabaseReply::EditFailed { change: 0, .. }
    ));
    // What can't be edited says why.
    let generated = edit("orders", vec![set("1", "tax", text("1"), None)]);
    let reply = ask(databases, root, generated).await;
    assert_eq!(
        reply,
        DatabaseReply::Failed { message: "tax is generated: the database computes it.".into() }
    );
    for table in ["logs", "active_users"] {
        let reply = ask(
            databases,
            root,
            edit(table, vec![RowChange::Delete { key: key("1"), was: vec![] }]),
        )
        .await;
        assert_eq!(
            reply,
            DatabaseReply::Failed { message: "No primary key: rows can't be edited.".into() }
        );
    }
}

/// A transaction kept open: its changes seen in it, not outside, until
/// committed.
async fn transactions(databases: &Databases, root: &Path) {
    let begin = DatabaseRequest::Begin { project: project(), connection: ENV_CONNECTION.into() };
    let DatabaseReply::Began { transaction } = ask(databases, root, begin.clone()).await else {
        panic!()
    };
    let name5 = "SELECT name FROM users WHERE id = 5";
    let in_tx = "UPDATE users SET name = 'In a transaction' WHERE id = 5";
    assert_eq!(changed(databases, root, write(in_tx, false, Some(transaction))).await, 1);
    assert_eq!(one(databases, root, name5, Some(transaction)).await.unwrap(), "In a transaction");
    // Numbers read in it read as numbers.
    let id5 = "SELECT id, score FROM users WHERE id = 5";
    assert_eq!(one(databases, root, id5, Some(transaction)).await.as_deref(), Some("5"));
    assert_eq!(one(databases, root, name5, None).await.unwrap(), "User 5");
    // One statement at a time, in it too.
    let two = write("SELECT 1; SELECT 2", false, Some(transaction));
    assert!(matches!(ask(databases, root, two).await, DatabaseReply::Failed { .. }));
    let rollback = DatabaseRequest::Rollback { project: project(), transaction };
    assert_eq!(ask(databases, root, rollback.clone()).await, DatabaseReply::Done);
    assert!(
        matches!(ask(databases, root, rollback).await, DatabaseReply::TransactionOver { .. }),
        "over"
    );
    assert_eq!(one(databases, root, name5, None).await.unwrap(), "User 5");
    let DatabaseReply::Began { transaction } = ask(databases, root, begin).await else { panic!() };
    assert_eq!(changed(databases, root, write(in_tx, false, Some(transaction))).await, 1);
    let commit = DatabaseRequest::Commit { project: project(), transaction };
    assert_eq!(ask(databases, root, commit).await, DatabaseReply::Done);
    assert_eq!(one(databases, root, name5, None).await.unwrap(), "In a transaction");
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
    let kind = if maria { DatabaseKind::MariaDb } else { DatabaseKind::MySql };
    writes(&format!("DATABASE_URL={url}\n"), kind).await;
    test(DatabaseKind::MySql, &url, if maria { "MariaDB " } else { "MySQL " }).await;
}

#[tokio::test]
#[ignore = "reads the database FLOON_TEST_POSTGRES names"]
async fn postgres() {
    let url = env("FLOON_TEST_POSTGRES");
    browse(&format!("DATABASE_URL={url}\n"), "users").await;
    console(&format!("DATABASE_URL={url}\n"), false).await;
    writes(&format!("DATABASE_URL={url}\n"), DatabaseKind::Postgres).await;
    test(DatabaseKind::Postgres, &url, "PostgreSQL ").await;
    // A partitioned table is as large as its partitions.
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join(".env"), format!("DATABASE_URL={url}\n")).unwrap();
    let reply = known(&Databases::new(None), root.path(), "events").await;
    let DatabaseReply::Details { details } = reply else { panic!("{reply:?}") };
    assert!(details.data.is_some_and(|size| size > 400_000), "{details:?}");
    assert!(details.indexes.is_some_and(|size| size > 40_000), "{details:?}");
}

#[tokio::test]
#[ignore = "reads the file FLOON_TEST_SQLITE names"]
async fn sqlite() {
    let path = env("FLOON_TEST_SQLITE");
    let env = format!("DB_CONNECTION=sqlite\nDB_DATABASE={path}\n");
    browse(&env, "users").await;
    console(&env, false).await;
    writes(&env, DatabaseKind::Sqlite).await;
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
    let statement = Statement::read("SELECT id FROM users ORDER BY id");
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
    let StatementResult::Rows { page, .. } = &*result else { panic!() };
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
