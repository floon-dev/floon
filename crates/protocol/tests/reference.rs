//! The protocol's reference, made of the code and checked in: the `OpenRPC`
//! document, and a page to read. `FLOON_WRITE_SCHEMA=1 cargo test -p
//! protocol --test reference` writes both; what changed for clients raises
//! `PROTOCOL_REVISION`, or `PROTOCOL_VERSION` if it breaks them, which a
//! release checks (`scripts/check-protocol.sh`).

use std::{collections::BTreeMap, fmt::Write as _, path::Path};

use protocol::{
    Command, Method, Topic,
    reference::{ALWAYS, kind, openrpc},
    wire::{PROTOCOL_REVISION, PROTOCOL_VERSION},
};
use serde_json::{Value, json};

mod samples;
use samples::{Samples, parse};

/// The document, each method with the right it needs.
fn document() -> Value {
    let mut document = openrpc();
    let samples = Samples {
        defs: document["components"]["schemas"].as_object().unwrap().clone(),
        ids: BTreeMap::new(),
    };
    for method in document["methods"].as_array_mut().unwrap() {
        if method["name"] == "initialize" {
            continue;
        }
        let command: Command = parse(&samples.call(method));
        method["x-right"] = json!(command.right());
    }
    document
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// How a page names `schema`.
fn type_of(schema: &Value) -> String {
    if let Some(name) = schema["$ref"].as_str() {
        return name.rsplit('/').next().unwrap().to_owned();
    }
    if let Some(forms) = schema["anyOf"].as_array().or(schema["oneOf"].as_array()) {
        let forms: Vec<String> = forms.iter().map(type_of).collect();
        return forms.join(" or ");
    }
    if let Some(value) = schema.get("const") {
        return value.to_string();
    }
    let kinds: Vec<&str> = match &schema["type"] {
        Value::Array(kinds) => kinds.iter().map(text).collect(),
        kind => vec![text(kind)],
    };
    let named = kinds.iter().map(|kind| match *kind {
        "array" if schema["items"].is_object() => format!("{}[]", type_of(&schema["items"])),
        kind => kind.to_owned(),
    });
    named.collect::<Vec<_>>().join(" or ")
}

fn params(page: &mut String, of: &Value) {
    let params = of["params"].as_array().unwrap();
    if params.is_empty() {
        return;
    }
    page.push_str("| Parameter | Type | |\n|---|---|---|\n");
    for param in params {
        let optional = if param["required"] == true { "" } else { " (optional)" };
        let about = text(&param["description"]).split_whitespace().collect::<Vec<_>>().join(" ");
        let about = about.replace('|', "\\|");
        let row = format!(
            "| `{}`{optional} | {} | {about}",
            text(&param["name"]),
            type_of(&param["schema"])
        );
        writeln!(page, "{} |", row.trim_end()).unwrap();
    }
    page.push('\n');
}

fn about(page: &mut String, of: &Value) {
    let about = of.get("description").unwrap_or(&of["summary"]);
    writeln!(page, "{}\n", text(about)).unwrap();
}

/// The page: a table of all, then each method and event.
fn page(document: &Value) -> String {
    let mut page = format!(
        "# Protocol reference\n\nEvery method and event of version {PROTOCOL_VERSION}, revision \
         {PROTOCOL_REVISION}. [protocol.md](protocol.md) says how they are used. Generated from \
         the code: do not edit.\n\nThe types named here are in \
         [`openrpc.json`](../../crates/protocol/schema/openrpc.json), which also describes all of \
         this for programs ([OpenRPC](https://open-rpc.org)).\n\n## Methods\n\n| Method | |\n|---|---|\n"
    );
    let methods = document["methods"].as_array().unwrap();
    for method in methods {
        let name = text(&method["name"]);
        let anchor = name.replace('.', "");
        writeln!(page, "| [`{name}`](#{anchor}) | {} |", text(&method["summary"])).unwrap();
    }
    page.push_str("\n## Events\n\n| Event | |\n|---|---|\n");
    let events = document["x-events"].as_array().unwrap();
    for event in events {
        let name = text(&event["name"]);
        let anchor = name.replace('.', "");
        writeln!(page, "| [`{name}`](#{anchor}) | {} |", text(&event["summary"])).unwrap();
    }
    page.push_str("\n## What floon asks of plugins\n\n| Request | |\n|---|---|\n");
    let of_plugins = document["x-plugin-calls"].as_array().unwrap();
    for call in of_plugins {
        let name = text(&call["name"]);
        let anchor = name.replace('.', "");
        writeln!(page, "| [`{name}`](#{anchor}) | {} |", text(&call["summary"])).unwrap();
    }
    page.push_str("\n## Errors\n\n| `data.kind` | `code` | |\n|---|---|---|\n");
    for (kind, error) in document["components"]["errors"].as_object().unwrap() {
        writeln!(page, "| `{kind}` | {} | {} |", error["code"], text(&error["message"])).unwrap();
    }
    let always: Vec<String> = ALWAYS.iter().map(|code| format!("`{}`", kind(*code))).collect();
    writeln!(page, "\nEvery method can fail with {}; each names what else.\n", always.join(", "))
        .unwrap();
    page.push_str("## Each method\n\n");
    for method in methods {
        writeln!(page, "### `{}`\n", text(&method["name"])).unwrap();
        about(&mut page, method);
        params(&mut page, method);
        let result = type_of(&method["result"]["schema"]);
        let result = if result == "Done" { "`{}`".to_owned() } else { result };
        let mut ends = vec![format!("Result: {result}")];
        if let Some(right) = method["x-right"].as_str() {
            ends.push(format!("Right: `{right}`"));
        }
        let errors: Vec<String> = method["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|error| format!("`{}`", text(&error["$ref"]).rsplit('/').next().unwrap()))
            .collect();
        if !errors.is_empty() {
            ends.push(format!("Errors: {}", errors.join(", ")));
        }
        writeln!(page, "{}\n", ends.join(" · ")).unwrap();
    }
    page.push_str("## Each event\n\n");
    for event in events {
        writeln!(page, "### `{}`\n", text(&event["name"])).unwrap();
        about(&mut page, event);
        params(&mut page, event);
        if event["x-subscribe"] == true {
            let right = event["x-right"].as_str();
            let right = right.map(|right| format!(" · Right: `{right}`")).unwrap_or_default();
            writeln!(page, "Subscribed to with `events.subscribe`{right}\n").unwrap();
        }
    }
    page.push_str("## Each request to plugins\n\n");
    for call in of_plugins {
        writeln!(page, "### `{}`\n", text(&call["name"])).unwrap();
        about(&mut page, call);
        params(&mut page, call);
        writeln!(page, "Result: {}\n", type_of(&call["result"]["schema"])).unwrap();
    }
    page.trim_end().to_owned() + "\n"
}

#[test]
fn the_reference_is_up_to_date() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let document = document();
    let files = [
        ("schema/openrpc.json", serde_json::to_string_pretty(&document).unwrap() + "\n"),
        ("../../docs/develop/protocol-reference.md", page(&document)),
    ];
    let write = std::env::var_os("FLOON_WRITE_SCHEMA").is_some();
    for (name, now) in files {
        let path = root.join(name);
        if write {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &now).unwrap();
        }
        let kept = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(kept == now, "{name} is out of date: run `mise run protocol-schema`");
    }
}

#[test]
fn every_method_and_event_is_described() {
    let document = openrpc();
    let described = |of: &str| -> Vec<String> {
        let all = document[of].as_array().unwrap();
        for one in all {
            assert!(one["summary"].is_string(), "{} says nothing of itself", one["name"]);
        }
        all.iter().map(|one| text(&one["name"]).to_owned()).collect()
    };
    let methods = described("methods");
    // `initialize`, and each named in the table; none in the code alone.
    let samples = Samples {
        defs: document["components"]["schemas"].as_object().unwrap().clone(),
        ids: BTreeMap::new(),
    };
    let command = json!({ "$ref": "#/components/schemas/Command" });
    let coded = samples.forms(&command);
    assert_eq!(methods.len(), Method::ALL.len() + 1);
    assert_eq!(coded.len(), Method::ALL.len());
    described("x-plugin-calls");
    let events = described("x-events");
    assert!(Topic::ALL.iter().all(|topic| events.iter().any(|event| event == topic.name())));
}
