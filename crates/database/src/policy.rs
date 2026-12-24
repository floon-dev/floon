//! What may run: what the user writes, a statement in the console or a
//! table's filter, is checked before it goes to a database. Reading runs
//! always, prepared, which refuses a second statement, in a read-only
//! transaction. A statement that writes runs only where the user allowed
//! changes, and asked for them; one that destroys data at a stroke, or
//! any change in production, only once the user confirmed it.

use protocol::{Access, Statement};
use sql::{Dialect, StatementKind, TokenKind};

use crate::driver::{Error, Result};

/// What the user allowed of a database.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Allowed {
    /// Changes: statements that write, and edits of rows.
    pub writes: bool,
    /// Its project runs in production: every change asks first.
    pub production: bool,
}

/// A statement checked to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Checked {
    /// The one statement, without its semicolon.
    pub sql: String,
    /// It may change the database: it runs once, in a transaction that
    /// writes, and never again to read its rows.
    pub writes: bool,
    /// It refuses a transaction: it runs on its own.
    pub alone: bool,
}

/// Refused while read only.
const READ_ONLY: &str = "Read only: this would change the database.";

/// Refused while the user has not allowed changes.
const NOT_ALLOWED: &str = "Read only: allow changes to this database first.";

/// Refused in a transaction the user is to commit.
const COMMITS: &str = "This would commit the transaction: run it with Tx: Auto.";

/// Refused in a transaction: it can't run in one.
const ALONE: &str = "This can't run in a transaction: run it with Tx: Auto.";

/// Asked of every change in production.
const IN_PRODUCTION: &str = "This project runs in production: change its database?";

/// Checks that the user allowed changes.
pub(crate) fn check_writes(allowed: Allowed) -> Result<()> {
    if allowed.writes { Ok(()) } else { Err(NOT_ALLOWED.into()) }
}

/// Checks that rows may be edited: in production, once `confirmed`.
pub(crate) fn check_edit(allowed: Allowed, confirmed: bool) -> Result<()> {
    check_writes(allowed)?;
    if allowed.production && !confirmed {
        return Err(Error::Confirm(IN_PRODUCTION.into()));
    }
    Ok(())
}

/// The one statement `statement` holds, if it may run as asked.
pub(crate) fn checked(
    dialect: Dialect,
    statement: &Statement,
    allowed: Allowed,
) -> Result<Checked> {
    let found = sql::statements(&statement.sql, dialect);
    let [one] = found.as_slice() else {
        return Err(if found.is_empty() {
            "Write a statement to run.".into()
        } else {
            "Run one statement at a time.".into()
        });
    };
    let sql = statement.sql[one.range.clone()].to_owned();
    if statement.transaction.is_some() {
        // A transaction may write whatever runs in it: a function that a
        // `SELECT` calls, too.
        check_writes(allowed)?;
        if one.commits {
            return Err(COMMITS.into());
        }
        if one.alone {
            return Err(ALONE.into());
        }
    }
    match one.kind {
        StatementKind::Read => return Ok(Checked { sql, writes: false, alone: false }),
        StatementKind::Transaction => {
            return Err("floon begins and ends transactions: switch to a manual one.".into());
        }
        StatementKind::Change | StatementKind::Schema | StatementKind::Other => {}
    }
    let read_only = statement.access == Access::ReadOnly;
    if (read_only || !allowed.writes) && one.kind == StatementKind::Other {
        // Its first word shows a typo, as `selec`.
        let word = sql.split(|c: char| !c.is_alphanumeric() && c != '_').next();
        let word = word.unwrap_or(&sql);
        return Err(
            format!("Read only: “{word}” does not read; only statements that read run.").into()
        );
    }
    if read_only {
        return Err(READ_ONLY.into());
    }
    check_writes(allowed)?;
    if !statement.confirmed {
        if one.destructive {
            return Err(Error::Confirm(destroys(&sql)));
        }
        if allowed.production {
            return Err(Error::Confirm(IN_PRODUCTION.into()));
        }
    }
    Ok(Checked { sql, writes: true, alone: one.alone })
}

/// What a destructive statement destroys, to ask.
fn destroys(sql: &str) -> String {
    let first = sql.split_whitespace().next().unwrap_or_default().to_ascii_uppercase();
    match first.as_str() {
        "DROP" => "This drops it, and all it holds, for good.",
        "TRUNCATE" => "This deletes every row of the table.",
        "DELETE" => "This deletes every row: it has no WHERE.",
        "UPDATE" => "This changes every row: it has no WHERE.",
        "ALTER" => "This drops a part of the table, and what it holds.",
        "CREATE" => "This drops the table there is, and all it holds.",
        _ => "This changes every row it reaches: it has no WHERE.",
    }
    .to_owned()
}

/// Checks a table's filter, which goes into its `WHERE (…)` as written:
/// a condition that only reads, its parentheses its own, no comment to
/// hide what follows it.
pub(crate) fn check_filter(dialect: Dialect, filter: &str) -> Result<()> {
    const REFUSED: &str = "The filter is to be a condition, as `id > 10`.";
    let mut depth = 0_i32;
    for token in sql::tokens(filter, dialect) {
        match (token.kind, &filter[token.range]) {
            (TokenKind::Comment | TokenKind::Semicolon, _) => return Err(REFUSED.into()),
            (TokenKind::Symbol, "(") => depth += 1,
            (TokenKind::Symbol, ")") => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return Err(REFUSED.into());
        }
    }
    if depth != 0 {
        return Err(REFUSED.into());
    }
    let select = format!("SELECT 1 FROM t WHERE ({filter})");
    match sql::statements(&select, dialect).as_slice() {
        [one] if one.kind == StatementKind::Read => Ok(()),
        _ => Err("Read only: the filter would change the database.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_is_a_condition_that_reads() {
        let ok = |filter| check_filter(Dialect::MySql, filter).is_ok();
        assert!(ok("id > 10 AND (name = 'a)' OR name IS NULL)"));
        assert!(ok("id IN (SELECT user_id FROM orders)"));
        assert!(!ok("1) INTO OUTFILE '/tmp/x' LIMIT ? OFFSET ? -- "));
        assert!(!ok("1 = 1; DELETE FROM users"));
        assert!(!ok("1 = 1 -- "));
        assert!(!ok("1 = 1 /* "));
        assert!(!ok("(1 = 1"));
        assert!(!ok("id IN (SELECT 1 INTO @a)"));
    }

    #[test]
    fn only_statements_that_read_run_while_read_only() {
        let run = |sql: &str| checked(Dialect::Postgres, &Statement::read(sql), Allowed::default());
        assert_eq!(
            run("select 1;").unwrap(),
            Checked { sql: "select 1".into(), writes: false, alone: false }
        );
        assert!(run("select 1; select 2").is_err());
        assert_eq!(run("delete from t where id = 1").unwrap_err().to_string(), READ_ONLY);
        assert_eq!(
            run("selec 1").unwrap_err().to_string(),
            "Read only: “selec” does not read; only statements that read run."
        );
    }

    #[test]
    fn writes_run_where_allowed_and_destroying_once_confirmed() {
        let statement = |sql: &str, confirmed| Statement {
            sql: sql.into(),
            access: Access::ReadWrite,
            confirmed,
            transaction: None,
        };
        let allowed = Allowed { writes: true, production: false };
        let run =
            |sql, confirmed, allowed| checked(Dialect::MySql, &statement(sql, confirmed), allowed);
        let refused = run("update t set a = 1 where id = 2", false, Allowed::default());
        assert_eq!(refused.unwrap_err().to_string(), NOT_ALLOWED);
        assert!(run("update t set a = 1 where id = 2", false, allowed).unwrap().writes);
        assert!(!run("select 1", false, allowed).unwrap().writes, "a read stays a read");
        let Err(Error::Confirm(asked)) = run("delete from t", false, allowed) else { panic!() };
        assert_eq!(asked, "This deletes every row: it has no WHERE.");
        assert!(run("delete from t", true, allowed).is_ok());
        assert!(matches!(run("drop table t", false, allowed), Err(Error::Confirm(_))));
        let production = Allowed { writes: true, production: true };
        let insert = "insert into t values (1)";
        assert!(matches!(run(insert, false, production), Err(Error::Confirm(_))));
        assert!(run(insert, true, production).is_ok());
        assert!(run("commit", true, allowed).is_err(), "floon's to end");
    }

    #[test]
    fn a_transaction_only_where_changes_are_allowed_and_never_committed_unasked() {
        let run = |dialect, sql: &str, allowed| {
            let statement = Statement { transaction: Some(1), ..Statement::read(sql) };
            let statement = Statement { access: Access::ReadWrite, confirmed: true, ..statement };
            checked(dialect, &statement, allowed)
        };
        let allowed = Allowed { writes: true, production: false };
        let refused = run(Dialect::Postgres, "select f()", Allowed::default());
        assert_eq!(refused.unwrap_err().to_string(), NOT_ALLOWED);
        assert!(run(Dialect::Postgres, "select f()", allowed).is_ok());
        let refused = run(Dialect::MySql, "alter table t add a int", allowed);
        assert_eq!(refused.unwrap_err().to_string(), COMMITS);
        assert!(run(Dialect::Postgres, "alter table t add a int", allowed).is_ok());
    }
}
