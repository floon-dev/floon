//! `OpenCode`'s models, by its background service's API (`opencode api`):
//! the models with their variants (its efforts), and the switch of a
//! session, which its open interface follows. The session's model is in
//! its database. A model is named `<provider>/<model>` here.

use std::{ffi::OsStr, io, path::Path, process::Command, time::Duration};

use protocol::{ModelChoice, ModelInUse};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};

use crate::{
    agents::models::{Catalog, InUse, Switch, effort},
    history::open_database,
};

/// How long its service may take to answer.
const ANSWERS_WITHIN: Duration = Duration::from_secs(15);

/// How often it is asked again while it still loads its models: its first
/// answer for a folder may come before they are.
const TRIES: u32 = 5;
const TRIES_APART: Duration = Duration::from_millis(500);

/// The variant that is none in particular, which it shows first.
const DEFAULT: &str = "default";

/// The models `program` offers in `cwd`, and the one new sessions take.
pub(super) fn catalog(program: &Path, path: &OsStr, cwd: &Path) -> io::Result<Catalog> {
    let location = format!("location[directory]={}", cwd.display());
    let mut models = Value::Null;
    for tried in 0..TRIES {
        if tried > 0 {
            std::thread::sleep(TRIES_APART);
        }
        models = api(program, path, &["model.list", "--param", &location])?;
        if models["data"].as_array().is_some_and(|data| !data.is_empty()) {
            break;
        }
    }
    let default =
        api(program, path, &["model.default", "--param", &location]).unwrap_or(Value::Null);
    Ok(read_catalog(&models["data"], &default["data"]))
}

/// Asks its service, through its program, which finds it.
fn api(program: &Path, path: &OsStr, args: &[&str]) -> io::Result<Value> {
    let mut command = Command::new(program);
    command.arg("api").args(args).env("PATH", path).env("NO_COLOR", "1");
    let finished = crate::child::run(command, ANSWERS_WITHIN)?;
    if !finished.status.success() {
        let said = String::from_utf8_lossy(&finished.stderr).trim().to_owned();
        return Err(io::Error::other(format!("OpenCode did not answer: {said}")));
    }
    if finished.stdout.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&finished.stdout).map_err(io::Error::other)
}

fn read_catalog(models: &Value, default: &Value) -> Catalog {
    let mut catalog = Catalog::default();
    for model in models.as_array().into_iter().flatten() {
        if model["type"].as_str().is_some_and(|kind| kind != "chat")
            || model["enabled"].as_bool() == Some(false)
        {
            continue;
        }
        let Some(id) = name(model) else { continue };
        let variants = model["variants"].as_array().into_iter().flatten();
        let mut efforts: Vec<_> =
            variants.filter_map(|variant| variant["id"].as_str()).map(effort).collect();
        if !efforts.is_empty() {
            efforts.insert(0, effort(DEFAULT));
            catalog.own_efforts.insert(id.clone(), DEFAULT.to_owned());
        }
        let shown = model["name"].as_str().unwrap_or(&id).to_owned();
        catalog.choices.push(ModelChoice { id, name: shown, efforts, group: None });
    }
    catalog.default = name(default).and_then(|model| catalog.in_use(&model, Some(DEFAULT)));
    catalog
}

/// `<provider>/<model>` of a model as its API and database name it.
fn name(model: &Value) -> Option<String> {
    let provider = model["providerID"].as_str()?;
    let id = model["id"].as_str().or_else(|| model["modelID"].as_str())?;
    Some(format!("{provider}/{id}"))
}

/// What the session `id` goes on with, and what its last answer came from.
pub(super) fn in_use(database: &Path, id: &str, catalog: &Catalog) -> InUse {
    let Some(connection) = open_database(database) else { return InUse::default() };
    let read = |sql: &str| -> Option<Value> {
        let text: Option<String> =
            connection.query_row(sql, [id], |row| row.get(0)).optional().ok()??;
        serde_json::from_str(&text?).ok()
    };
    let now = read("SELECT model FROM session_v2 WHERE id = ?1");
    let replied = read(
        "SELECT json_extract(data, '$.model') FROM session_message
         WHERE session_id = ?1 AND type = 'assistant' ORDER BY seq DESC LIMIT 1",
    );
    let used = |model: Option<Value>| {
        let model = model?;
        catalog.in_use(&name(&model)?, Some(model["variant"].as_str().unwrap_or(DEFAULT)))
    };
    // A switch through its service is recorded at once.
    InUse { now: used(now), replied: used(replied), at: None }
}

/// The call that has the session `session` go on with `to`.
pub(super) fn switch(session: &str, to: &ModelInUse) -> Option<Switch> {
    let (provider, model) = to.model.split_once('/')?;
    let mut chosen = json!({ "id": model, "providerID": provider });
    if let Some(variant) = to.effort.as_deref().filter(|variant| *variant != DEFAULT) {
        chosen["variant"] = json!(variant);
    }
    let body = json!({ "model": chosen }).to_string();
    let args =
        ["api", "session.switchModel", "--param", &format!("sessionID={session}"), "-d", &body];
    Some(Switch::Run(args.map(str::to_owned).to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn models() -> Value {
        json!([
            {"id": "big-pickle", "providerID": "opencode", "type": "chat", "name": "Big Pickle", "variants": []},
            {"id": "deepseek-flash", "providerID": "opencode", "type": "chat", "name": "DeepSeek Flash",
             "variants": [{"id": "low"}, {"id": "max"}]},
            {"id": "embedder", "providerID": "opencode", "type": "embedding", "name": "Embedder"},
        ])
    }

    #[test]
    fn lists_chat_models_with_their_variants_after_the_default() {
        let default = json!({"id": "deepseek-flash", "providerID": "opencode"});
        let catalog = read_catalog(&models(), &default);
        let ids: Vec<_> = catalog.choices.iter().map(|choice| choice.id.as_str()).collect();
        assert_eq!(ids, ["opencode/big-pickle", "opencode/deepseek-flash"]);
        let efforts: Vec<_> =
            catalog.choices[1].efforts.iter().map(|effort| effort.id.as_str()).collect();
        assert_eq!(efforts, ["default", "low", "max"]);
        let deepseek =
            ModelInUse { model: "opencode/deepseek-flash".into(), effort: Some("default".into()) };
        assert_eq!(catalog.default, Some(deepseek));
    }

    #[test]
    fn reads_the_session_and_its_last_answer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("opencode.db");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            r#"CREATE TABLE session_v2 (id TEXT, model TEXT);
               CREATE TABLE session_message (session_id TEXT, type TEXT, seq INTEGER, data TEXT);
               INSERT INTO session_v2 VALUES ('s', '{"id":"deepseek-flash","providerID":"opencode","variant":"low"}');
               INSERT INTO session_message VALUES
                 ('s', 'assistant', 1, '{"model":{"id":"big-pickle","providerID":"opencode","variant":"default"}}'),
                 ('s', 'model-switched', 2, '{}');"#,
        )
        .unwrap();
        let used = in_use(&path, "s", &read_catalog(&models(), &Value::Null));
        let now =
            ModelInUse { model: "opencode/deepseek-flash".into(), effort: Some("low".into()) };
        assert_eq!(used.now, Some(now));
        assert_eq!(
            used.replied,
            Some(ModelInUse { model: "opencode/big-pickle".into(), effort: None })
        );
    }

    #[test]
    fn switches_through_its_service() {
        let to =
            ModelInUse { model: "opencode/deepseek-flash".into(), effort: Some("default".into()) };
        let Some(Switch::Run(args)) = switch("ses_1", &to) else { panic!("run") };
        assert_eq!(args[..4], ["api", "session.switchModel", "--param", "sessionID=ses_1"]);
        assert_eq!(args[5], r#"{"model":{"id":"deepseek-flash","providerID":"opencode"}}"#);
    }
}
