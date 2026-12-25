//! Who may send which command, for every command there is, kept in
//! `rights.txt`: a right changes only where that file does.
//!
//! `FLOON_WRITE_RIGHTS=1 cargo test -p protocol --test rights` writes it.

use std::{collections::BTreeMap, fmt::Write as _, path::Path};

use model::{Axis, Workspace};
use protocol::{Command, Grant, Permit};
use serde_json::{Value, json};

mod samples;
use samples::{Samples, parse, tag};

/// Every command, as the schema describes them.
trait Commands {
    fn commands(&self) -> Vec<(String, Command)>;
}

impl Commands for Samples {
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
                    let mut whole = within.clone();
                    whole["type"] = json!(name);
                    made.push((format!("{name} {}", tag(form)), parse(&whole)));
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
