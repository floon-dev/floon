//! Who may send which command, for every command there is, kept in
//! `rights.txt`: a right changes only where that file does.
//!
//! `FLOON_WRITE_RIGHTS=1 cargo test -p protocol --test rights` writes it.

use std::{collections::BTreeMap, fmt::Write as _, path::Path};

use model::{Axis, Workspace};
use protocol::{Command, Grant, Permit};
use serde_json::{Value, json};

mod samples;
use samples::{Samples, parse};

/// Every request, by its method; input for a terminal once for each kind.
fn commands(document: &Value, samples: &Samples) -> Vec<(String, Command)> {
    let mut made = Vec::new();
    for method in document["methods"].as_array().unwrap() {
        let name = method["name"].as_str().unwrap();
        if name == "initialize" {
            continue;
        }
        let call = samples.call(method);
        if name == "terminal.input" {
            for form in samples.forms(&json!({ "$ref": "#/components/schemas/PaneInput" })) {
                let mut call = call.clone();
                let input = samples.object(form);
                let kind = input.as_object().unwrap().keys().next().unwrap().clone();
                call["params"]["input"] = input;
                made.push((format!("{name} {kind}"), parse(&call)));
            }
        } else {
            made.push((name.to_owned(), parse(&call)));
        }
    }
    made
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

    let document = protocol::reference::openrpc();
    let samples = |pane| Samples {
        defs: document["components"]["schemas"].as_object().unwrap().clone(),
        ids: BTreeMap::from([
            ("PaneId", json!(pane)),
            ("TabId", json!(tab)),
            ("ProjectId", json!(project)),
            ("PersonId", json!(ana)),
        ]),
    };
    let elsewhere = commands(&document, &samples(other));
    let mut told = String::from(
        "method                                   owner's device | guest: reads, writes, elsewhere\n",
    );
    for ((name, command), (_, elsewhere)) in
        commands(&document, &samples(shared)).iter().zip(&elsewhere)
    {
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
