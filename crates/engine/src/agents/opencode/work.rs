//! When `OpenCode` worked, from its database: each message of the agent says
//! when it began and was done, and what it took. Its helpers are sessions
//! below the one that started them.

use std::{collections::HashMap, io, path::PathBuf};

use protocol::WorkTokens;
use rusqlite::Connection;
use serde_json::Value;

use crate::{
    agents::work::{CommitRun, Ledger, Ledgers, WorkReader, commit_folders},
    history::open_database,
};

/// Reads a session anew each time: they are small.
pub(super) struct Reader {
    database: PathBuf,
    session: String,
    main: Ledger,
    helpers: Vec<Ledger>,
}

impl Reader {
    pub(super) fn new(database: PathBuf, session: &str) -> Self {
        let session = session.to_owned();
        Self { database, session, main: Ledger::default(), helpers: Vec::new() }
    }
}

impl WorkReader for Reader {
    fn read(&mut self) -> io::Result<Ledgers<'_>> {
        let connection = open_database(&self.database)
            .ok_or_else(|| io::Error::other("cannot open the database"))?;
        self.main = ledger(&connection, &self.session).map_err(io::Error::other)?;
        self.helpers = helpers(&connection, &self.session)
            .and_then(|ids| ids.iter().map(|id| ledger(&connection, id)).collect())
            .map_err(io::Error::other)?;
        Ok(Ledgers { main: &self.main, helpers: self.helpers.iter().collect() })
    }
}

/// The sessions the session `id` started, and theirs.
fn helpers(connection: &Connection, id: &str) -> rusqlite::Result<Vec<String>> {
    let mut statement = connection.prepare(
        "WITH RECURSIVE helpers(id) AS (
             SELECT id FROM session_v2 WHERE parent_id = ?1
             UNION
             SELECT s.id FROM session_v2 AS s JOIN helpers ON s.parent_id = helpers.id)
         SELECT id FROM helpers WHERE id <> ?1",
    )?;
    statement.query_map([id], |row| row.get(0))?.collect()
}

fn ledger(connection: &Connection, session: &str) -> rusqlite::Result<Ledger> {
    let json = |data: String| serde_json::from_str::<Value>(&data).unwrap_or_default();
    // Its words, and the tools that matter: what they returned can be long.
    let mut statement = connection.prepare(
        "SELECT message_id, data FROM session_part
         WHERE session_id = ?1 AND (type = 'text' OR type = 'tool'
           AND (json_extract(data, '$.name') IN ('question', 'edit', 'write')
             OR json_extract(data, '$.state.input.command') LIKE '%commit%'))
         ORDER BY message_id, ordinal",
    )?;
    let mut parts: HashMap<String, Vec<Value>> = HashMap::new();
    for row in statement.query_map([session], |row| Ok((row.get(0)?, row.get(1)?)))? {
        let (message, data): (String, String) = row?;
        parts.entry(message).or_default().push(json(data));
    }
    let mut statement = connection.prepare(
        "SELECT id, type, time_created, data FROM session_message
         WHERE session_id = ?1 ORDER BY seq",
    )?;
    let mut ledger = Ledger::default();
    let mut rows = statement.query([session])?;
    while let Some(row) = rows.next()? {
        let (id, kind): (String, String) = (row.get(0)?, row.get(1)?);
        let created = u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0);
        let data = json(row.get(3)?);
        match kind.as_str() {
            "user" => ledger.prompt(created, data["text"].as_str().unwrap_or_default()),
            "assistant" => {
                let parts = parts.remove(&id).unwrap_or_default();
                answer(created, &data, &parts, &mut ledger);
            }
            "idle" => ledger.rests(created),
            _ => {}
        }
    }
    Ok(ledger)
}

/// A step of the agent, with what matters of it.
fn answer(created: u64, data: &Value, parts: &[Value], ledger: &mut Ledger) {
    ledger.works(created);
    let count = |value: &Value| value.as_u64().unwrap_or(0);
    let took = &data["tokens"];
    if took.is_object() {
        let model = &data["model"];
        let text = |value: &Value| value.as_str().map(str::to_owned);
        ledger.request(
            created,
            WorkTokens {
                model: text(&model["id"]).unwrap_or_default(),
                provider: text(&model["providerID"]),
                requests: 1,
                input: count(&took["input"]),
                cache_read: count(&took["cache"]["read"]),
                cache_write: count(&took["cache"]["write"]),
                cache_write_hour: 0,
                // It counts the thinking apart.
                output: count(&took["output"]) + count(&took["reasoning"]),
                cost: None,
            },
        );
    }
    for tool in parts {
        if let Some(text) = tool["text"].as_str() {
            ledger.answered(created, text);
            continue;
        }
        let time = |key: &str| tool["time"][key].as_u64();
        let from = time("ran").or_else(|| time("created")).unwrap_or(created);
        let to = time("completed");
        if tool["name"] == "question" {
            ledger.rests(from);
        }
        let input = &tool["state"]["input"];
        let edits = tool["name"] == "edit" || tool["name"] == "write";
        if let Some(file) = input["path"].as_str().filter(|_| edits)
            && tool["state"]["status"] == "completed"
        {
            ledger.edited(to.unwrap_or(from), file.into());
        }
        let folder = input["workdir"].as_str().map(PathBuf::from);
        let command = input["command"].as_str();
        let folders = command.and_then(|command| commit_folders(command, folder.as_deref()));
        if let Some((to, folders)) = to.zip(folders) {
            ledger.ran_commit(CommitRun { from, to, folders });
        }
        if let Some(to) = to {
            ledger.works(to);
        }
    }
    if let Some(completed) = data["time"]["completed"].as_u64() {
        ledger.works(completed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::work::stretches;

    #[test]
    fn messages_and_those_of_helpers_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("opencode.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            r#"CREATE TABLE session_v2 (id TEXT, parent_id TEXT);
             CREATE TABLE session_message (id TEXT, session_id TEXT, type TEXT, seq INTEGER,
                time_created INTEGER, data TEXT);
             CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INTEGER,
                type TEXT, data TEXT);
             INSERT INTO session_v2 VALUES ('a', NULL), ('b', 'a');
             INSERT INTO session_message VALUES
                ('1', 'a', 'user', 1, 1000, '{"text":"Go"}'),
                ('2', 'a', 'assistant', 2, 2000, '{"model":{"id":"pickle","providerID":"opencode"},
                    "tokens":{"input":9,"output":4,"reasoning":2,"cache":{"read":7,"write":1}},
                    "time":{"completed":9000000}}'),
                ('3', 'a', 'idle', 3, 9001000, '{}'),
                ('4', 'b', 'assistant', 1, 3000, '{"model":{"id":"pickle","providerID":"opencode"},
                    "tokens":{"input":1,"output":1}}');
             INSERT INTO session_part VALUES
                ('2', 'a', 0, 'tool', '{"name":"bash","state":{"input":{"command":"git commit -m x"}},
                    "time":{"ran":4000,"completed":5000}}'),
                ('2', 'a', 1, 'tool', '{"name":"question","state":{"input":{}},
                    "time":{"ran":6000,"completed":8999000}}'),
                ('2', 'a', 4, 'text', '{"text":"\n# New\nA lot"}'),
                ('2', 'a', 2, 'tool', '{"name":"write","state":{"status":"completed",
                    "input":{"path":"/src/a"}},"time":{"ran":3000,"completed":3500}}'),
                ('2', 'a', 3, 'tool', '{"name":"edit","state":{"status":"error",
                    "input":{"path":"/src/b"}},"time":{"ran":3600,"completed":3700}}');"#,
        )
        .unwrap();
        let mut reader = Reader::new(path, "a");
        let ledgers = reader.read().unwrap();
        assert_eq!(ledgers.main.commit_runs()[0].to, 5000);
        let found = stretches(&ledgers, &[]);
        let times: Vec<_> = found.iter().map(|s| (s.began, s.ended)).collect();
        // Not while its question waited.
        assert_eq!(times, [(1000, 6000), (8_999_000, 9_001_000)]);
        assert_eq!(found[0].prompt.as_deref(), Some("Go"));
        assert_eq!(found[0].files, [PathBuf::from("/src/a")]);
        assert_eq!(found[0].headings, ["New"]);
        let took = &found[0].tokens[0];
        assert_eq!((took.requests, took.input, took.output, took.cache_read), (2, 10, 7, 7));
        assert_eq!(took.provider.as_deref(), Some("opencode"));
    }
}
