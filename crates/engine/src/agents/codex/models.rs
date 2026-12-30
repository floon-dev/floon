//! Codex's models: its catalog (`codex debug models`), the model and effort
//! of each session in its database, those of each turn in its rollout, and
//! `/model <model> --reasoning=<effort>`, which switches only the session.

use std::{ffi::OsStr, io, path::Path, process::Command, time::Duration};

use protocol::{ModelChoice, ModelInUse};
use serde_json::Value;

use crate::{
    agents::models::{Catalog, InUse, Switch, Typed, effort},
    history::{json_lines, open_database, read_tail},
};

/// How long Codex may take to list its models: it may fetch them first.
const LISTS_WITHIN: Duration = Duration::from_secs(20);

/// The end of a rollout where its last turn begins.
const TAIL: u64 = 2 * 1024 * 1024;

/// The models `program` offers, and those a new session takes from the
/// configuration in `home`.
pub(super) fn catalog(program: Option<&Path>, path: &OsStr, home: &Path) -> io::Result<Catalog> {
    let listed = match program {
        Some(program) => {
            let mut command = Command::new(program);
            command.args(["debug", "models"]).env("PATH", path).env("NO_COLOR", "1");
            let finished = crate::child::run(command, LISTS_WITHIN)?;
            finished.status.success().then_some(finished.stdout)
        }
        None => None,
    };
    // What it fetched last time, where it cannot tell now.
    let bytes = match listed {
        Some(bytes) => bytes,
        None => std::fs::read(home.join("models_cache.json"))?,
    };
    let models: Value = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    let config = std::fs::read_to_string(home.join("config.toml")).unwrap_or_default();
    Ok(read_catalog(&models["models"], &config))
}

/// The models it shows in its own list, in its order.
fn read_catalog(models: &Value, config: &str) -> Catalog {
    let mut catalog = Catalog::default();
    for model in models.as_array().into_iter().flatten() {
        let Some(slug) = model["slug"].as_str() else { continue };
        if model["visibility"].as_str().is_some_and(|visibility| visibility != "list") {
            continue;
        }
        let levels = model["supported_reasoning_levels"].as_array().into_iter().flatten();
        let efforts = levels.filter_map(|level| level["effort"].as_str()).map(effort).collect();
        let name = model["display_name"].as_str().unwrap_or(slug).to_owned();
        catalog.choices.push(ModelChoice { id: slug.to_owned(), name, efforts, group: None });
        if let Some(own) = model["default_reasoning_level"].as_str() {
            catalog.own_efforts.insert(slug.to_owned(), own.to_owned());
        }
    }
    let model = top_level(config, "model")
        .and_then(|model| catalog.resolve(&model))
        .or_else(|| catalog.choices.first().map(|choice| choice.id.clone()));
    if let Some(model) = model {
        let effort = top_level(config, "model_reasoning_effort")
            .and_then(|effort| catalog.effort_of(&model, Some(&effort)))
            .or_else(|| catalog.own_effort(&model));
        catalog.default = Some(ModelInUse { model, effort });
    }
    catalog
}

/// The text value of `key` in a TOML file's top level, before its first
/// table.
fn top_level(config: &str, key: &str) -> Option<String> {
    config.lines().map(str::trim).take_while(|line| !line.starts_with('[')).find_map(|line| {
        let (name, value) = line.split_once('=')?;
        if name.trim() != key {
            return None;
        }
        let value = value.split('#').next()?.trim();
        Some(value.trim_matches(|c| c == '"' || c == '\'').to_owned())
            .filter(|value| !value.is_empty())
    })
}

/// The model of session `id` in `database`, and that of its last turn.
pub(super) fn in_use(database: &Path, id: &str, catalog: &Catalog) -> InUse {
    let Some(connection) = open_database(database) else { return InUse::default() };
    let row = connection.query_row(
        "SELECT model, reasoning_effort, rollout_path FROM threads WHERE id = ?1",
        [id],
        |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        },
    );
    let Ok((model, reasoning, rollout)) = row else { return InUse::default() };
    let now = model.and_then(|model| catalog.in_use(&model, reasoning.as_deref()));
    let tail =
        rollout.filter(|path| !path.is_empty()).and_then(|path| read_tail(Path::new(&path), TAIL));
    let replied = tail.and_then(|tail| last_turn(&tail, catalog));
    // It records a switch at once.
    InUse { now, replied, at: None }
}

/// The model and effort of the last turn in the end of a rollout.
fn last_turn(tail: &str, catalog: &Catalog) -> Option<ModelInUse> {
    json_lines(tail).filter(|line| line["type"] == "turn_context").last().and_then(|line| {
        catalog.in_use(line["payload"]["model"].as_str()?, line["payload"]["effort"].as_str())
    })
}

/// The command that takes it from `from` to `to`.
pub(super) fn switch(to: &ModelInUse, from: Option<&ModelInUse>) -> Switch {
    let other_model = from.is_none_or(|from| from.model != to.model);
    let mut line = String::from("/model");
    if other_model {
        line.push(' ');
        line.push_str(&to.model);
    }
    if let Some(effort) = &to.effort {
        line.push_str(" --reasoning=");
        line.push_str(effort);
    }
    Switch::Type(vec![Typed::line(line)])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn models() -> Value {
        json!([
            {"slug": "gpt-6.3-astra", "display_name": "GPT-6.3-Astra", "visibility": "list",
             "default_reasoning_level": "low",
             "supported_reasoning_levels": [{"effort": "low"}, {"effort": "xhigh"}]},
            {"slug": "gpt-reserve", "visibility": "hide"},
            {"slug": "gpt-6-luna", "display_name": "GPT-6-Luna", "visibility": "list",
             "default_reasoning_level": "medium",
             "supported_reasoning_levels": [{"effort": "low"}, {"effort": "medium"}]},
        ])
    }

    #[test]
    fn lists_the_models_it_shows() {
        let catalog = read_catalog(&models(), "");
        let ids: Vec<_> = catalog.choices.iter().map(|choice| choice.id.as_str()).collect();
        assert_eq!(ids, ["gpt-6.3-astra", "gpt-6-luna"]);
        assert_eq!(catalog.choices[0].efforts[1].name, "Extra high");
        let first = ModelInUse { model: "gpt-6.3-astra".into(), effort: Some("low".into()) };
        assert_eq!(catalog.default, Some(first));
    }

    #[test]
    fn a_new_session_takes_the_configured_model() {
        let config =
            "model = \"gpt-6-luna\" # mine\nmodel_reasoning_effort = 'low'\n[tui]\nmodel = \"x\"\n";
        let catalog = read_catalog(&models(), config);
        assert_eq!(
            catalog.default,
            Some(ModelInUse { model: "gpt-6-luna".into(), effort: Some("low".into()) })
        );
    }

    #[test]
    fn the_last_turn_says_what_answered() {
        let catalog = read_catalog(&models(), "");
        let tail = [
            r#"{"type":"turn_context","payload":{"model":"gpt-6.3-astra","effort":"low"}}"#,
            r#"{"type":"turn_context","payload":{"model":"gpt-6-luna","effort":"medium"}}"#,
            r#"{"type":"event_msg","payload":{}}"#,
        ]
        .join("\n");
        let turn = last_turn(&tail, &catalog);
        assert_eq!(
            turn,
            Some(ModelInUse { model: "gpt-6-luna".into(), effort: Some("medium".into()) })
        );
    }

    #[test]
    fn switches_with_one_command() {
        let from = ModelInUse { model: "gpt-6-luna".into(), effort: Some("low".into()) };
        let to = ModelInUse { model: "gpt-6.3-astra".into(), effort: Some("xhigh".into()) };
        assert_eq!(
            switch(&to, Some(&from)),
            Switch::Type(vec![Typed::line("/model gpt-6.3-astra --reasoning=xhigh".into())])
        );
        let effort = ModelInUse { model: "gpt-6-luna".into(), effort: Some("medium".into()) };
        assert_eq!(
            switch(&effort, Some(&from)),
            Switch::Type(vec![Typed::line("/model --reasoning=medium".into())])
        );
    }
}
