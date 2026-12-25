//! Values of the protocol's types, made as its JSON schemas describe them.
#![allow(dead_code, reason = "each test uses some of it")]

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
            Some(name) => &self.defs[named(name)],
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
        if let Some(id) = schema["$ref"].as_str().and_then(|name| self.ids.get(named(name))) {
            return id.clone();
        }
        let id = schema["$ref"].as_str().is_some_and(|name| name.ends_with("Id"));
        let schema = self.forms(schema)[0];
        if id && schema["type"] == "string" {
            return json!("01MAQ3SHTDK9TKBQMNVRVW5CSD");
        }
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

    /// A call of `method`, as the `OpenRPC` document has it, with the
    /// parameters it needs.
    pub fn call(&self, method: &Value) -> Value {
        let mut params = Map::new();
        for param in method["params"].as_array().into_iter().flatten() {
            if param["required"] == true {
                params.insert(param["name"].as_str().unwrap().into(), self.one(&param["schema"]));
            }
        }
        let mut call = json!({ "method": method["name"] });
        // With none at all it is called without.
        if method["params"].as_array().is_some_and(|params| !params.is_empty()) {
            call["params"] = params.into();
        }
        call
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

/// The type a reference names.
fn named(reference: &str) -> &str {
    reference.rsplit('/').next().unwrap_or(reference)
}
