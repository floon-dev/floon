//! SQL as text, without a database: its [`tokens`], the [`statements`]
//! it holds, the one at a place in it, and what each does.
//!
//! What a statement does decides whether floon runs it: reading is
//! allowed, a change only where the user allows changes. The database
//! has the last word on a statement's text: each is prepared by the
//! server before it runs, which refuses more than one.

use std::ops::Range;

/// How a database writes SQL, where they differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// MySQL and MariaDB: `#` comments, backslash escapes, `"text"`.
    MySql,
    /// PostgreSQL: `$$` quoting, `E'…'` escapes, nested comments.
    Postgres,
    Sqlite,
}

impl Dialect {
    /// `name` quoted as this database quotes names: safe to put in a
    /// statement whatever it holds.
    #[must_use]
    pub fn quote(self, name: &str) -> String {
        match self {
            Self::MySql => format!("`{}`", name.replace('`', "``")),
            Self::Postgres | Self::Sqlite => format!("\"{}\"", name.replace('"', "\"\"")),
        }
    }

    /// `name` as a person writes it: as it is where it can be, else
    /// quoted.
    #[must_use]
    pub fn name(self, name: &str) -> String {
        let plain = name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
            && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            && !is_keyword(name);
        if plain { name.to_owned() } else { self.quote(name) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Keyword,
    /// A name: of a table, a column, a function.
    Word,
    /// A name in quotes: `"name"`, `` `name` ``, `[name]`.
    Quoted,
    Text,
    Number,
    Comment,
    /// A parameter: `?`, `$1`, `:name`, `@variable`.
    Parameter,
    Semicolon,
    /// Anything else: operators, parentheses, commas.
    Symbol,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    /// Where it is in the text, in bytes.
    pub range: Range<usize>,
}

/// What a statement does, by the words it starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementKind {
    /// Reads only: `SELECT`, `SHOW`, `EXPLAIN`, …
    Read,
    /// Changes rows: `INSERT`, `UPDATE`, `DELETE`, …
    Change,
    /// Changes tables, users or rights: `CREATE`, `ALTER`, `DROP`, …
    Schema,
    /// Begins or ends a transaction, or locks.
    Transaction,
    /// Anything else, as `SET`, `USE` or `CALL`: what it does is not
    /// known from its words.
    Other,
}

/// A statement of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    /// Where it is, from its first word to its last, without the
    /// semicolon after it.
    pub range: Range<usize>,
    pub kind: StatementKind,
}

/// The words SQL gives meaning to, upper case, sorted.
const KEYWORDS: &[&str] = &[
    "ADD",
    "ALL",
    "ALTER",
    "ANALYZE",
    "AND",
    "ANY",
    "AS",
    "ASC",
    "BEGIN",
    "BETWEEN",
    "BY",
    "CALL",
    "CASCADE",
    "CASE",
    "CAST",
    "CHECK",
    "COLLATE",
    "COLUMN",
    "COMMIT",
    "CONSTRAINT",
    "COPY",
    "CREATE",
    "CROSS",
    "CURRENT_DATE",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "DATABASE",
    "DEFAULT",
    "DELETE",
    "DESC",
    "DESCRIBE",
    "DISTINCT",
    "DO",
    "DROP",
    "DUMPFILE",
    "ELSE",
    "END",
    "ESCAPE",
    "EXCEPT",
    "EXISTS",
    "EXPLAIN",
    "FALSE",
    "FETCH",
    "FILTER",
    "FIRST",
    "FOR",
    "FOREIGN",
    "FROM",
    "FULL",
    "GRANT",
    "GROUP",
    "HAVING",
    "IF",
    "IGNORE",
    "ILIKE",
    "IN",
    "INDEX",
    "INNER",
    "INSERT",
    "INTERSECT",
    "INTERVAL",
    "INTO",
    "IS",
    "JOIN",
    "KEY",
    "LAST",
    "LATERAL",
    "LEFT",
    "LIKE",
    "LIMIT",
    "LOCK",
    "MERGE",
    "NATURAL",
    "NOT",
    "NULL",
    "NULLS",
    "OFFSET",
    "ON",
    "OR",
    "ORDER",
    "OUTER",
    "OUTFILE",
    "OVER",
    "PARTITION",
    "PRAGMA",
    "PRIMARY",
    "RECURSIVE",
    "REFERENCES",
    "RELEASE",
    "RENAME",
    "REPLACE",
    "RETURNING",
    "REVOKE",
    "RIGHT",
    "ROLLBACK",
    "ROW",
    "ROWS",
    "SAVEPOINT",
    "SCHEMA",
    "SELECT",
    "SET",
    "SHOW",
    "START",
    "TABLE",
    "TABLES",
    "THEN",
    "TO",
    "TRANSACTION",
    "TRUE",
    "TRUNCATE",
    "UNION",
    "UNIQUE",
    "UNLOCK",
    "UPDATE",
    "USE",
    "USING",
    "VALUES",
    "VIEW",
    "WHEN",
    "WHERE",
    "WINDOW",
    "WITH",
];

/// Whether `word` is a word SQL gives meaning to, in any case.
#[must_use]
pub fn is_keyword(word: &str) -> bool {
    let upper = word.to_ascii_uppercase();
    KEYWORDS.binary_search(&upper.as_str()).is_ok()
}

/// The tokens of `text`; the spaces between are not tokens. Text left
/// open, as a string not closed yet, runs to the end.
#[must_use]
pub fn tokens(text: &str, dialect: Dialect) -> Vec<Token> {
    Lexer { text, bytes: text.as_bytes(), at: 0, dialect }.run()
}

struct Lexer<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    dialect: Dialect,
}

impl Lexer<'_> {
    fn run(mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.at += c.len_utf8();
                continue;
            }
            let start = self.at;
            let kind = self.token(c);
            tokens.push(Token { kind, range: start..self.at });
        }
        tokens
    }

    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn byte(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.at + offset).copied()
    }

    fn token(&mut self, c: char) -> TokenKind {
        let mysql = self.dialect == Dialect::MySql;
        let postgres = self.dialect == Dialect::Postgres;
        match c {
            '-' if self.byte(1) == Some(b'-') => self.line_comment(),
            '#' if mysql => self.line_comment(),
            // MySQL runs what is in `/*! … */` and `/*M! … */`: code.
            '/' if mysql && self.executable_comment() => TokenKind::Symbol,
            '/' if self.byte(1) == Some(b'*') => self.block_comment(),
            '\'' => {
                self.quoted(b'\'', mysql);
                TokenKind::Text
            }
            'e' | 'E' if postgres && self.byte(1) == Some(b'\'') => {
                self.at += 1;
                self.quoted(b'\'', true);
                TokenKind::Text
            }
            '"' if mysql => {
                self.quoted(b'"', true);
                TokenKind::Text
            }
            '"' => {
                self.quoted(b'"', false);
                TokenKind::Quoted
            }
            '`' => {
                self.quoted(b'`', false);
                TokenKind::Quoted
            }
            '[' if self.dialect == Dialect::Sqlite => {
                self.quoted(b']', false);
                TokenKind::Quoted
            }
            '$' if postgres => self.dollar(),
            ';' => {
                self.at += 1;
                TokenKind::Semicolon
            }
            '?' => {
                self.at += 1;
                TokenKind::Parameter
            }
            ':' | '@' if self.next_is_word(1) => {
                self.at += 1;
                self.word();
                TokenKind::Parameter
            }
            c if c.is_ascii_digit()
                || (c == '.' && self.byte(1).is_some_and(|b| b.is_ascii_digit())) =>
            {
                self.number();
                TokenKind::Number
            }
            c if is_word_char(c) => {
                let start = self.at;
                self.word();
                if is_keyword(&self.text[start..self.at]) {
                    TokenKind::Keyword
                } else {
                    TokenKind::Word
                }
            }
            c => {
                self.at += c.len_utf8();
                TokenKind::Symbol
            }
        }
    }

    /// Steps over the opening of `/*!50700 …`, if it is one.
    fn executable_comment(&mut self) -> bool {
        let rest = &self.bytes[self.at..];
        let opener = if rest.starts_with(b"/*!") {
            3
        } else if rest.starts_with(b"/*M!") {
            4
        } else {
            return false;
        };
        self.at += opener;
        while self.byte(0).is_some_and(|b| b.is_ascii_digit()) {
            self.at += 1;
        }
        true
    }

    fn next_is_word(&self, offset: usize) -> bool {
        self.text[self.at + offset..].chars().next().is_some_and(is_word_char)
    }

    fn line_comment(&mut self) -> TokenKind {
        self.at = self.text[self.at..].find('\n').map_or(self.text.len(), |end| self.at + end);
        TokenKind::Comment
    }

    /// `/* … */`; nested in PostgreSQL.
    fn block_comment(&mut self) -> TokenKind {
        self.at += 2;
        let mut depth = 1;
        while self.at < self.bytes.len() {
            if self.bytes[self.at..].starts_with(b"*/") {
                self.at += 2;
                depth -= 1;
                if depth == 0 {
                    break;
                }
            } else if self.dialect == Dialect::Postgres && self.bytes[self.at..].starts_with(b"/*")
            {
                self.at += 2;
                depth += 1;
            } else {
                self.at += 1;
            }
        }
        self.at = self.at.min(self.bytes.len());
        TokenKind::Comment
    }

    /// Up to the closing `close`; doubled, it is one in the text, and
    /// with `backslash` a backslash escapes what follows it.
    fn quoted(&mut self, close: u8, backslash: bool) {
        self.at += 1;
        while let Some(b) = self.byte(0) {
            self.at += 1;
            if backslash && b == b'\\' {
                self.at = (self.at + 1).min(self.bytes.len());
            } else if b == close {
                if self.byte(0) == Some(close) && close != b']' {
                    self.at += 1;
                } else {
                    break;
                }
            }
        }
        // Inside a character only where the text was cut short.
        while !self.text.is_char_boundary(self.at) {
            self.at += 1;
        }
    }

    /// `$tag$ … $tag$`, or a parameter `$1`.
    fn dollar(&mut self) -> TokenKind {
        let rest = &self.text[self.at + 1..];
        if rest.starts_with(|c: char| c.is_ascii_digit()) {
            self.at += 1;
            self.word();
            return TokenKind::Parameter;
        }
        let tag_len = rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
        if !rest[tag_len..].starts_with('$') {
            self.at += 1;
            return TokenKind::Symbol;
        }
        let tag = &self.text[self.at..self.at + tag_len + 2];
        let body = self.at + tag.len();
        self.at = self.text[body..].find(tag).map_or(self.text.len(), |end| body + end + tag.len());
        TokenKind::Text
    }

    fn word(&mut self) {
        while let Some(c) = self.peek().filter(|c| is_word_char(*c)) {
            self.at += c.len_utf8();
        }
    }

    fn number(&mut self) {
        while let Some(b) = self.byte(0) {
            let exponent =
                matches!(b, b'e' | b'E') && matches!(self.byte(1), Some(b'0'..=b'9' | b'+' | b'-'));
            if exponent {
                self.at += 2;
            } else if b.is_ascii_alphanumeric() || b == b'.' || b == b'_' {
                self.at += 1;
            } else {
                break;
            }
        }
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The statements of `text`, in order: apart by semicolons, without the
/// comments around them; those without words are none.
#[must_use]
pub fn statements(text: &str, dialect: Dialect) -> Vec<Statement> {
    let mut statements = Vec::new();
    let mut words: Vec<&Token> = Vec::new();
    let tokens = tokens(text, dialect);
    for token in &tokens {
        match token.kind {
            TokenKind::Semicolon => {
                statements.extend(statement(text, &words));
                words.clear();
            }
            TokenKind::Comment => {}
            _ => words.push(token),
        }
    }
    statements.extend(statement(text, &words));
    statements
}

fn statement(text: &str, tokens: &[&Token]) -> Option<Statement> {
    let first = tokens.first()?;
    let last = tokens.last()?;
    Some(Statement { range: first.range.start..last.range.end, kind: kind(text, tokens) })
}

/// The statement to run with the cursor at byte `at`: the one it is in,
/// or ends on its line; else the one before it, or the first after.
#[must_use]
pub fn statement_at(text: &str, at: usize, dialect: Dialect) -> Option<Statement> {
    let statements = statements(text, dialect);
    let line_end = |end: usize| text[end..].find('\n').map_or(text.len(), |line| end + line);
    let within = statements
        .iter()
        .find(|statement| statement.range.start <= at && at <= line_end(statement.range.end));
    within
        .or_else(|| statements.iter().rev().find(|statement| statement.range.end <= at))
        .or_else(|| statements.first())
        .cloned()
}

/// SQLite's pragmas that take a name in parentheses and only read; any
/// other given a value in parentheses sets it, as `query_only(0)`.
const READ_PRAGMAS: &[&str] = &[
    "FOREIGN_KEY_CHECK",
    "FOREIGN_KEY_LIST",
    "INDEX_INFO",
    "INDEX_LIST",
    "INDEX_XINFO",
    "INTEGRITY_CHECK",
    "QUICK_CHECK",
    "TABLE_INFO",
    "TABLE_LIST",
    "TABLE_XINFO",
];

/// What the statement of `tokens` does.
fn kind(text: &str, tokens: &[&Token]) -> StatementKind {
    let word = |token: &&Token| {
        matches!(token.kind, TokenKind::Keyword | TokenKind::Word)
            .then(|| text[token.range.clone()].to_ascii_uppercase())
    };
    // The words outside parentheses; a statement may start with one, as
    // `(SELECT …) UNION (SELECT …)`.
    let mut depth = 0_i32;
    let mut top = Vec::new();
    let mut all = Vec::new();
    let mut first = None;
    for token in tokens {
        match &text[token.range.clone()] {
            "(" => depth += 1,
            ")" => depth -= 1,
            _ => {}
        }
        if let Some(word) = word(token) {
            if first.is_none() {
                first = Some(word.clone());
            }
            if depth == 0 {
                top.push(word.clone());
            }
            all.push(word);
        }
    }
    let Some(first) = first else { return StatementKind::Other };
    let has = |words: &[&str]| top.iter().any(|word| words.contains(&word.as_str()));
    // Anywhere, in parentheses too: a query inside one may write.
    let anywhere = |words: &[&str]| all.iter().any(|word| words.contains(&word.as_str()));
    match first.as_str() {
        // A `WITH` reads unless it changes rows, in its queries or after.
        "WITH" if anywhere(&["INSERT", "UPDATE", "DELETE", "MERGE"]) => StatementKind::Change,
        // `SELECT … INTO` writes a file or a table.
        "SELECT" | "WITH" | "VALUES" | "TABLE" if anywhere(&["INTO"]) => StatementKind::Change,
        // `EXPLAIN ANALYZE` runs what it explains.
        "EXPLAIN" | "DESCRIBE" | "DESC"
            if all.iter().any(|word| word == "ANALYZE")
                && has(&["INSERT", "UPDATE", "DELETE", "MERGE", "REPLACE", "INTO"]) =>
        {
            StatementKind::Change
        }
        "SELECT" | "WITH" | "VALUES" | "TABLE" | "SHOW" | "EXPLAIN" | "DESCRIBE" | "DESC" => {
            StatementKind::Read
        }
        // `PRAGMA name = value` and `PRAGMA name(value)` set it.
        "PRAGMA" => {
            let sets = tokens.iter().any(|token| &text[token.range.clone()] == "=")
                || (tokens.iter().any(|token| &text[token.range.clone()] == "(")
                    && !all.get(1).is_some_and(|name| READ_PRAGMAS.contains(&name.as_str())));
            if sets { StatementKind::Other } else { StatementKind::Read }
        }
        "INSERT" | "UPDATE" | "DELETE" | "REPLACE" | "MERGE" | "UPSERT" | "TRUNCATE" | "LOAD"
        | "COPY" => StatementKind::Change,
        "CREATE" | "ALTER" | "DROP" | "RENAME" | "COMMENT" | "GRANT" | "REVOKE" => {
            StatementKind::Schema
        }
        "BEGIN" | "START" | "COMMIT" | "ROLLBACK" | "SAVEPOINT" | "RELEASE" | "END" | "LOCK"
        | "UNLOCK" => StatementKind::Transaction,
        "SET" if has(&["TRANSACTION"]) => StatementKind::Transaction,
        _ => StatementKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str, dialect: Dialect) -> Vec<&str> {
        statements(text, dialect).into_iter().map(|statement| &text[statement.range]).collect()
    }

    #[test]
    fn the_keywords_are_sorted() {
        assert!(KEYWORDS.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn splits_at_semicolons_outside_text_and_comments() {
        let text = "select ';' as a; -- one; two\n/* x; y */ select \"a;b\" from t;\n\n  ";
        assert_eq!(texts(text, Dialect::Postgres), ["select ';' as a", "select \"a;b\" from t"]);
        let text = "select 'it''s; fine', 'a\\';b' # c;\n; show tables";
        assert_eq!(texts(text, Dialect::MySql), ["select 'it''s; fine', 'a\\';b'", "show tables"]);
        let text = "select $f$ a; b $f$, $1; select E'\\';'";
        assert_eq!(texts(text, Dialect::Postgres), ["select $f$ a; b $f$, $1", "select E'\\';'"]);
        assert_eq!(texts("/* a /* b */ ; */ select 1", Dialect::Postgres), ["select 1"]);
        // MySQL runs what is in `/*! */`.
        let text = "select 1 /*!50000 ; drop table t */";
        assert_eq!(texts(text, Dialect::MySql), ["select 1 /*!50000", "drop table t */"]);
        assert_eq!(texts(text, Dialect::Postgres), ["select 1"]);
    }

    #[test]
    fn finds_the_statement_at_the_cursor() {
        let text = "select 1;\nselect 2;  \n\nselect 3";
        let at = |at| statement_at(text, at, Dialect::MySql).map(|s| &text[s.range]);
        assert_eq!(at(0), Some("select 1"));
        assert_eq!(at(9), Some("select 1"), "right after its semicolon");
        assert_eq!(at(21), Some("select 2"), "on its line");
        assert_eq!(at(22), Some("select 2"), "on the empty line after");
        assert_eq!(at(text.len()), Some("select 3"));
        assert_eq!(statement_at("  ", 1, Dialect::MySql), None);
    }

    #[test]
    fn tells_what_a_statement_does() {
        let kind = |text: &str| statements(text, Dialect::Postgres)[0].kind;
        assert_eq!(kind("SELECT * FROM t WHERE a IN (SELECT 1)"), StatementKind::Read);
        assert_eq!(kind("(select 1) union (select 2)"), StatementKind::Read);
        assert_eq!(kind("with x as (select 1) select * from x"), StatementKind::Read);
        assert_eq!(kind("with x as (select 1) delete from t"), StatementKind::Change);
        assert_eq!(kind("select * into outfile '/tmp/x' from t"), StatementKind::Change);
        assert_eq!(kind("explain select 1"), StatementKind::Read);
        assert_eq!(kind("explain select * from contacts where id = 1"), StatementKind::Read);
        assert_eq!(kind("explain analyze select 1"), StatementKind::Read);
        assert_eq!(kind("explain delete from t"), StatementKind::Read);
        assert_eq!(kind("explain analyze delete from t"), StatementKind::Change);
        assert_eq!(
            kind("explain (analyze, format json) update t set a = 1"),
            StatementKind::Change
        );
        assert_eq!(kind("update t set a = 1"), StatementKind::Change);
        assert_eq!(kind("drop table t"), StatementKind::Schema);
        assert_eq!(kind("commit"), StatementKind::Transaction);
        assert_eq!(kind("set transaction read write"), StatementKind::Transaction);
        assert_eq!(kind("call p()"), StatementKind::Other);
        assert_eq!(kind("pragma user_version = 3"), StatementKind::Other);
        assert_eq!(kind("pragma table_info(t)"), StatementKind::Read);
        assert_eq!(kind("pragma journal_mode"), StatementKind::Read);
        assert_eq!(kind("pragma query_only(0)"), StatementKind::Other);
        assert_eq!(kind("pragma main.user_version(3)"), StatementKind::Other);
        // Writing from inside parentheses.
        assert_eq!(
            kind("with d as (delete from t returning *) select * from d"),
            StatementKind::Change
        );
        assert_eq!(kind("(select * into outfile '/x' from t)"), StatementKind::Change);
        assert_eq!(kind("select * from (select 1) as a"), StatementKind::Read);
    }

    #[test]
    fn quotes_names() {
        assert_eq!(Dialect::MySql.quote("a`b"), "`a``b`");
        assert_eq!(Dialect::Postgres.quote("a\"b"), "\"a\"\"b\"");
        assert_eq!(Dialect::Sqlite.name("users"), "users");
        assert_eq!(Dialect::Sqlite.name("order"), "\"order\"");
        assert_eq!(Dialect::MySql.name("Users"), "`Users`");
    }

    #[test]
    fn tokens_for_colours() {
        use TokenKind::*;
        let text = "SELECT name, 'x' -- c\nFROM `t` WHERE id = ? AND n > 1.5e3";
        let kinds: Vec<TokenKind> = tokens(text, Dialect::MySql).iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            [
                Keyword, Word, Symbol, Text, Comment, Keyword, Quoted, Keyword, Word, Symbol,
                Parameter, Keyword, Word, Symbol, Number
            ]
        );
        // Cut short, a text runs to the end.
        assert_eq!(tokens("select 'ab", Dialect::MySql)[1].range, 7..10);
        assert_eq!(tokens("select 'é", Dialect::MySql)[1].range, 7..10);
    }
}
