//! Who may send which command, for every command there is, kept in
//! `rights.txt`: a right changes only where that file does.
//!
//! `FLOON_WRITE_RIGHTS=1 cargo test -p protocol --test rights` writes it.

use std::{collections::BTreeMap, fmt::Write as _, path::Path};

use model::{Axis, Workspace};
use protocol::{Command, Grant, Permit};
use serde_json::{Map, Value, json};

/// Makes commands as the schema describes them.
struct Samples {
    defs: Map<String, Value>,
    /// What stands for the ids of this kind.
    ids: BTreeMap<&'static str, Value>,
}

impl Samples {
    fn resolve<'a>(&'a self, schema: &'a Value) -> &'a Value {
        match schema["$ref"].as_str() {
            Some(name) => &self.defs[name.trim_start_matches("#/$defs/")],
            None => schema,
        }
    }

    /// The forms `schema` comes in.
    fn forms<'a>(&'a self, schema: &'a Value) -> Vec<&'a Value> {
        let schema = self.resolve(schema);
        match schema.get("oneOf").or_else(|| schema.get("anyOf")).and_then(Value::as_array) {
            Some(forms) => forms.iter().flat_map(|form| self.forms(form)).collect(),
            None => vec![schema],
        }
    }

    /// One value of `schema`.
    fn one(&self, schema: &Value) -> Value {
        if let Some(id) = schema["$ref"].as_str().and_then(|name| self.ids.get(&name[8..])) {
            return id.clone();
        }
        let schema = self.forms(schema)[0];
        if let Some(value) = schema.get("const").or_else(|| schema["enum"].get(0)) {
            return value.clone();
        }
        let kind = schema["type"].as_str().or_else(|| schema["type"][0].as_str());
        match kind {
            Some("object") => self.object(schema),
            Some("array") => match schema["prefixItems"].as_array() {
                Some(items) => items.iter().map(|item| self.one(item)).collect(),
                None => json!([self.one(&schema["items"])]),
            },
            Some("integer" | "number") => json!(1),
            Some("boolean") => json!(true),
            Some("string") => json!("x"),
            other => panic!("no sample of {other:?}: {schema}"),
        }
    }

    fn object(&self, schema: &Value) -> Value {
        let required = schema["required"].as_array().cloned().unwrap_or_default();
        let mut made = Map::new();
        for name in required.iter().filter_map(Value::as_str) {
            made.insert(name.to_owned(), self.one(&schema["properties"][name]));
        }
        Value::Object(made)
    }

    /// Every command, by name; one that carries another request, or input
    /// of several forms, once for each.
    fn commands(&self) -> Vec<(String, Command)> {
        let mut made = Vec::new();
        for form in self.defs["Command"]["oneOf"].as_array().expect("commands") {
            let base = self.object(form);
            let name = base["type"].as_str().expect("a tagged command");
            // A request within: its fields stand beside the command's name.
            if form.get("$ref").is_some() {
                for form in self.forms(&json!({ "$ref": form["$ref"] })) {
                    let within = self.object(form);
                    let command = if name == "database" {
                        // Both name themselves in `type`.
                        Command::Database(parse(&within))
                    } else {
                        let mut whole = within.clone();
                        whole["type"] = json!(name);
                        parse(&whole)
                    };
                    made.push((format!("{name} {}", tag(form)), command));
                }
            } else if name == "pane" {
                for form in self.forms(&form["properties"]["input"]) {
                    let mut whole = base.clone();
                    whole["input"] = self.object(form);
                    made.push((format!("{name} {}", tag(form)), parse(&whole)));
                }
            } else {
                made.push((name.to_owned(), parse(&base)));
            }
        }
        made
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|err| panic!("{err}: {value}"))
}

/// What tells a form from the others.
fn tag(form: &Value) -> &str {
    let mut parts = form["properties"].as_object().into_iter().flatten();
    let named = parts.clone().find_map(|(_, part)| part["const"].as_str());
    named.or_else(|| parts.next().map(|(name, _)| name.as_str())).unwrap_or_default()
}

fn rights() -> String {
    let mut workspace = Workspace::default();
    let project = workspace.add_project(Some("app".into()), "/tmp/app".into());
    let shared = workspace.project(project).unwrap().tabs[0].panes()[0].id;
    let other = workspace.split_pane(shared, Axis::Vertical).unwrap();
    let tab = workspace.project(project).unwrap().tabs[0].id;
    let ana = workspace.add_person("Ana");
    workspace.add_guest(shared, ana).unwrap();
    let mut writing = workspace.clone();
    writing.give_writing(shared, ana).unwrap();

    let schema = include_str!("../schema/client-message.json");
    let mut schema: Value = serde_json::from_str(schema).unwrap();
    let Value::Object(defs) = schema["$defs"].take() else { panic!("no definitions") };
    let samples = |pane| Samples {
        defs: defs.clone(),
        ids: BTreeMap::from([
            ("PaneId", json!(pane)),
            ("TabId", json!(tab)),
            ("ProjectId", json!(project)),
            ("PersonId", json!(ana)),
        ]),
    };
    let elsewhere = samples(other).commands();
    let mut told = String::from(
        "command                                  owner's device | guest: reads, writes, elsewhere\n",
    );
    for ((name, command), (_, elsewhere)) in samples(shared).commands().iter().zip(&elsewhere) {
        let (owner, guest) = (Permit::device(Grant::Owner), Permit::device(Grant::Guest(ana)));
        let may = [
            owner.allows(command, &workspace),
            guest.allows(command, &workspace),
            guest.allows(command, &writing),
            guest.allows(elsewhere, &writing),
        ]
        .map(|may| if may { "yes" } else { "-" });
        writeln!(told, "{name:40} {:14} | {:5} {:5} {}", may[0], may[1], may[2], may[3]).unwrap();
    }
    told
}

#[test]
fn every_command_is_allowed_to_whom_it_was() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/rights.txt");
    let now = rights();
    if std::env::var_os("FLOON_WRITE_RIGHTS").is_some() {
        std::fs::write(&path, &now).unwrap();
    }
    let kept = std::fs::read_to_string(&path).unwrap_or_default();
    for (kept, now) in kept.lines().zip(now.lines()) {
        assert_eq!(kept, now, "who may send it changed");
    }
    assert_eq!(kept, now, "commands were added or removed: write rights.txt");
}
