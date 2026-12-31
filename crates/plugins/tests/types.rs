//! The types plugins are written against, `sdk/floon/protocol.ts`, made from
//! the protocol's description. After a change of the protocol:
//!
//!   `FLOON_WRITE_SCHEMA=1 cargo test -p plugins --test types`

use std::{fmt::Write as _, path::Path};

use serde_json::{Map, Value};

#[test]
fn the_types_are_the_protocols() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let schema = std::fs::read(here.join("../protocol/schema/openrpc.json")).unwrap();
    let types = types(&serde_json::from_slice(&schema).unwrap());
    let path = here.join("sdk/floon/protocol.ts");
    if std::env::var_os("FLOON_WRITE_SCHEMA").is_some() {
        std::fs::write(&path, &types).unwrap();
    }
    let there = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(there == types, "out of date: run it with FLOON_WRITE_SCHEMA=1");
}

fn types(document: &Value) -> String {
    let mut out = String::from(
        "// Made from crates/protocol/schema/openrpc.json by tests/types.rs: do not edit.\n\n",
    );
    let version = document["info"]["version"].as_str().unwrap();
    let version = version.split('.').next().unwrap();
    let _ = writeln!(out, "/** The version of floon's protocol. */");
    let _ = writeln!(out, "export const PROTOCOL_VERSION = {version};\n");

    out.push_str("/** What floon does when asked, by method. */\nexport interface Methods {\n");
    for method in document["methods"].as_array().unwrap() {
        comment(&mut out, method, 1);
        let name = method["name"].as_str().unwrap();
        let params = params(method, 1);
        let result = of(&method["result"]["schema"], 1);
        let _ = writeln!(out, "  \"{name}\": {{ params: {params}; result: {result} }};");
    }
    out.push_str("}\n\n/** What floon tells, by event. */\nexport interface Events {\n");
    for event in document["x-events"].as_array().unwrap() {
        comment(&mut out, event, 1);
        let name = event["name"].as_str().unwrap();
        let _ = writeln!(out, "  \"{name}\": {};", params(event, 1));
    }
    out.push_str("}\n\n/** What floon asks of a plugin, by method. */\nexport interface Calls {\n");
    for call in document["x-plugin-calls"].as_array().unwrap() {
        comment(&mut out, call, 1);
        let name = call["name"].as_str().unwrap();
        let params = params(call, 1);
        let result = of(&call["result"]["schema"], 1);
        let _ = writeln!(out, "  \"{name}\": {{ params: {params}; result: {result} }};");
    }
    out.push_str("}\n\n/** The events a plugin subscribes to; the others come by themselves. */\n");
    let topics = document["x-events"].as_array().unwrap().iter();
    let topics = topics.filter(|event| event["x-subscribe"] == true);
    let topics: Vec<_> = topics.map(|event| format!("  {},\n", event["name"])).collect();
    let _ = writeln!(out, "export const TOPICS: readonly Topic[] = [\n{}];", topics.concat());
    for (name, schema) in document["components"]["schemas"].as_object().unwrap() {
        out.push('\n');
        comment(&mut out, schema, 0);
        let _ = writeln!(out, "export type {name} = {};", of(schema, 0));
    }
    out
}

fn comment(out: &mut String, of: &Value, depth: usize) {
    let Some(text) = of["description"].as_str().or_else(|| of["summary"].as_str()) else { return };
    let pad = "  ".repeat(depth);
    let mut text = text.replace("*/", "* /");
    if let Some(right) = of["x-right"].as_str() {
        let _ = write!(text, "\nNeeds the right `{right}`.");
    }
    let errors = of["errors"].as_array().into_iter().flatten();
    let errors = errors.filter_map(|error| error["$ref"].as_str()?.rsplit('/').next());
    let errors: Vec<_> = errors.map(|error| format!("`{error}`")).collect();
    if !errors.is_empty() {
        let _ = write!(text, "\nFails with {}.", errors.join(", "));
    }
    if text.contains('\n') {
        let _ = writeln!(out, "{pad}/**");
        for line in text.lines() {
            let _ = writeln!(out, "{}", format!("{pad} * {line}").trim_end());
        }
        let _ = writeln!(out, "{pad} */");
    } else {
        let _ = writeln!(out, "{pad}/** {text} */");
    }
}

/// The parameters of a method or an event, which come by name.
fn params(of: &Value, depth: usize) -> String {
    let mut fields = Map::new();
    let mut required = Vec::new();
    for param in of["params"].as_array().into_iter().flatten() {
        let mut schema = param["schema"].clone();
        if let Some(text) = param.get("description") {
            schema["description"] = text.clone();
        }
        let name = param["name"].as_str().unwrap();
        fields.insert(name.to_owned(), schema);
        if param["required"] == true {
            required.push(Value::from(name));
        }
    }
    object(&fields, &required, depth)
}

/// The type `schema` describes.
fn of(schema: &Value, depth: usize) -> String {
    if let Some(name) = schema["$ref"].as_str() {
        let name = name.rsplit('/').next().unwrap();
        // What it has beside that, such as the tag of a variant.
        return match schema["properties"].as_object() {
            Some(_) => format!("{} & {name}", typed("object", schema, depth)),
            None => name.to_owned(),
        };
    }
    if let Some(value) = schema.get("const") {
        return value.to_string();
    }
    let any = |forms: &[Value]| {
        let forms: Vec<_> = forms.iter().map(|form| of(form, depth)).collect();
        forms.join(" | ")
    };
    if let Some(values) = schema["enum"].as_array() {
        let values: Vec<_> = values.iter().map(Value::to_string).collect();
        return values.join(" | ");
    }
    if let Some(forms) = schema["oneOf"].as_array().or_else(|| schema["anyOf"].as_array()) {
        let forms = any(forms);
        // What all forms have, beside them.
        return match schema["properties"].as_object() {
            Some(_) => format!("{} & ({forms})", typed("object", schema, depth)),
            None => forms,
        };
    }
    match &schema["type"] {
        Value::String(kind) => typed(kind, schema, depth),
        Value::Array(kinds) => {
            let kinds = kinds.iter().filter_map(Value::as_str);
            kinds.map(|kind| typed(kind, schema, depth)).collect::<Vec<_>>().join(" | ")
        }
        _ => "unknown".to_owned(),
    }
}

fn typed(kind: &str, schema: &Value, depth: usize) -> String {
    match kind {
        "null" | "string" | "boolean" => kind.to_owned(),
        "integer" | "number" => "number".to_owned(),
        "array" => match schema["prefixItems"].as_array() {
            Some(items) => {
                let items: Vec<_> = items.iter().map(|item| of(item, depth)).collect();
                format!("[{}]", items.join(", "))
            }
            None => format!("Array<{}>", of(&schema["items"], depth)),
        },
        "object" => {
            let values = schema.get("additionalProperties").filter(|values| values.is_object());
            let fields = schema["properties"].as_object();
            let required = schema["required"].as_array().map(Vec::as_slice).unwrap_or_default();
            let values = values.map(|values| format!("Record<string, {}>", of(values, depth)));
            match (fields, values) {
                (Some(fields), Some(values)) => {
                    format!("{} & {values}", object(fields, required, depth))
                }
                (Some(fields), None) => object(fields, required, depth),
                (None, values) => values.unwrap_or_else(|| "Record<string, unknown>".to_owned()),
            }
        }
        other => panic!("no type for {other}: {schema}"),
    }
}

fn object(fields: &Map<String, Value>, required: &[Value], depth: usize) -> String {
    if fields.is_empty() {
        return "{}".to_owned();
    }
    let mut out = String::from("{\n");
    for (name, schema) in fields {
        comment(&mut out, schema, depth + 1);
        let optional = if required.iter().any(|field| field == name) { "" } else { "?" };
        let pad = "  ".repeat(depth + 1);
        let _ = writeln!(out, "{pad}{name}{optional}: {};", of(schema, depth + 1));
    }
    let _ = write!(out, "{}}}", "  ".repeat(depth));
    out
}
