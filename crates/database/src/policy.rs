//! What may run: what the user writes, a statement in the console or a
//! table's filter, is checked to only read before it goes to a database.
//! The database checks again: each runs prepared, which refuses a second
//! statement, in a read-only transaction.

use protocol::{Access, Statement};
use sql::{Dialect, StatementKind, TokenKind};

use crate::driver::Result;

/// The one statement `statement` holds, if it may run as asked.
pub(crate) fn checked(dialect: Dialect, statement: &Statement) -> Result<String> {
    let found = sql::statements(&statement.sql, dialect);
    let [one] = found.as_slice() else {
        return Err(if found.is_empty() {
            "Write a statement to run.".into()
        } else {
            "Run one statement at a time.".into()
        });
    };
    let Access::ReadOnly = statement.access;
    match one.kind {
        StatementKind::Read => Ok(statement.sql[one.range.clone()].to_owned()),
        StatementKind::Change | StatementKind::Schema => {
            Err("Read only: this would change the database.".into())
        }
        StatementKind::Transaction | StatementKind::Other => {
            // Its first word shows a typo, as `selec`.
            let text = &statement.sql[one.range.clone()];
            let word = text.split(|c: char| !c.is_alphanumeric() && c != '_').next();
            Err(format!(
                "Read only: “{}” does not read; only statements that read run.",
                word.unwrap_or(text)
            )
            .into())
        }
    }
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
    fn only_statements_that_read_run() {
        let run = |sql: &str| {
            checked(Dialect::Postgres, &Statement { sql: sql.into(), access: Access::ReadOnly })
        };
        assert_eq!(run("select 1;").unwrap(), "select 1");
        assert!(run("select 1; select 2").is_err());
        assert!(run("delete from t").is_err());
        assert_eq!(
            run("selec 1").unwrap_err().to_string(),
            "Read only: “selec” does not read; only statements that read run."
        );
    }
}
