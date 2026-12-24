//! Changes made to a real database, scenario by scenario: run with
//! `--ignored` and `FLOON_TEST_DATABASE`, the URL of an empty database of
//! any kind, or `sqlite` for files of its own. Each test makes the tables
//! it needs, and drops them first: they can run at once, and again.
//! `tests/seed/seed.sh up` starts databases in Docker, each with an empty
//! database `changes`.

use std::path::Path;

use database::{Databases, ENV_CONNECTION};
use protocol::{
    Access, Cell, ColumnChange, ColumnInfo, DatabaseKind, DatabaseReply, DatabaseRequest, Page,
    RowChange, RowsQuery, Statement, StatementResult, Value,
};

/// A database to change, as a project's `.env` names it.
struct Db {
    dir: tempfile::TempDir,
    databases: Databases,
    kind: DatabaseKind,
}

impl Db {
    /// The database, changes allowed.
    async fn open() -> Self {
        let db = Self::read_only();
        db.allow(true).await;
        db
    }

    fn read_only() -> Self {
        let url = std::env::var("FLOON_TEST_DATABASE").expect("FLOON_TEST_DATABASE");
        let dir = tempfile::tempdir().unwrap();
        let (url, kind) = match url.split(':').next().unwrap() {
            "sqlite" => {
                let file = dir.path().join("test.sqlite");
                std::fs::write(&file, "").unwrap();
                (format!("sqlite:{}", file.display()), DatabaseKind::Sqlite)
            }
            "mysql" => (url, DatabaseKind::MySql),
            "mariadb" => (url, DatabaseKind::MariaDb),
            _ => (url, DatabaseKind::Postgres),
        };
        std::fs::write(dir.path().join(".env"), format!("DATABASE_URL={url}")).unwrap();
        let databases = Databases::new(Some(dir.path().join("connections.json")));
        Self { dir, databases, kind }
    }

    fn mysql(&self) -> bool {
        matches!(self.kind, DatabaseKind::MySql | DatabaseKind::MariaDb)
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    async fn ask(&self, request: DatabaseRequest) -> DatabaseReply {
        self.databases.answer(self.root(), request).await
    }

    async fn allow(&self, writable: bool) {
        let request =
            DatabaseRequest::SetWritable { project: project(), connection: env(), writable };
        assert_eq!(self.ask(request).await, DatabaseReply::Done);
    }

    async fn run_in(&self, sql: &str, transaction: Option<u64>) -> DatabaseReply {
        self.ask(DatabaseRequest::Run {
            project: project(),
            connection: env(),
            statement: Statement {
                sql: sql.into(),
                access: Access::ReadWrite,
                confirmed: true,
                transaction,
            },
            cursor: None,
            offset: 0,
            limit: 100,
        })
        .await
    }

    /// Runs `sql`, which is to succeed.
    async fn exec(&self, sql: &str) {
        let reply = self.run_in(sql, None).await;
        assert!(matches!(reply, DatabaseReply::Ran { .. }), "{sql}: {reply:?}");
    }

    /// Makes `table` afresh, of `columns`.
    async fn table(&self, table: &str, columns: &str) {
        self.exec(&format!("DROP TABLE IF EXISTS {table}")).await;
        self.exec(&format!("CREATE TABLE {table} ({columns})")).await;
    }

    /// The first value `sql` gives, as text.
    async fn one(&self, sql: &str) -> Option<String> {
        self.one_in(sql, None).await
    }

    async fn one_in(&self, sql: &str, transaction: Option<u64>) -> Option<String> {
        let reply = self.run_in(sql, transaction).await;
        let DatabaseReply::Ran { result, .. } = reply else { panic!("{sql}: {reply:?}") };
        let StatementResult::Rows { page, .. } = &*result else { panic!("{sql}: {result:?}") };
        page.rows.first()?.first()?.text().map(str::to_owned)
    }

    async fn page(&self, table: &str) -> Page {
        self.filtered(table, "").await
    }

    async fn filtered(&self, table: &str, filter: &str) -> Page {
        let query = RowsQuery { offset: 0, limit: 100, order: Vec::new(), filter: filter.into() };
        let request = DatabaseRequest::Rows {
            project: project(),
            connection: env(),
            table: table.into(),
            query,
        };
        let reply = self.ask(request).await;
        let DatabaseReply::Rows { page } = reply else { panic!("{table} {filter}: {reply:?}") };
        (*page).clone()
    }

    async fn edit(&self, table: &str, changes: Vec<RowChange>) -> DatabaseReply {
        self.ask(DatabaseRequest::Edit {
            project: project(),
            connection: env(),
            table: table.into(),
            changes,
            confirmed: false,
            preview: false,
        })
        .await
    }

    /// Makes `changes`, which are to succeed.
    async fn edited(&self, table: &str, changes: Vec<RowChange>) {
        let reply = self.edit(table, changes.clone()).await;
        assert!(matches!(reply, DatabaseReply::Edited { .. }), "{changes:?}: {reply:?}");
    }

    /// Makes `changes`, which are to fail: why.
    async fn refused(&self, table: &str, changes: Vec<RowChange>) -> String {
        match self.edit(table, changes.clone()).await {
            DatabaseReply::EditFailed { message, .. } | DatabaseReply::Failed { message } => {
                message
            }
            reply => panic!("{changes:?}: {reply:?}"),
        }
    }

    async fn begin(&self) -> DatabaseReply {
        self.ask(DatabaseRequest::Begin { project: project(), connection: env() }).await
    }

    async fn begun(&self) -> u64 {
        let reply = self.begin().await;
        let DatabaseReply::Began { transaction } = reply else { panic!("{reply:?}") };
        transaction
    }

    async fn commit(&self, transaction: u64) -> DatabaseReply {
        self.ask(DatabaseRequest::Commit { project: project(), transaction }).await
    }

    async fn rollback(&self, transaction: u64) -> DatabaseReply {
        self.ask(DatabaseRequest::Rollback { project: project(), transaction }).await
    }
}

fn project() -> model::ProjectId {
    model::ProjectId::default()
}

fn env() -> String {
    ENV_CONNECTION.into()
}

fn text(text: &str) -> Value {
    Value::Text(text.into())
}

fn key(value: &str) -> Vec<(String, String)> {
    vec![("id".into(), value.into())]
}

fn set(id: &str, column: &str, value: Value, was: Option<Value>) -> RowChange {
    let set = vec![ColumnChange { column: column.into(), value, was }];
    RowChange::Update { key: key(id), set }
}

fn insert(values: &[(&str, &str)]) -> RowChange {
    let values = values.iter().map(|(name, value)| ((*name).into(), text(value))).collect();
    RowChange::Insert { values }
}

fn column<'a>(page: &'a Page, name: &str) -> (usize, &'a ColumnInfo) {
    page.columns.iter().enumerate().find(|(_, column)| column.name == name).expect(name)
}

fn cell<'a>(page: &'a Page, row: usize, name: &str) -> &'a Cell {
    &page.rows[row][column(page, name).0]
}

/// Every type's values: set to another, guarded by the value as read,
/// and set back to what was read: the same value again.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_value_of_every_type_is_set_and_set_back() {
    let db = Db::open().await;
    // Type, a first value and another, as SQL and as typed.
    let common: &[(&str, &str, &str)] = &[
        ("INTEGER", "1", "-7"),
        ("BIGINT", "9007199254740993", "9007199254740995"),
        ("DECIMAL(12,4)", "10.5000", "0.0001"),
        ("VARCHAR(50)", "'it''s'", "a \\ \"b\" 'c' `d` ü 🎈"),
        ("CHAR(5)", "'ab'", "xyz"),
        ("TEXT", "'one'", "two\nlines\tand a tab"),
        ("DATE", "'2024-01-31'", "2025-12-24"),
    ];
    let own: &[(&str, &str, &str)] = match db.kind {
        DatabaseKind::MySql | DatabaseKind::MariaDb => &[
            ("DOUBLE", "0.1", "1e100"),
            ("FLOAT", "0.1", "2.5"),
            ("TINYINT(1)", "1", "0"),
            ("ENUM('a','b')", "'a'", "b"),
            ("SET('a','b')", "'a'", "a,b"),
            ("DATETIME(3)", "'2024-01-31 10:20:30.123'", "2025-12-24 00:00:00.500"),
            ("TIMESTAMP NULL", "'2024-01-31 10:20:30'", "2025-12-24 00:00:00"),
            ("TIME", "'10:20:30'", "-01:00:00"),
            ("YEAR", "2024", "1999"),
            ("JSON", "'{\"a\": 1}'", "{\"b\": [1, 2]}"),
        ],
        DatabaseKind::Postgres => &[
            ("DOUBLE PRECISION", "0.1", "1e+100"),
            ("REAL", "0.1", "2.5"),
            ("BOOLEAN", "true", "false"),
            (
                "UUID",
                "'00000000-0000-0000-0000-000000000001'",
                "00000000-0000-0000-0000-000000000002",
            ),
            ("JSON", "'{\"a\":   1}'", "{\"b\": [1,  2]}"),
            ("JSONB", "'{\"a\": 1}'", "{\"b\": [1, 2]}"),
            ("TEXT[]", "'{a,b}'", "{c,\"d e\"}"),
            ("VARCHAR(5)[]", "'{a,b}'", "{c}"),
            ("INTERVAL", "'1 day'", "02:00:00"),
            ("TIMESTAMP(3)", "'2024-01-31 10:20:30.123'", "2025-12-24 00:00:00.5"),
            ("TIMESTAMPTZ", "'2024-01-31 10:20:30+02'", "2025-12-24 00:00:00+00"),
            ("TIME", "'10:20:30'", "01:00:00"),
            ("INET", "'10.0.0.1'", "10.0.0.2/32"),
            ("BIT(4)", "'1010'", "0001"),
            ("BIT VARYING(4)", "'10'", "0001"),
            ("INT4RANGE", "'[1,5)'", "[2,3)"),
            ("MONEY", "'12.50'", "$1.00"),
        ],
        DatabaseKind::Sqlite => &[
            ("REAL", "1.0", "0.30000000000000004"),
            ("REAL", "1e20", "2.5"),
            ("DOUBLE", "-0.1", "1e-9"),
            ("BOOLEAN", "1", "0"),
            ("DATETIME", "'2024-01-31 10:20:30'", "2025-12-24 00:00:00"),
            ("NUMERIC", "3.0", "4.25"),
        ],
    };
    let mut wrong = Vec::new();
    for (index, (type_name, first, other)) in common.iter().chain(own).enumerate() {
        let table = format!("t_types_{index}");
        db.table(&table, &format!("id INTEGER NOT NULL PRIMARY KEY, v {type_name}")).await;
        db.exec(&format!("INSERT INTO {table} VALUES (1, {first})")).await;
        let read = cell(&db.page(&table).await, 0, "v").clone();
        let was = Value::of(&read);
        let there = db.edit(&table, vec![set("1", "v", text(other), was.clone())]).await;
        if !matches!(there, DatabaseReply::Edited { .. }) {
            wrong.push(format!("{type_name} {read:?} to {other}: {there:?}"));
            continue;
        }
        let now = cell(&db.page(&table).await, 0, "v").clone();
        if now.text().map(str::trim_end) != Some(other) && *type_name != "JSONB" {
            wrong.push(format!("{type_name}: {other:?} reads {now:?}"));
        }
        let back = db.edit(&table, vec![set("1", "v", was.unwrap(), Value::of(&now))]).await;
        if !matches!(back, DatabaseReply::Edited { .. }) {
            wrong.push(format!("{type_name} {now:?} back to {read:?}: {back:?}"));
            continue;
        }
        let again = cell(&db.page(&table).await, 0, "v").clone();
        if again != read {
            wrong.push(format!("{type_name}: {read:?} came back as {again:?}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// Too long for its column: refused, never cut without a word.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_value_too_long_is_refused_never_cut() {
    let db = Db::open().await;
    if db.kind == DatabaseKind::Sqlite {
        return; // Has no lengths.
    }
    for (index, type_name) in ["VARCHAR(5)", "CHAR(5)"].iter().enumerate() {
        let table = format!("t_long_{index}");
        db.table(&table, &format!("id INTEGER NOT NULL PRIMARY KEY, v {type_name}")).await;
        db.exec(&format!("INSERT INTO {table} VALUES (1, 'abc')")).await;
        db.refused(&table, vec![set("1", "v", text("abcdefgh"), None)]).await;
        db.refused(&table, vec![insert(&[("id", "2"), ("v", "abcdefgh")])]).await;
        assert_eq!(db.page(&table).await.rows.len(), 1);
    }
}

/// A column with a default the database computes is no generated column.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_computed_default_is_editable_and_a_generated_column_is_not() {
    let db = Db::open().await;
    db.table(
        "t_defaults",
        "id INTEGER NOT NULL PRIMARY KEY, n INTEGER, \
         made TIMESTAMP DEFAULT CURRENT_TIMESTAMP, twice INTEGER GENERATED ALWAYS AS (n * 2) STORED",
    )
    .await;
    db.edited("t_defaults", vec![insert(&[("id", "1"), ("n", "4")])]).await;
    let page = db.page("t_defaults").await;
    assert!(!column(&page, "made").1.generated, "{:?}", column(&page, "made").1);
    assert!(column(&page, "twice").1.generated);
    assert_ne!(cell(&page, 0, "made"), &Cell::Null);
    db.edited("t_defaults", vec![set("1", "made", text("2024-01-02 03:04:05"), None)]).await;
    let refused = db.refused("t_defaults", vec![set("1", "twice", text("9"), None)]).await;
    assert_eq!(refused, "twice is generated: the database computes it.");
}

/// Someone changed the value since it was read, if only by a letter's
/// case or a space: it is left as they made it.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_value_changed_since_is_left_as_it_is() {
    let db = Db::open().await;
    db.table("t_stale", "id INTEGER NOT NULL PRIMARY KEY, v VARCHAR(20), n INTEGER").await;
    db.exec("INSERT INTO t_stale VALUES (1, 'Ann', 1), (2, 'Bea', 2)").await;
    for (theirs, read) in [("'ANN'", "Ann"), ("'Ann '", "Ann"), ("'Änn'", "Ann"), ("NULL", "Ann")]
    {
        db.exec(&format!("UPDATE t_stale SET v = {theirs} WHERE id = 1")).await;
        // With a change before it, which is not made either.
        let changes = vec![
            set("2", "n", text("99"), Some(text("2"))),
            set("1", "v", text("Mine"), Some(text(read))),
        ];
        let reply = db.edit("t_stale", changes).await;
        assert!(
            matches!(reply, DatabaseReply::EditFailed { change: 1, .. }),
            "{theirs}: {reply:?}"
        );
        assert_eq!(db.one("SELECT n FROM t_stale WHERE id = 2").await.unwrap(), "2");
    }
    let reply = db.edit("t_stale", vec![set("1", "v", text("x"), Some(Value::Null))]).await;
    assert!(matches!(reply, DatabaseReply::Edited { .. }), "NULL still: {reply:?}");
    let gone = RowChange::Delete { key: key("77"), was: vec![] };
    assert!(matches!(db.edit("t_stale", vec![gone]).await, DatabaseReply::EditFailed { .. }));
    // A row deleted only while as it was read.
    let read = |v: &str| {
        let was = vec![("id".into(), text("2")), ("v".into(), text(v)), ("n".into(), text("2"))];
        RowChange::Delete { key: key("2"), was }
    };
    db.exec("UPDATE t_stale SET v = 'BEA' WHERE id = 2").await;
    let reply = db.edit("t_stale", vec![read("Bea")]).await;
    assert!(matches!(reply, DatabaseReply::EditFailed { change: 0, .. }), "{reply:?}");
    assert_eq!(db.one("SELECT v FROM t_stale WHERE id = 2").await.unwrap(), "BEA");
    db.edited("t_stale", vec![read("BEA")]).await;
    assert_eq!(db.one("SELECT COUNT(*) FROM t_stale WHERE id = 2").await.unwrap(), "0");
}

/// Rows are found by exactly their key, whatever it holds.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_row_is_found_by_exactly_its_key() {
    let db = Db::open().await;
    // Next to each other past 2^53, where a double can't tell them apart.
    for (index, type_name) in ["BIGINT", "DECIMAL(30,0)"].iter().enumerate() {
        if db.kind == DatabaseKind::Sqlite && index == 1 {
            continue; // Keeps such numbers as doubles.
        }
        let table = format!("t_big_{index}");
        db.table(&table, &format!("id {type_name} NOT NULL PRIMARY KEY, v TEXT")).await;
        db.exec(&format!(
            "INSERT INTO {table} VALUES (9007199254740992, 'a'), (9007199254740993, 'b')"
        ))
        .await;
        db.edited(&table, vec![set("9007199254740993", "v", text("B"), None)]).await;
        db.edited(&table, vec![RowChange::Delete { key: key("9007199254740992"), was: vec![] }])
            .await;
        // Gone: its neighbour is not taken for it.
        db.refused(&table, vec![RowChange::Delete { key: key("9007199254740992"), was: vec![] }])
            .await;
        assert_eq!(db.one(&format!("SELECT v FROM {table}")).await.unwrap(), "B");
    }
    // A key of text that is hard to write, of two columns oddly named.
    let quote = |name: &str| db.kind.dialect().quote(name);
    let (table, a, b) = (quote("t odd \"`' name"), quote("a b"), quote("select"));
    db.table(
        &table,
        &format!("{a} VARCHAR(50) NOT NULL, {b} INTEGER NOT NULL, v TEXT, PRIMARY KEY ({a}, {b})"),
    )
    .await;
    let odd = "x' OR 1=1 -- \\";
    let keyed =
        |n: &str| vec![("a b".to_owned(), odd.to_owned()), ("select".to_owned(), n.to_owned())];
    for n in ["1", "2"] {
        db.edited("t odd \"`' name", vec![insert(&[("a b", odd), ("select", n), ("v", "old")])])
            .await;
    }
    let update = RowChange::Update {
        key: keyed("2"),
        set: vec![ColumnChange { column: "v".into(), value: text("new"), was: Some(text("old")) }],
    };
    db.edited("t odd \"`' name", vec![update]).await;
    db.edited("t odd \"`' name", vec![RowChange::Delete { key: keyed("1"), was: vec![] }]).await;
    let page = db.page("t odd \"`' name").await;
    assert_eq!(
        page.rows,
        [[Cell::Text(odd.into()), Cell::Number("2".into()), Cell::Text("new".into())]]
    );
    // Half a key finds no row.
    let half = RowChange::Delete { key: keyed("2")[..1].to_vec(), was: vec![] };
    db.refused("t odd \"`' name", vec![half]).await;
}

/// SQLite's columns without a type hold values of any.
#[tokio::test]
#[ignore = "needs a database"]
async fn sqlite_columns_without_a_type_are_edited() {
    let db = Db::open().await;
    if db.kind != DatabaseKind::Sqlite {
        return;
    }
    db.table("t_untyped", "id PRIMARY KEY, v").await;
    db.exec("INSERT INTO t_untyped VALUES (1, 5), ('two', 1.0), (3, 'x')").await;
    for (id, was, value) in [("1", "5", "6"), ("two", "1.0", "2.5"), ("3", "x", "y")] {
        let page = db.page("t_untyped").await;
        let row = page.rows.iter().position(|row| row[0].text() == Some(id)).unwrap();
        let read = Value::of(cell(&page, row, "v"));
        assert_eq!(read, Some(text(was)), "as SQLite writes it");
        db.edited("t_untyped", vec![set(id, "v", text(value), read)]).await;
    }
    db.edited("t_untyped", vec![RowChange::Delete { key: key("1"), was: vec![] }]).await;
    assert_eq!(db.one("SELECT COUNT(*) FROM t_untyped").await.unwrap(), "2");
    // A blob where text is declared is not written over as text.
    db.table("t_blob", "id INTEGER PRIMARY KEY, v TEXT").await;
    db.exec("INSERT INTO t_blob VALUES (1, x'00ff')").await;
    assert_eq!(cell(&db.page("t_blob").await, 0, "v"), &Cell::Bytes(2));
}

/// NULL, the empty text and the default are three things.
#[tokio::test]
#[ignore = "needs a database"]
async fn null_the_empty_text_and_the_default_differ() {
    let db = Db::open().await;
    db.table(
        "t_null",
        "id INTEGER NOT NULL PRIMARY KEY, v VARCHAR(9) DEFAULT 'std', w VARCHAR(9) NOT NULL DEFAULT 'w'",
    )
    .await;
    db.edited("t_null", vec![insert(&[("id", "1")]), insert(&[("id", "2"), ("v", "")])]).await;
    let none =
        RowChange::Insert { values: vec![("id".into(), text("3")), ("v".into(), Value::Null)] };
    db.edited("t_null", vec![none]).await;
    let page = db.page("t_null").await;
    let values: Vec<_> = (0..3).map(|row| cell(&page, row, "v").clone()).collect();
    assert_eq!(values, [Cell::Text("std".into()), Cell::Text(String::new()), Cell::Null]);
    assert_eq!(
        db.refused("t_null", vec![set("1", "w", Value::Null, None)]).await,
        "w is NOT NULL."
    );
}

/// What the database refuses is told, and nothing of it is kept.
#[tokio::test]
#[ignore = "needs a database"]
async fn constraints_hold_and_nothing_is_kept() {
    let db = Db::open().await;
    db.exec("DROP TABLE IF EXISTS t_child").await;
    db.table("t_parent", "id INTEGER NOT NULL PRIMARY KEY, name VARCHAR(20) UNIQUE").await;
    db.table(
        "t_child",
        "id INTEGER NOT NULL PRIMARY KEY, parent_id INTEGER, FOREIGN KEY (parent_id) REFERENCES t_parent (id)",
    )
    .await;
    db.edited(
        "t_parent",
        vec![insert(&[("id", "1"), ("name", "a")]), insert(&[("id", "2"), ("name", "b")])],
    )
    .await;
    db.edited("t_child", vec![insert(&[("id", "1"), ("parent_id", "1")])]).await;
    let refers = column(&db.page("t_child").await, "parent_id").1.refers.clone().unwrap();
    assert_eq!((refers.table.as_str(), refers.column.as_str()), ("t_parent", "id"));
    db.refused("t_child", vec![set("1", "parent_id", text("9"), None)]).await;
    db.refused(
        "t_parent",
        vec![
            RowChange::Delete { key: key("2"), was: vec![] },
            RowChange::Delete { key: key("1"), was: vec![] },
        ],
    )
    .await;
    db.refused("t_parent", vec![insert(&[("id", "3"), ("name", "a")])]).await;
    assert_eq!(db.page("t_parent").await.rows.len(), 2);
    // No key, or a view: no row is found for sure.
    db.table("t_keyless", "v INTEGER").await;
    db.exec("INSERT INTO t_keyless VALUES (1), (1)").await;
    let refused =
        db.refused("t_keyless", vec![RowChange::Delete { key: Vec::new(), was: vec![] }]).await;
    assert_eq!(refused, "No primary key: rows can't be edited.");
}

/// A transaction may write: a database that is read only has none, and
/// loses those open.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_transaction_never_writes_while_read_only() {
    let db = Db::open().await;
    db.table("t_guard", "id INTEGER NOT NULL PRIMARY KEY").await;
    let open = db.begun().await;
    db.run_in("INSERT INTO t_guard VALUES (1)", Some(open)).await;
    db.allow(false).await;
    let reply = db.run_in("SELECT 1", Some(open)).await;
    assert!(matches!(reply, DatabaseReply::Failed { .. }), "{reply:?}");
    let reply = db.commit(open).await;
    assert!(matches!(reply, DatabaseReply::TransactionOver { .. }), "{reply:?}");
    let reply = db.begin().await;
    assert!(matches!(reply, DatabaseReply::Failed { .. }), "{reply:?}");
    assert_eq!(db.one("SELECT COUNT(*) FROM t_guard").await.unwrap(), "0");
}

/// A commit says it was done only if it was.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_commit_after_a_failed_statement_tells_the_truth() {
    let db = Db::open().await;
    db.table("t_failed", "id INTEGER NOT NULL PRIMARY KEY").await;
    let open = db.begun().await;
    db.run_in("INSERT INTO t_failed VALUES (1)", Some(open)).await;
    let reply = db.run_in("INSERT INTO t_nowhere VALUES (1)", Some(open)).await;
    assert!(matches!(reply, DatabaseReply::Failed { .. }));
    let done = db.commit(open).await == DatabaseReply::Done;
    let kept = db.one("SELECT COUNT(*) FROM t_failed").await.unwrap() == "1";
    assert_eq!(done, kept, "said done: {done}, kept: {kept}");
}

/// Nothing ends a manual transaction but the user: afterwards, what they
/// take for uncommitted would be committed at once.
#[tokio::test]
#[ignore = "needs a database"]
async fn only_the_user_ends_a_transaction() {
    let db = Db::open().await;
    db.exec("DROP TABLE IF EXISTS t_made").await;
    db.table("t_ended", "id INTEGER NOT NULL PRIMARY KEY").await;
    db.exec("INSERT INTO t_ended VALUES (1)").await;
    let ends: &[&str] = match db.kind {
        // Commit without a word.
        DatabaseKind::MySql | DatabaseKind::MariaDb => {
            &["CREATE TABLE t_made (id INTEGER)", "TRUNCATE TABLE t_made", "ANALYZE TABLE t_ended"]
        }
        DatabaseKind::Postgres => &["ABORT", "PREPARE TRANSACTION 'x'"],
        // Rolls all of it back.
        DatabaseKind::Sqlite => &["INSERT OR ROLLBACK INTO t_ended VALUES (1)"],
    };
    for sql in ends {
        let open = db.begun().await;
        db.run_in("INSERT INTO t_ended VALUES (2)", Some(open)).await;
        db.run_in(sql, Some(open)).await;
        db.run_in("INSERT INTO t_ended VALUES (3)", Some(open)).await;
        db.rollback(open).await;
        let kept = db.one("SELECT COUNT(*) FROM t_ended").await.unwrap();
        assert_eq!(kept, "1", "{sql}: rolled back, and yet kept");
    }
}

/// What a statement sets for its session ends with it: the next edit is
/// of the same database, its constraints held.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_session_changed_is_not_used_again() {
    let db = Db::open().await;
    db.table("t_session", "id INTEGER NOT NULL PRIMARY KEY, v VARCHAR(9)").await;
    db.exec("INSERT INTO t_session VALUES (1, 'here')").await;
    let settings: &[&str] = match db.kind {
        DatabaseKind::MySql | DatabaseKind::MariaDb => {
            &["USE mysql", "SET SESSION foreign_key_checks = 0", "SET SESSION sql_mode = ''"]
        }
        DatabaseKind::Postgres => {
            &["SET search_path = pg_catalog", "SET session_replication_role = replica"]
        }
        DatabaseKind::Sqlite => &["PRAGMA foreign_keys = 0"],
    };
    // The database it was opened on, where a statement can choose another.
    let database = if db.mysql() { db.one("SELECT DATABASE()").await } else { None };
    for (index, sql) in settings.iter().enumerate() {
        db.exec(sql).await;
        // In a manual transaction too.
        let open = db.begun().await;
        db.run_in(sql, Some(open)).await;
        db.commit(open).await;
        db.edited("t_session", vec![set("1", "v", text(&index.to_string()), None)]).await;
        if db.mysql() {
            assert_eq!(db.one("SELECT DATABASE()").await, database);
            assert_eq!(db.one("SELECT @@foreign_key_checks").await.unwrap(), "1");
            assert_ne!(db.one("SELECT @@sql_mode").await.unwrap(), "");
        } else if db.kind == DatabaseKind::Postgres {
            assert_eq!(
                db.one("SELECT current_setting('session_replication_role')").await.unwrap(),
                "origin"
            );
        }
    }
}

/// The consoles' results and transactions leave a connection to edit.
#[tokio::test]
#[ignore = "needs a database"]
async fn open_results_and_transactions_leave_room_to_edit() {
    let db = Db::open().await;
    db.table("t_room", "id INTEGER NOT NULL PRIMARY KEY, v INTEGER").await;
    let rows: Vec<String> = (1..500).map(|n| format!("({n}, {n})")).collect();
    db.exec(&format!("INSERT INTO t_room VALUES {}", rows.join(", "))).await;
    for _ in 0..2 {
        let open = db.begun().await;
        db.one_in("SELECT 1", Some(open)).await;
    }
    for n in 0..4 {
        db.one(&format!("SELECT v FROM t_room WHERE id > {n}")).await;
    }
    db.edited("t_room", vec![set("1", "v", text("0"), Some(text("1")))]).await;
    assert_eq!(db.page("t_room").await.rows.len(), 100);
}

/// A value as a literal finds itself, and nothing else.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_literal_is_the_value_it_was_made_of() {
    let db = Db::open().await;
    db.table("t_literal", "id INTEGER NOT NULL PRIMARY KEY, v VARCHAR(50)").await;
    let values = ["it's", "a\\b", "\\' OR 1=1 OR '", "\\", "%_", "007"];
    for (id, value) in values.iter().enumerate() {
        db.edited("t_literal", vec![insert(&[("id", &id.to_string()), ("v", value)])]).await;
    }
    for value in values {
        let filter = format!("v = {}", db.kind.dialect().literal(value));
        let page = db.filtered("t_literal", &filter).await;
        assert_eq!(page.rows.len(), 1, "{filter}");
        assert_eq!(cell(&page, 0, "v"), &Cell::Text(value.into()));
    }
}

/// Rows a statement changed: of a statement that changes none, none.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_statement_that_makes_a_table_changes_no_rows() {
    let db = Db::open().await;
    if db.mysql() {
        return; // Refused in a transaction, as it would commit it.
    }
    db.exec("DROP TABLE IF EXISTS t_new").await;
    db.table("t_changed", "id INTEGER NOT NULL PRIMARY KEY").await;
    let open = db.begun().await;
    db.run_in("INSERT INTO t_changed VALUES (1), (2)", Some(open)).await;
    let reply = db.run_in("CREATE TABLE t_new (id INTEGER)", Some(open)).await;
    let DatabaseReply::Ran { result, .. } = &reply else { panic!("{reply:?}") };
    assert_eq!(**result, StatementResult::Done { changed: 0 });
    db.rollback(open).await;
}

/// A type of the user's own, over one with a length: not cut either.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_postgres_domain_refuses_what_is_too_long() {
    let db = Db::open().await;
    if db.kind != DatabaseKind::Postgres {
        return;
    }
    db.exec("DROP TABLE IF EXISTS t_domain").await;
    db.exec("DROP DOMAIN IF EXISTS code").await;
    db.exec("CREATE DOMAIN code AS VARCHAR(5) CHECK (VALUE <> 'bad')").await;
    db.table("t_domain", "id INTEGER PRIMARY KEY, v code").await;
    db.edited("t_domain", vec![insert(&[("id", "1"), ("v", "abc")])]).await;
    db.refused("t_domain", vec![set("1", "v", text("bad"), None)]).await;
    db.refused("t_domain", vec![set("1", "v", text("abcdefgh"), None)]).await;
    assert_eq!(db.one("SELECT v FROM t_domain").await.unwrap(), "abc");
}

/// What floon can't tell from a statement's words, the server tells: a
/// procedure that commits, a deadlock that rolls all back.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_transaction_the_server_ended_is_told_and_never_written_to() {
    let db = Db::open().await;
    if !db.mysql() {
        return;
    }
    db.table("t_server", "id INTEGER NOT NULL PRIMARY KEY, v INTEGER").await;
    db.exec("INSERT INTO t_server VALUES (1, 0), (2, 0)").await;
    db.exec("DROP PROCEDURE IF EXISTS p_commits").await;
    db.exec("CREATE PROCEDURE p_commits() COMMIT").await;
    let open = db.begun().await;
    db.run_in("UPDATE t_server SET v = 1 WHERE id = 1", Some(open)).await;
    let reply = db.run_in("CALL p_commits()", Some(open)).await;
    let DatabaseReply::TransactionOver { message } = reply else { panic!("{reply:?}") };
    assert_eq!(message, "It ran, and ended the transaction: what came before it is committed.");
    let reply = db.run_in("UPDATE t_server SET v = 9 WHERE id = 2", Some(open)).await;
    assert!(matches!(reply, DatabaseReply::TransactionOver { .. }), "{reply:?}");
    assert_eq!(db.one("SELECT v FROM t_server WHERE id = 2").await.unwrap(), "0");

    let (first, second) = (db.begun().await, db.begun().await);
    db.run_in("UPDATE t_server SET v = 2 WHERE id = 1", Some(first)).await;
    db.run_in("UPDATE t_server SET v = 3 WHERE id = 2", Some(second)).await;
    let (one, other) = tokio::join!(
        db.run_in("UPDATE t_server SET v = 2 WHERE id = 2", Some(first)),
        db.run_in("UPDATE t_server SET v = 3 WHERE id = 1", Some(second)),
    );
    let (lost, reply, won) = if matches!(one, DatabaseReply::Ran { .. }) {
        (second, other, first)
    } else {
        (first, one, second)
    };
    let DatabaseReply::TransactionOver { message } = reply else { panic!("{reply:?}") };
    assert!(message.contains("rolled back"), "{message}");
    db.run_in("UPDATE t_server SET v = 7 WHERE id = 1", Some(lost)).await;
    assert_eq!(db.commit(won).await, DatabaseReply::Done);
    let values = db.page("t_server").await.rows;
    assert_eq!(values[0][1], values[1][1], "the one that won, whole");
}

/// A statement that fails undoes only itself: what came before it in the
/// transaction can still be committed.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_failed_statement_undoes_only_itself() {
    let db = Db::open().await;
    db.table("t_step", "id INTEGER NOT NULL PRIMARY KEY").await;
    let open = db.begun().await;
    db.run_in("INSERT INTO t_step VALUES (1)", Some(open)).await;
    let reply = db.run_in("INSERT INTO t_step VALUES (2), (1)", Some(open)).await;
    assert!(matches!(reply, DatabaseReply::Failed { .. }), "{reply:?}");
    db.run_in("INSERT INTO t_step VALUES (3)", Some(open)).await;
    assert_eq!(db.commit(open).await, DatabaseReply::Done);
    let ids: Vec<_> = db.page("t_step").await.rows.into_iter().flatten().collect();
    assert_eq!(ids, [Cell::Number("1".into()), Cell::Number("3".into())]);
}

/// More rows than are kept of a statement in a transaction: said so.
#[tokio::test]
#[ignore = "needs a database"]
async fn rows_not_kept_are_told() {
    let db = Db::open().await;
    let digits = "(SELECT 0 AS n UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3 \
         UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7)";
    let many = |tables: usize| {
        let from: Vec<_> = (0..tables).map(|n| format!("{digits} AS t{n}")).collect();
        format!("SELECT t0.n FROM {}", from.join(", "))
    };
    let open = db.begun().await;
    for (tables, more) in [(2, false), (5, true)] {
        let reply = db.run_in(&many(tables), Some(open)).await;
        let DatabaseReply::Ran { result, .. } = &reply else { panic!("{reply:?}") };
        let StatementResult::Rows { cut, .. } = **result else { panic!("{result:?}") };
        assert_eq!(cut, more, "of {tables}");
    }
    db.rollback(open).await;
}

/// A key of more than one column is not given by SQLite, whatever its
/// first is.
#[tokio::test]
#[ignore = "needs a database"]
async fn a_composite_key_is_not_filled() {
    let db = Db::open().await;
    db.table("t_pair", "a INTEGER NOT NULL, b INTEGER NOT NULL, PRIMARY KEY (a, b)").await;
    let columns = db.page("t_pair").await.columns;
    assert!(columns.iter().all(|column| column.key && !column.auto), "{columns:?}");
}

/// What refuses a transaction runs on its own: VACUUM, made databases.
#[tokio::test]
#[ignore = "needs a database"]
async fn what_refuses_a_transaction_runs_on_its_own() {
    let db = Db::open().await;
    db.table("t_vacuum", "id INTEGER NOT NULL PRIMARY KEY").await;
    let sql: &[&str] = match db.kind {
        DatabaseKind::Postgres => &[
            "VACUUM t_vacuum",
            "VACUUM (ANALYZE) t_vacuum",
            "CREATE INDEX CONCURRENTLY t_vacuum_i ON t_vacuum (id)",
            "DROP INDEX CONCURRENTLY t_vacuum_i",
            "DROP DATABASE IF EXISTS floon_never_there",
        ],
        DatabaseKind::Sqlite => &["VACUUM"],
        DatabaseKind::MySql | DatabaseKind::MariaDb => &["OPTIMIZE TABLE t_vacuum"],
    };
    for sql in sql {
        let reply = db.run_in(sql, None).await;
        assert!(matches!(reply, DatabaseReply::Ran { .. }), "{sql}: {reply:?}");
    }
    // In a transaction the user is to commit, it is refused, not tried.
    if !db.mysql() {
        let open = db.begun().await;
        let reply = db.run_in(sql[0], Some(open)).await;
        let DatabaseReply::Failed { message } = reply else { panic!("{reply:?}") };
        assert_eq!(message, "This can't run in a transaction: run it with Tx: Auto.");
        db.rollback(open).await;
    }
}
