//! The protocol's description, made of the code: an
//! [OpenRPC](https://spec.open-rpc.org) document, which clients generate
//! their types from. Checked in as `schema/openrpc.json` and published
//! with every release.

use schemars::{Schema, SchemaGenerator, generate::SchemaSettings};
use serde_json::{Map, Value, json};

use crate::{
    Command, ErrorCode, Method, PluginCall, PluginRan, Topic,
    results::{ChangeFailedData, GitRefusedData, NotAllowedData, UnknownHostData},
    wire::{
        INITIALIZE, Initialize, Initialized, Notification, PROTOCOL_REVISION, PROTOCOL_VERSION,
        UnsupportedProtocolData,
    },
};

/// Where the document keeps the types it names.
const TYPES: &str = "#/components/schemas/";

/// What can go wrong with every method.
pub const ALWAYS: &[ErrorCode] = &[
    ErrorCode::ParseError,
    ErrorCode::InvalidRequest,
    ErrorCode::MethodNotFound,
    ErrorCode::InvalidParams,
    ErrorCode::Internal,
    ErrorCode::NotInitialized,
    ErrorCode::NotAllowed,
];

/// The `OpenRPC` document.
#[must_use]
pub fn openrpc() -> Value {
    let settings = SchemaSettings::draft2020_12().with(|settings| {
        settings.definitions_path = TYPES.trim_start_matches('#').into();
        settings.meta_schema = None;
    });
    let mut generator = settings.into_generator();
    let calls = generator.subschema_for::<Command>();
    let told = generator.subschema_for::<Notification>();
    let calls = forms(calls.as_value(), &generator);
    let told = forms(told.as_value(), &generator);

    let who = generator.subschema_for::<Initialize>();
    let mut methods = vec![json!({
        "name": INITIALIZE,
        "summary": "Says who connects: the first request, and only the first.",
        "paramStructure": "by-name",
        "params": params(who.as_value(), &generator),
        "result": { "name": "result", "schema": generator.subschema_for::<Initialized>() },
        "errors": errors(&[ErrorCode::UnsupportedProtocol, ErrorCode::WindowOpen]),
    })];
    for method in Method::ALL {
        let form = calls.iter().find(|form| named(form) == Some(method.name));
        let Some(form) = form else { continue };
        let result: Schema = (method.result)(&mut generator);
        let mut told = json!({
            "name": method.name,
            "paramStructure": "by-name",
            "params": params(&form["properties"]["params"], &generator),
            "result": { "name": "result", "schema": result },
            "errors": errors(method.errors),
        });
        describe(&mut told, form);
        methods.push(told);
    }
    // By what they are about, as first met.
    let about = |method: &Value| {
        let name = method["name"].as_str().unwrap_or_default();
        name.split('.').next().unwrap_or_default().to_owned()
    };
    let mut order: Vec<String> = Vec::new();
    for method in &methods {
        let about = about(method);
        if !order.contains(&about) {
            order.push(about);
        }
    }
    methods.sort_by_key(|method| order.iter().position(|known| *known == about(method)));
    let events: Vec<Value> = told
        .iter()
        .filter_map(|form| {
            let name = named(form)?;
            let mut event = json!({
                "name": name,
                "params": params(&form["properties"]["params"], &generator),
            });
            // Told to those subscribed; else to those that watch something.
            if let Some(topic) = Topic::ALL.iter().find(|topic| topic.name() == name) {
                event["x-subscribe"] = true.into();
                event["x-right"] = json!(topic.right());
            }
            describe(&mut event, form);
            Some(event)
        })
        .collect();
    let of_plugins = plugin_calls(&mut generator);
    // Named by the errors.
    let _ = generator.subschema_for::<GitRefusedData>();
    let _ = generator.subschema_for::<UnknownHostData>();
    let _ = generator.subschema_for::<ChangeFailedData>();
    let _ = generator.subschema_for::<UnsupportedProtocolData>();
    let _ = generator.subschema_for::<NotAllowedData>();
    let codes: Map<String, Value> =
        ErrorCode::ALL.iter().map(|code| (kind(*code), error(*code))).collect();
    let mut types = generator.take_definitions(true);
    // Only made of the methods and events above.
    for made in ["Notification", "Event", "Initialize", "PluginCall"] {
        types.remove(made);
    }
    let mut document = json!({
        "openrpc": "1.3.2",
        "info": {
            "title": "floon",
            "version": format!("{PROTOCOL_VERSION}.{PROTOCOL_REVISION}.0"),
            "description": "What clients ask of floon, and what floon tells them: JSON-RPC 2.0, one message per line.",
            "license": { "name": env!("CARGO_PKG_LICENSE") },
        },
        "methods": methods,
        "x-events": events,
        "x-plugin-calls": of_plugins,
        "x-errors": ALWAYS.iter().map(|code| kind(*code)).collect::<Vec<_>>(),
        "components": { "schemas": types, "errors": codes },
    });
    unlink(&mut document);
    document
}

/// What floon asks of plugins.
fn plugin_calls(generator: &mut SchemaGenerator) -> Vec<Value> {
    let calls = generator.subschema_for::<PluginCall>();
    let ran = generator.subschema_for::<PluginRan>();
    let call = |form: &Value| {
        let mut call = json!({
            "name": named(form),
            "params": params(&form["properties"]["params"], generator),
            "result": { "name": "result", "schema": ran },
        });
        describe(&mut call, form);
        call
    };
    forms(calls.as_value(), generator).iter().map(call).collect()
}

/// The name an error's `data.kind` has.
#[must_use]
pub fn kind(code: ErrorCode) -> String {
    serde_json::to_value(code)
        .ok()
        .and_then(|kind| kind.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn error(code: ErrorCode) -> Value {
    let data = match code {
        ErrorCode::GitRefused => Some("GitRefusedData"),
        ErrorCode::UnknownHost => Some("UnknownHostData"),
        ErrorCode::ChangeFailed => Some("ChangeFailedData"),
        ErrorCode::UnsupportedProtocol => Some("UnsupportedProtocolData"),
        ErrorCode::NotAllowed => Some("NotAllowedData"),
        _ => None,
    };
    let mut told =
        json!({ "code": code.number(), "message": code.about(), "data": { "kind": kind(code) } });
    if let Some(data) = data {
        told["x-data"] = json!({ "$ref": format!("{TYPES}{data}") });
    }
    told
}

fn errors(codes: &[ErrorCode]) -> Vec<Value> {
    let named =
        |code: &ErrorCode| json!({ "$ref": format!("#/components/errors/{}", kind(*code)) });
    codes.iter().map(named).collect()
}

/// `schema`, or what it names.
fn resolved<'a>(schema: &'a Value, generator: &'a SchemaGenerator) -> &'a Value {
    let name = schema["$ref"].as_str().and_then(|name| name.strip_prefix(TYPES));
    name.and_then(|name| generator.definitions().get(name)).unwrap_or(schema)
}

/// The forms `schema` comes in, those within its forms too.
fn forms(schema: &Value, generator: &SchemaGenerator) -> Vec<Value> {
    let schema = resolved(schema, generator);
    let several = ["oneOf", "anyOf"].iter().find_map(|key| schema[*key].as_array());
    match several {
        Some(several) => several.iter().flat_map(|form| forms(form, generator)).collect(),
        None => vec![schema.clone()],
    }
}

/// The method a form is of.
fn named(form: &Value) -> Option<&str> {
    form["properties"]["method"]["const"].as_str()
}

/// The parameters `schema`, an object, has, as `OpenRPC` lists them.
fn params(schema: &Value, generator: &SchemaGenerator) -> Vec<Value> {
    let schema = resolved(schema, generator);
    let required: Vec<&str> =
        schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let mut listed = Vec::new();
    for (name, schema) in schema["properties"].as_object().into_iter().flatten() {
        let mut schema = schema.clone();
        let description = schema.as_object_mut().and_then(|schema| schema.remove("description"));
        let mut param = json!({
            "name": name,
            "required": required.contains(&name.as_str()),
            "schema": schema,
        });
        if let Some(description) = description {
            param["description"] = description;
        }
        listed.push(param);
    }
    // Those needed first, as OpenRPC wants them.
    listed.sort_by_key(|param| param["required"] == false);
    listed
}

/// Writes the links to code in every description as plain names.
fn unlink(schema: &mut Value) {
    match schema {
        Value::String(text) if text.contains("[`") => *text = without_links(text),
        Value::Array(items) => items.iter_mut().for_each(unlink),
        Value::Object(fields) => fields.values_mut().for_each(unlink),
        _ => {}
    }
}

/// ``[`Question::id`](crate::Question)`` as `` `Question.id` ``.
fn without_links(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, link)) = rest.split_once("[`") {
        plain.push_str(before);
        let Some((name, after)) = link.split_once("`]") else {
            plain.push_str("[`");
            rest = link;
            continue;
        };
        plain.push('`');
        plain.push_str(&name.replace("crate::", "").replace("::", "."));
        plain.push('`');
        rest = match after.strip_prefix('(').and_then(|target| target.split_once(')')) {
            Some((_, after)) => after,
            None => after,
        };
    }
    plain + rest
}

/// Says of `told` what `form` says of itself: its first sentence, and all.
fn describe(told: &mut Value, form: &Value) {
    let Some(text) = form["description"].as_str() else { return };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // Up to the first full stop before a new sentence: not that of "e.g.".
    let ends = text.match_indices(". ").map(|(at, _)| at);
    let mut ends = ends.filter(|at| text[at + 2..].starts_with(|c: char| !c.is_lowercase()));
    let first = ends.next().map_or(text.as_str(), |end| &text[..=end]);
    told["summary"] = first.into();
    if first != text {
        told["description"] = text.clone().into();
    }
}
