//! Values of the protocol's types, made as its JSON schemas describe them.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

/// Makes values as the schema describes them.
pub struct Samples {
    pub defs: Map<String, Value>,
    /// What stands for the ids of this kind.
    pub ids: BTreeMap<&'static str, Value>,
}

impl Samples {
    pub fn resolve<'a>(&'a self, schema: &'a Value) -> &'a Value {
        match schema["$ref"].as_str() {
            Some(name) => &self.defs[name.trim_start_matches("#/$defs/")],
            None => schema,
        }
    }

    /// The forms `schema` comes in.
    pub fn forms<'a>(&'a self, schema: &'a Value) -> Vec<&'a Value> {
        let schema = self.resolve(schema);
        match schema.get("oneOf").or_else(|| schema.get("anyOf")).and_then(Value::as_array) {
            Some(forms) => forms.iter().flat_map(|form| self.forms(form)).collect(),
            None => vec![schema],
        }
    }

    /// One value of `schema`.
    pub fn one(&self, schema: &Value) -> Value {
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

    pub fn object(&self, schema: &Value) -> Value {
        let required = schema["required"].as_array().cloned().unwrap_or_default();
        let mut made = Map::new();
        for name in required.iter().filter_map(Value::as_str) {
            made.insert(name.to_owned(), self.one(&schema["properties"][name]));
        }
        Value::Object(made)
    }
}

pub fn parse<T: serde::de::DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|err| panic!("{err}: {value}"))
}

/// What tells a form from the others.
pub fn tag(form: &Value) -> &str {
    let mut parts = form["properties"].as_object().into_iter().flatten();
    let named = parts.clone().find_map(|(_, part)| part["const"].as_str());
    named.or_else(|| parts.next().map(|(name, _)| name.as_str())).unwrap_or_default()
}
