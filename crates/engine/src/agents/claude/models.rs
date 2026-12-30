//! Claude Code's models: it lists them to a program that starts it as its
//! SDK does (`initialize`), records with each answer the model and effort
//! it came from, and switches with `/model` and `/effort`, which also keep
//! them for its new sessions.

use std::{collections::HashMap, io, path::Path, process::Command, time::Duration};

use protocol::{ModelChoice, ModelInUse};
use serde_json::Value;

use crate::{
    agents::models::{Catalog, InUse, Switch, Typed, effort},
    history::{json_lines, read_tail, unix_millis},
};

/// How long Claude Code may take to list its models: it starts, and may
/// ask its servers for those of the account.
const LISTS_WITHIN: Duration = Duration::from_secs(30);

/// The end of a session's file where its last answer is.
const TAIL: u64 = 2 * 1024 * 1024;

/// What it asks before it switches a conversation cached for one model to
/// another.
const ASKS_TO_SWITCH: &str = "Switch model?";

/// What its SDK asks first, answered with its models among others.
const INITIALIZE: &str = "{\"type\":\"control_request\",\"request_id\":\"floon\",\"request\":{\"subtype\":\"initialize\"}}\n";

/// The models `program` offers in `cwd`, as it tells its SDK.
pub(super) fn catalog(
    program: &Path,
    path: &std::ffi::OsStr,
    cwd: &Path,
    config: &Path,
) -> io::Result<Catalog> {
    let mut command = Command::new(program);
    command
        .args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
        ])
        .current_dir(cwd)
        .env("PATH", path)
        .env("NO_COLOR", "1");
    let finished = crate::child::run_with(command, Some(INITIALIZE.as_bytes()), LISTS_WITHIN)?;
    let out = String::from_utf8_lossy(&finished.stdout);
    let response = json_lines(&out)
        .find(|line| line["type"] == "control_response")
        .ok_or_else(|| io::Error::other("Claude Code did not list its models"))?;
    let saved = read_settings(config);
    Ok(read_catalog(&response["response"]["response"]["models"], &saved))
}

/// The user's settings, where Claude Code keeps the model for new sessions.
fn read_settings(config: &Path) -> Value {
    std::fs::read(config.join("settings.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(Value::Null)
}

/// The models of an `initialize` response: one choice for each model,
/// under the first name it is offered by. "Default" stands for one of the
/// others.
fn read_catalog(models: &Value, settings: &Value) -> Catalog {
    let mut catalog = Catalog::default();
    let mut by_model: HashMap<String, String> = HashMap::new();
    let mut default = None;
    for model in models.as_array().into_iter().flatten() {
        let Some(value) = model["value"].as_str() else { continue };
        let resolved = model["resolvedModel"].as_str().unwrap_or(value).to_owned();
        if value == "default" {
            default = Some(resolved);
            continue;
        }
        if let Some(first) = by_model.get(&resolved) {
            catalog.aliases.insert(value.to_owned(), first.clone());
            continue;
        }
        by_model.insert(resolved.clone(), value.to_owned());
        if resolved != value {
            catalog.aliases.insert(resolved, value.to_owned());
        }
        let efforts = if model["supportsEffort"].as_bool() == Some(true) {
            let levels = model["supportedEffortLevels"].as_array().into_iter().flatten();
            levels.filter_map(Value::as_str).map(effort).collect()
        } else {
            Vec::new()
        };
        let name = model["displayName"].as_str().unwrap_or(value).to_owned();
        catalog.choices.push(ModelChoice { id: value.to_owned(), name, efforts, group: None });
    }
    if let Some(resolved) = default.as_ref().and_then(|resolved| by_model.get(resolved)) {
        catalog.aliases.insert("default".to_owned(), resolved.clone());
    }
    let saved = settings["model"].as_str().unwrap_or("default");
    if let Some(model) = catalog.resolve(saved) {
        let effort = saved_effort(settings, &catalog, &model);
        catalog.default = Some(ModelInUse { model, effort });
    }
    catalog
}

/// The effort kept in `settings` for `model`, by the full id of the model.
fn saved_effort(settings: &Value, catalog: &Catalog, model: &str) -> Option<String> {
    let entries = settings["modelSettings"].as_object()?;
    entries.iter().find_map(|(id, entry)| {
        let level = entry["effortLevel"].as_str()?;
        (catalog.resolve(id).as_deref() == Some(model))
            .then(|| catalog.effort_of(model, Some(level)))
            .flatten()
    })
}

/// The model the session in `path` uses, by its last answer and the
/// switches made since.
pub(super) fn in_use(path: &Path, catalog: &Catalog) -> InUse {
    read_tail(path, TAIL).map_or_else(InUse::default, |tail| read_in_use(&tail, catalog))
}

fn read_in_use(tail: &str, catalog: &Catalog) -> InUse {
    let mut used = InUse::default();
    // A command it ran, as a line of its own, until the line of what it said.
    let mut ran: Option<(String, String)> = None;
    // Switched since the last prompt: what it says until the next is still
    // the turn before, by the model before.
    let mut switched = false;
    // When the turn going on started: what it says is dated by it, as a
    // switch while it went on is for the next.
    let mut turn = None;
    for line in json_lines(tail) {
        let at = line["timestamp"].as_str().and_then(unix_millis);
        if prompted(&line) {
            switched = false;
            turn = at;
        }
        match line["type"].as_str() {
            Some("assistant") => {
                let Some(model) = line["message"]["model"].as_str() else { continue };
                // Written by Claude Code itself, such as a note that it stopped.
                if model.starts_with('<') {
                    continue;
                }
                let replied = catalog.in_use(model, line["effort"].as_str());
                // After a switch, the turn going on says nothing of what is next.
                if !switched {
                    used.now.clone_from(&replied);
                    used.at = turn.or(at).or(used.at);
                }
                used.replied = replied;
            }
            Some("system") if line["subtype"] == "local_command" => {
                let run = &line["commandRun"];
                let content = line["content"].as_str().unwrap_or_default();
                let said = between(content, "<local-command-stdout>", "</local-command-stdout>")
                    .unwrap_or(content);
                let command = run["command"].as_str().unwrap_or_default();
                let args = run["args"].as_str().unwrap_or_default();
                if set(said) {
                    apply(&mut used, catalog, command, args, at);
                    switched = true;
                }
            }
            Some("user") => {
                let Some(content) = line["message"]["content"].as_str() else { continue };
                if let Some(command) = between(content, "<command-name>/", "</command-name>") {
                    let args =
                        between(content, "<command-args>", "</command-args>").unwrap_or_default();
                    ran = Some((command.to_owned(), args.to_owned()));
                } else if let Some(said) =
                    between(content, "<local-command-stdout>", "</local-command-stdout>")
                    && let Some((command, args)) = ran.take()
                    && set(said)
                {
                    apply(&mut used, catalog, &command, &args, at);
                    switched = true;
                }
            }
            _ => {}
        }
    }
    used
}

/// Whether a line is a prompt the user sent, which starts a turn: not a
/// command, a tool's result or a note Claude Code adds.
fn prompted(line: &Value) -> bool {
    if line["type"] != "user" || line["isMeta"] == true {
        return false;
    }
    let typed = |text: &str| !text.trim_start().starts_with('<');
    match &line["message"]["content"] {
        Value::String(text) => typed(text),
        Value::Array(parts) => parts
            .iter()
            .any(|part| part["type"] == "text" && part["text"].as_str().is_some_and(typed)),
        _ => false,
    }
}

/// Whether a command said it set what it was given: not when the user kept
/// the model, or it failed.
fn set(said: &str) -> bool {
    said.starts_with("Set ")
}

/// What a `/model` or `/effort` given `args` changed.
fn apply(used: &mut InUse, catalog: &Catalog, command: &str, args: &str, at: Option<u64>) {
    let args = args.trim();
    match command {
        "model" => {
            if let Some(model) = catalog.resolve(args) {
                let effort = used.now.as_ref().and_then(|now| now.effort.clone());
                let effort = catalog.effort_of(&model, effort.as_deref());
                used.now = Some(ModelInUse { model, effort });
                used.at = at.or(used.at);
            }
        }
        "effort" => {
            if let Some(now) = used.now.as_mut() {
                now.effort = catalog.effort_of(&now.model, Some(args));
                used.at = at.or(used.at);
            }
        }
        _ => {}
    }
}

/// The text of `text` between `open` and `close`.
fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(open)?;
    rest.split_once(close).map(|(inside, _)| inside)
}

/// The commands that take it from `from` to `to`.
pub(super) fn switch(to: &ModelInUse, from: Option<&ModelInUse>) -> Switch {
    let mut typed = Vec::new();
    let other_model = from.is_none_or(|from| from.model != to.model);
    if other_model {
        typed.push(Typed { line: format!("/model {}", to.model), confirm: Some(ASKS_TO_SWITCH) });
    }
    if let Some(effort) = &to.effort
        && (other_model || from.and_then(|from| from.effort.as_ref()) != Some(effort))
    {
        typed.push(Typed::line(format!("/effort {effort}")));
    }
    Switch::Type(typed)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn models() -> Value {
        json!([
            {"value": "default", "resolvedModel": "claude-opus-5-6", "displayName": "Default (recommended)",
             "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high"]},
            {"value": "opus", "resolvedModel": "claude-opus-5-6", "displayName": "Opus 5.6",
             "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high"]},
            {"value": "haiku", "resolvedModel": "claude-haiku-5-5", "displayName": "Haiku 5.5",
             "supportsEffort": true, "supportedEffortLevels": ["low", "medium"]},
            {"value": "claude-haiku-4-5", "displayName": "Haiku 4.5", "overflow": true},
        ])
    }

    #[test]
    fn lists_each_model_once_under_its_first_name() {
        let catalog = read_catalog(&models(), &Value::Null);
        let ids: Vec<_> = catalog.choices.iter().map(|choice| choice.id.as_str()).collect();
        assert_eq!(ids, ["opus", "haiku", "claude-haiku-4-5"]);
        assert_eq!(catalog.choices[1].efforts.len(), 2);
        assert_eq!(catalog.choices[2].efforts.len(), 0);
        assert_eq!(catalog.resolve("claude-opus-5-6").as_deref(), Some("opus"));
        assert_eq!(catalog.default, Some(ModelInUse { model: "opus".into(), effort: None }));
    }

    #[test]
    fn a_new_session_uses_the_model_kept_in_the_settings() {
        let settings = json!({"model": "haiku", "modelSettings": {"claude-haiku-5-5": {"effortLevel": "low"}}});
        let catalog = read_catalog(&models(), &settings);
        let kept = ModelInUse { model: "haiku".into(), effort: Some("low".into()) };
        assert_eq!(catalog.default, Some(kept));
    }

    #[test]
    fn the_last_answer_and_switches_since_say_what_it_uses() {
        let catalog = read_catalog(&models(), &Value::Null);
        let tail = [
            r#"{"type":"assistant","timestamp":"2026-12-30T08:00:00Z","effort":"high","message":{"model":"claude-opus-5-6"}}"#,
            r#"{"type":"system","subtype":"local_command","timestamp":"2026-12-30T08:01:00Z","commandRun":{"command":"model","args":"haiku"},"content":"<local-command-stdout>Set model to Haiku 5.5</local-command-stdout>"}"#,
            r#"{"type":"system","subtype":"local_command","timestamp":"2026-12-30T08:02:00Z","commandRun":{"command":"effort","args":"low"},"content":"<local-command-stdout>Set effort level to low</local-command-stdout>"}"#,
            r#"{"type":"system","subtype":"local_command","timestamp":"2026-12-30T08:03:00Z","commandRun":{"command":"model","args":"opus"},"content":"<local-command-stdout>Kept model as Haiku 5.5</local-command-stdout>"}"#,
        ]
        .join("\n");
        let used = read_in_use(&tail, &catalog);
        assert_eq!(
            used.now,
            Some(ModelInUse { model: "haiku".into(), effort: Some("low".into()) })
        );
        assert_eq!(
            used.replied,
            Some(ModelInUse { model: "opus".into(), effort: Some("high".into()) })
        );
        assert_eq!(used.at, unix_millis("2026-12-30T08:02:00Z"));
    }

    #[test]
    fn the_turn_going_on_when_it_switched_is_by_the_model_before() {
        let catalog = read_catalog(&models(), &Value::Null);
        let answer = r#"{"type":"assistant","message":{"model":"claude-opus-5-6"}}"#;
        let switched = r#"{"type":"system","subtype":"local_command","commandRun":{"command":"model","args":"haiku"},"content":"<local-command-stdout>Set model to Haiku 5.5</local-command-stdout>"}"#;
        let result =
            r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}"#;
        let tail = [answer, switched, result, answer].join("\n");
        let haiku = Some(ModelInUse { model: "haiku".into(), effort: None });
        assert_eq!(read_in_use(&tail, &catalog).now, haiku);
        // The next prompt goes to it: what answers says again, dated by it.
        let prompt =
            r#"{"type":"user","timestamp":"2026-12-30T08:00:00Z","message":{"content":"Go on"}}"#;
        let late = r#"{"type":"assistant","timestamp":"2026-12-30T08:05:00Z","message":{"model":"claude-opus-5-6"}}"#;
        let tail = [answer, switched, prompt, late].join("\n");
        let used = read_in_use(&tail, &catalog);
        assert_eq!(used.now, Some(ModelInUse { model: "opus".into(), effort: None }));
        assert_eq!(used.at, unix_millis("2026-12-30T08:00:00Z"));
    }

    #[test]
    fn switches_the_model_and_then_the_effort() {
        let from = ModelInUse { model: "opus".into(), effort: Some("high".into()) };
        let to = ModelInUse { model: "haiku".into(), effort: Some("low".into()) };
        let Switch::Type(typed) = switch(&to, Some(&from)) else { panic!("typed") };
        let lines: Vec<_> = typed.iter().map(|typed| typed.line.as_str()).collect();
        assert_eq!(lines, ["/model haiku", "/effort low"]);
        assert_eq!(typed[0].confirm, Some(ASKS_TO_SWITCH));
        let only_effort = ModelInUse { model: "opus".into(), effort: Some("low".into()) };
        let Switch::Type(typed) = switch(&only_effort, Some(&from)) else { panic!("typed") };
        assert_eq!(typed, [Typed::line("/effort low".into())]);
    }
}
