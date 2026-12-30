//! Antigravity CLI's models: `agy models` lists each model with each of its
//! efforts as a model of its own (`gemini-helium-high`, "Gemini Helium
//! (High)"), shown here as one model with its efforts. Its record names
//! the model of each answer; `/model <id>` switches, and keeps the choice
//! for its new sessions too.

use std::{ffi::OsStr, io, path::Path, process::Command, time::Duration};

use protocol::{ModelChoice, ModelInUse};
use serde_json::Value;

use crate::{
    agents::models::{Catalog, InUse, Switch, Typed, effort},
    history::{json_lines, read_tail, unix_millis},
};

/// How long it may take to list them: it asks its servers.
const LISTS_WITHIN: Duration = Duration::from_secs(30);

/// The end of a conversation's record where its last answer is.
const TAIL: u64 = 2 * 1024 * 1024;

/// The models `program` offers, and the one kept for new sessions in
/// `home`'s settings.
pub(super) fn catalog(program: &Path, path: &OsStr, home: &Path) -> io::Result<Catalog> {
    let mut command = Command::new(program);
    command.arg("models").env("PATH", path).env("NO_COLOR", "1");
    let finished = crate::child::run(command, LISTS_WITHIN)?;
    if !finished.status.success() {
        return Err(io::Error::other("agy did not list its models"));
    }
    let settings: Value = std::fs::read(home.join("settings.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(Value::Null);
    Ok(read_catalog(&String::from_utf8_lossy(&finished.stdout), settings["model"].as_str()))
}

/// The lines `<id>\t<label>` of `agy models`, as models with efforts; the
/// one named by `kept`, a label, is what new sessions take.
fn read_catalog(listed: &str, kept: Option<&str>) -> Catalog {
    let mut catalog = Catalog::default();
    for line in listed.lines() {
        let Some((id, label)) = line.split_once('\t') else { continue };
        let (id, label) = (id.trim(), label.trim());
        let (base, name, level) = match split(id, label) {
            Some((base, name, level)) => (base, name, Some(level)),
            None => (id.to_owned(), label.to_owned(), None),
        };
        let at = catalog.choices.iter().position(|choice| choice.id == base).unwrap_or_else(|| {
            catalog.choices.push(ModelChoice {
                id: base.clone(),
                name,
                efforts: Vec::new(),
                group: None,
            });
            catalog.choices.len() - 1
        });
        if let Some(level) = &level {
            catalog.choices[at].efforts.push(effort(level));
        }
        if kept == Some(label) {
            catalog.default = Some(ModelInUse { model: base, effort: level });
        }
    }
    for choice in &mut catalog.choices {
        choice.efforts.sort_by_key(|effort| rank(&effort.id));
    }
    catalog
}

/// The model, its name and the effort of an id with its label, e.g.
/// `gemini-helium-high` and "Gemini Helium (High)".
fn split(id: &str, label: &str) -> Option<(String, String, String)> {
    let (name, level) = label.strip_suffix(')')?.rsplit_once(" (")?;
    let level = level.to_lowercase();
    let base = id.strip_suffix(&format!("-{level}"))?;
    Some((base.to_owned(), name.to_owned(), level))
}

/// Where an effort goes among those of a model, from the least.
fn rank(effort: &str) -> usize {
    ["none", "minimal", "low", "medium", "high", "xhigh", "max"]
        .iter()
        .position(|known| *known == effort)
        .unwrap_or(usize::MAX)
}

/// A model's full id as one of `catalog`'s models with its effort.
fn read_id(id: &str, catalog: &Catalog) -> Option<ModelInUse> {
    if catalog.choice(id).is_some() {
        return Some(ModelInUse { model: id.to_owned(), effort: None });
    }
    catalog.choices.iter().find_map(|choice| {
        let level = id.strip_prefix(&choice.id)?.strip_prefix('-')?;
        choice
            .efforts
            .iter()
            .any(|effort| effort.id == level)
            .then(|| ModelInUse { model: choice.id.clone(), effort: Some(level.to_owned()) })
    })
}

/// The model of the last answer in the record at `path`. A switch shows
/// only with the next answer.
pub(super) fn in_use(path: &Path, catalog: &Catalog) -> InUse {
    read_tail(path, TAIL).map_or_else(InUse::default, |tail| read_in_use(&tail, catalog))
}

fn read_in_use(tail: &str, catalog: &Catalog) -> InUse {
    let last = json_lines(tail)
        .filter(|line| line["source"] == "MODEL" && line["model"].is_string())
        .last();
    let Some(last) = last else { return InUse::default() };
    let replied = last["model"].as_str().and_then(|id| read_id(id, catalog));
    let at = last["created_at"].as_str().and_then(unix_millis);
    InUse { now: replied.clone(), replied, at }
}

/// The command that has it go on with `to`.
pub(super) fn switch(to: &ModelInUse) -> Switch {
    let id = match &to.effort {
        Some(effort) => format!("{}-{effort}", to.model),
        None => to.model.clone(),
    };
    Switch::Type(vec![Typed::line(format!("/model {id}"))])
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTED: &str = "Fetching available models...\n\
        gemini-helium-high\tGemini Helium (High)\n\
        gemini-helium-xhigh\tGemini Helium (XHigh)\n\
        gemini-helium-low\tGemini Helium (Low)\n\
        gemini-4-hydrogen-medium\tGemini Hydrogen (Medium)\n\
        gemini-pro-orchestrator\tGemini Neon\n";

    #[test]
    fn lists_each_model_once_with_its_efforts_in_order() {
        let catalog = read_catalog(LISTED, Some("Gemini Hydrogen (Medium)"));
        let ids: Vec<_> = catalog.choices.iter().map(|choice| choice.id.as_str()).collect();
        assert_eq!(ids, ["gemini-helium", "gemini-4-hydrogen", "gemini-pro-orchestrator"]);
        assert_eq!(catalog.choices[0].name, "Gemini Helium");
        let efforts: Vec<_> =
            catalog.choices[0].efforts.iter().map(|effort| effort.id.as_str()).collect();
        assert_eq!(efforts, ["low", "high", "xhigh"]);
        assert_eq!(catalog.choices[2].efforts.len(), 0);
        let kept = ModelInUse { model: "gemini-4-hydrogen".into(), effort: Some("medium".into()) };
        assert_eq!(catalog.default, Some(kept));
    }

    #[test]
    fn the_last_answer_names_its_model_and_effort() {
        let catalog = read_catalog(LISTED, None);
        let tail = [
            r#"{"source":"MODEL","created_at":"2026-12-30T08:24:18Z","model":"gemini-helium-high"}"#,
            r#"{"source":"USER_INPUT","created_at":"2026-12-30T08:25:00Z"}"#,
            r#"{"source":"MODEL","created_at":"2026-12-30T08:25:10Z","model":"gemini-4-hydrogen-medium"}"#,
        ]
        .join("\n");
        let used = read_in_use(&tail, &catalog);
        let hydrogen =
            ModelInUse { model: "gemini-4-hydrogen".into(), effort: Some("medium".into()) };
        assert_eq!(used.now, Some(hydrogen.clone()));
        assert_eq!(used.replied, Some(hydrogen));
        assert_eq!(used.at, unix_millis("2026-12-30T08:25:10Z"));
    }

    #[test]
    fn switches_to_the_model_of_the_effort() {
        let to = ModelInUse { model: "gemini-helium".into(), effort: Some("xhigh".into()) };
        assert_eq!(
            switch(&to),
            Switch::Type(vec![Typed::line("/model gemini-helium-xhigh".into())])
        );
    }
}
