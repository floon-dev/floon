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

    /// `text` as a literal of text, as a person writes it: exactly that
    /// text wherever it is put, as in a filter. What floon writes itself
    /// binds its values instead.
    #[must_use]
    pub fn literal(self, text: &str) -> String {
        let text = text.replace('\'', "''");
        match self {
            Self::MySql => format!("'{}'", text.replace('\\', "\\\\")),
            Self::Postgres | Self::Sqlite => format!("'{text}'"),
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
    /// Destroys what can't be had back by a mistake: drops or empties a
    /// table, drops a column, or deletes or updates every row, having no
    /// `WHERE`.
    pub destructive: bool,
    /// Commits the transaction it runs in without a word, as MySQL does
    /// for a statement that changes a table's definition: nothing before
    /// it can be rolled back any more, and what follows is in none.
    pub commits: bool,
    /// Refuses to run in a transaction, as `VACUUM` does: it runs on its
    /// own, and can't be rolled back.
    pub alone: bool,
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
            // To MySQL `1--1` is a sum: a comment only before a space.
            '-' if self.byte(1) == Some(b'-')
                && (!mysql || self.byte(2).is_none_or(|b| b <= b' ')) =>
            {
                self.line_comment()
            }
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
                statements.extend(statement(text, &words, dialect));
                words.clear();
            }
            TokenKind::Comment => {}
            _ => words.push(token),
        }
    }
    statements.extend(statement(text, &words, dialect));
    statements
}

fn statement(text: &str, tokens: &[&Token], dialect: Dialect) -> Option<Statement> {
    let first = tokens.first()?;
    let last = tokens.last()?;
    let kind = kind(text, tokens);
    Some(Statement {
        range: first.range.start..last.range.end,
        kind,
        destructive: destructive(text, tokens),
        commits: dialect == Dialect::MySql && commits(text, tokens, kind),
        alone: alone(text, tokens, dialect),
    })
}

/// Whether the statement of `tokens` refuses to run in a transaction, by
/// the words it starts with: MySQL refuses none, but commits instead.
fn alone(text: &str, tokens: &[&Token], dialect: Dialect) -> bool {
    let words: Vec<String> = tokens.iter().take(4).filter_map(|token| word(text, token)).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match dialect {
        Dialect::MySql => false,
        Dialect::Sqlite => matches!(words.as_slice(), ["VACUUM", ..]),
        Dialect::Postgres => matches!(
            words.as_slice(),
            ["VACUUM", ..]
                | ["ALTER", "SYSTEM", ..]
                | ["CREATE" | "DROP", "DATABASE" | "TABLESPACE" | "SUBSCRIPTION", ..]
                | ["CREATE", "UNIQUE", "INDEX", "CONCURRENTLY"]
                | ["CREATE" | "DROP", "INDEX", "CONCURRENTLY", ..]
                | ["REINDEX", _, "CONCURRENTLY", ..]
                | ["REINDEX", "DATABASE" | "SYSTEM", ..]
        ),
    }
}

/// The word `token` is, upper case, if it is one.
fn word(text: &str, token: &Token) -> Option<String> {
    matches!(token.kind, TokenKind::Keyword | TokenKind::Word)
        .then(|| text[token.range.clone()].to_ascii_uppercase())
}

/// Whether MySQL commits the transaction the statement of `tokens` runs
/// in, by the words it starts with. What a procedure it calls does is not
/// known from them.
fn commits(text: &str, tokens: &[&Token], kind: StatementKind) -> bool {
    let words: Vec<String> = tokens.iter().filter_map(|token| word(text, token)).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words.as_slice() {
        // Of a temporary table, which only the session sees.
        []
        | ["CREATE" | "DROP", "TEMPORARY", ..]
        | ["CREATE", "OR", "REPLACE", "TEMPORARY", ..] => false,
        // MariaDB's `ANALYZE UPDATE …` runs what it explains.
        ["ANALYZE", next, ..] => matches!(*next, "TABLE" | "LOCAL" | "NO_WRITE_TO_BINLOG"),
        // `@@autocommit` is no word, but a parameter.
        ["SET", ..] => tokens.iter().any(|token| {
            let token = text[token.range.clone()].trim_start_matches('@');
            token.eq_ignore_ascii_case("autocommit") || token.eq_ignore_ascii_case("password")
        }),
        ["LOAD", "INDEX", ..] => true,
        [first, ..] => {
            kind == StatementKind::Schema
                || matches!(
                    *first,
                    "TRUNCATE"
                        | "OPTIMIZE"
                        | "REPAIR"
                        | "CHECK"
                        | "FLUSH"
                        | "CACHE"
                        | "RESET"
                        | "INSTALL"
                        | "UNINSTALL"
                )
        }
    }
}

/// Whether the statement of `tokens` destroys data at a stroke.
fn destructive(text: &str, tokens: &[&Token]) -> bool {
    // The words of each pair of parentheses apart, those outside first: a
    // `WHERE` counts only for the `DELETE` or `UPDATE` beside it.
    let mut open = vec![Vec::new()];
    let mut closed = Vec::new();
    for token in tokens {
        match &text[token.range.clone()] {
            "(" => open.push(Vec::new()),
            ")" if open.len() > 1 => closed.extend(open.pop()),
            _ => {
                if let (Some(words), Some(word)) = (open.last_mut(), word(text, token)) {
                    words.push(word);
                }
            }
        }
    }
    closed.extend(open.drain(1..));
    let top = &open[0];
    let has = |word: &str| top.iter().any(|top| top == word);
    match top.first().map(String::as_str) {
        Some("DROP" | "TRUNCATE") => true,
        Some("ALTER") => has("DROP") || has("TRUNCATE"),
        // MariaDB drops the table there was.
        Some("CREATE") => {
            top.starts_with(&["CREATE", "OR", "REPLACE"].map(str::to_owned)) && has("TABLE")
        }
        Some("DELETE" | "UPDATE") => !has("WHERE"),
        // These run a statement in them: `WITH d AS (DELETE FROM t …)`,
        // `WITH … DELETE FROM t`, `EXPLAIN ANALYZE DELETE FROM t`.
        Some("WITH" | "EXPLAIN" | "ANALYZE" | "DESCRIBE" | "DESC") => {
            changes_every_row(top)
                || closed.iter().any(|words| {
                    matches!(words.first().map(String::as_str), Some("DELETE" | "UPDATE"))
                        && changes_every_row(words)
                })
        }
        _ => false,
    }
}

/// Whether the `DELETE` or `UPDATE` in `words`, if there is one, has no
/// `WHERE` after it; `FOR UPDATE` and `ON CONFLICT DO UPDATE` are none.
fn changes_every_row(words: &[String]) -> bool {
    let at = (0..words.len()).rev().find(|at| {
        let before = at.checked_sub(1).map(|before| words[before].as_str());
        matches!(words[*at].as_str(), "DELETE" | "UPDATE")
            && !matches!(before, Some("FOR" | "DO" | "KEY" | "ON"))
    });
    at.is_some_and(|at| !words[at..].iter().any(|word| word == "WHERE"))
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
        if let Some(word) = word(text, token) {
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
        "BEGIN" | "START" | "COMMIT" | "ROLLBACK" | "ABORT" | "SAVEPOINT" | "RELEASE" | "END"
        | "LOCK" | "UNLOCK" | "XA" => StatementKind::Transaction,
        "PREPARE" | "SET" if has(&["TRANSACTION"]) => StatementKind::Transaction,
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
        for text in ["commit", "abort", "prepare transaction 'x'", "xa end 'x'"] {
            assert_eq!(kind(text), StatementKind::Transaction, "{text}");
        }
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
    fn tells_what_destroys_data() {
        let destroys = |text: &str| statements(text, Dialect::MySql)[0].destructive;
        assert!(destroys("drop table users"));
        assert!(destroys("TRUNCATE orders"));
        assert!(destroys("delete from users"));
        assert!(destroys("update users set admin = 1"));
        assert!(destroys("alter table users drop column bio"));
        assert!(destroys("with x as (select 1) delete from t"));
        assert!(!destroys("delete from users where id = 3"));
        assert!(!destroys("update users set a = (select 1 where 1) where id = 2"));
        assert!(!destroys("alter table users add column bio text"));
        assert!(!destroys("insert into t values (1)"));
        assert!(!destroys("select * from t"));
        assert!(destroys("update t set a = (select b from c where d)"), "the WHERE is inside");
        // Inside another statement.
        assert!(destroys("with d as (delete from t returning *) select * from d where id = 1"));
        assert!(!destroys("with d as (delete from t where id = 1 returning *) select * from d"));
        assert!(destroys("explain analyze delete from t"));
        assert!(destroys("explain (analyze) update t set a = 1"));
        assert!(destroys("analyze delete from t"), "MariaDB runs it");
        assert!(!destroys("analyze table t"));
        assert!(!destroys(
            "with x as (select 1) insert into t select 1 on conflict do update set a = 1"
        ));
        assert!(!destroys("with x as (select 1) select * from t for update"));
        // Drops what there was.
        assert!(destroys("create or replace table t (id int)"));
        assert!(!destroys("create or replace view v as select 1"));
        assert!(destroys("alter table t truncate partition p0"));
    }

    #[test]
    fn tells_what_refuses_a_transaction() {
        let alone = |text: &str, dialect| statements(text, dialect)[0].alone;
        for text in [
            "vacuum",
            "VACUUM (ANALYZE) t",
            "create database d",
            "drop database if exists d",
            "create index concurrently i on t (a)",
            "create unique index concurrently i on t (a)",
            "drop index concurrently i",
            "reindex table concurrently t",
            "reindex database d",
            "alter system set work_mem = '8MB'",
            "create tablespace s location '/x'",
        ] {
            assert!(alone(text, Dialect::Postgres), "{text}");
        }
        for text in ["create index i on t (a)", "reindex table t", "alter table t add a int"] {
            assert!(!alone(text, Dialect::Postgres), "{text}");
        }
        assert!(alone("vacuum", Dialect::Sqlite));
        assert!(!alone("create table t (a)", Dialect::Sqlite));
        assert!(!alone("optimize table t", Dialect::MySql));
    }

    #[test]
    fn tells_what_commits_in_mysql() {
        let commits = |text: &str| statements(text, Dialect::MySql)[0].commits;
        for text in [
            "create table t (id int)",
            "alter table t add a int",
            "drop table t",
            "truncate t",
            "rename table a to b",
            "analyze table t",
            "optimize table t",
            "grant select on t to u",
            "set autocommit = 1",
            "set @@session.autocommit = 1",
            "set @@autocommit = 1",
        ] {
            assert!(commits(text), "{text}");
        }
        for text in [
            "insert into t values (1)",
            "delete from t",
            "create temporary table t (id int)",
            "drop temporary table t",
            "analyze update t set a = 1",
            "set @a = 1",
            "select 1",
        ] {
            assert!(!commits(text), "{text}");
        }
        assert!(!statements("drop table t", Dialect::Postgres)[0].commits);
    }

    #[test]
    fn a_mysql_comment_needs_a_space() {
        let text = "select 1 --1 into outfile '/tmp/x'\nfrom t";
        assert_eq!(statements(text, Dialect::MySql)[0].kind, StatementKind::Change);
        assert_eq!(statements(text, Dialect::Postgres)[0].kind, StatementKind::Read);
        assert_eq!(texts("select 1 -- 1\n; select 2 --", Dialect::MySql), ["select 1", "select 2"]);
    }

    #[test]
    fn a_literal_is_the_text() {
        assert_eq!(Dialect::MySql.literal("it's a\\b"), "'it''s a\\\\b'");
        assert_eq!(Dialect::Postgres.literal("it's a\\b"), "'it''s a\\b'");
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
