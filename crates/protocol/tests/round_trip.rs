//! Every message either side may send survives its JSON, in every form the
//! schemas allow: an interface in another process misses nothing one in
//! floon's own is told.

use protocol::wire::{ClientMessage, ServerMessage};
use serde_json::{Map, Value, json};

/// An id, also as the key of a map.
const ID: &str = "01MAQ3SHTDK9TKBQMNVRVW5CSD";

struct Schema(Value);

impl Schema {
    /// Values of `schema`: each form it and what it is made of come in at
    /// least once, optional fields given. None where it only repeats what
    /// it is `within`.
    fn values(&self, schema: &Value, within: &[&str]) -> Vec<Value> {
        let mut found = match schema["$ref"].as_str().map(|name| &name["#/$defs/".len()..]) {
            Some(name) if within.contains(&name) => return Vec::new(),
            Some(name) if name.ends_with("Id") && self.0[name]["type"] == "string" => {
                vec![json!(ID)]
            }
            Some(name) => self.values(&self.0[name], &[within, &[name]].concat()),
            None => vec![Value::Null],
        };
        if let Some(forms) = schema.get("oneOf").or(schema.get("anyOf")).and_then(Value::as_array) {
            found = forms.iter().flat_map(|form| self.values(form, within)).collect();
        }
        if let Some(value) = schema.get("const") {
            return vec![value.clone()];
        }
        if let Some(values) = schema["enum"].as_array() {
            return values.clone();
        }
        let kinds = match &schema["type"] {
            Value::Array(kinds) => kinds.clone(),
            Value::Null => return found,
            kind => vec![kind.clone()],
        };
        let of_kinds = kinds.iter().flat_map(|kind| match kind.as_str().unwrap() {
            "object" => found.iter().flat_map(|base| self.objects(schema, base, within)).collect(),
            "array" => self.arrays(schema, within),
            "integer" => vec![json!(1)],
            "number" => vec![json!(0.1)],
            "boolean" => vec![json!(true), json!(false)],
            "string" => vec![json!("ä \"x\"\n")],
            "null" => vec![Value::Null],
            other => panic!("no sample of {other}: {schema}"),
        });
        of_kinds.collect()
    }

    /// `base` with the fields of `schema`: for every value of a field an
    /// object, the other fields as in the first.
    fn objects(&self, schema: &Value, base: &Value, within: &[&str]) -> Vec<Value> {
        let mut first = base.as_object().cloned().unwrap_or_default();
        let mut others: Vec<(String, Value)> = Vec::new();
        for (name, field) in schema["properties"].as_object().into_iter().flatten() {
            // Checked as they are read, which the schema does not say.
            let values = match name.as_str() {
                "address" if field["type"] != "object" => vec![json!("app.test")],
                "also" => vec![json!(["api.test"])],
                "char" => vec![json!("ä")],
                "origin" => vec![json!("http://localhost:5173")],
                _ => self.values(field, within),
            };
            let mut values = values.into_iter();
            let Some(value) = values.next() else {
                let required = schema["required"].as_array().into_iter().flatten();
                if required.into_iter().any(|required| required == name) {
                    return Vec::new();
                }
                continue;
            };
            first.insert(name.clone(), value);
            others.extend(values.map(|value| (name.clone(), value)));
        }
        if schema["additionalProperties"].is_object() {
            let values = self.values(&schema["additionalProperties"], within);
            others.extend(values.into_iter().map(|value| (ID.to_owned(), value)));
        }
        let with = |(name, value): (String, Value)| {
            let mut object: Map<String, Value> = first.clone();
            object.insert(name, value);
            Value::Object(object)
        };
        let varied: Vec<Value> = others.into_iter().map(with).collect();
        std::iter::once(Value::Object(first)).chain(varied).collect()
    }

    fn arrays(&self, schema: &Value, within: &[&str]) -> Vec<Value> {
        match schema["prefixItems"].as_array() {
            Some(items) => {
                let first = |item| self.values(item, within).into_iter().next();
                items.iter().map(first).collect::<Option<Value>>().into_iter().collect()
            }
            None => vec![json!([]), Value::Array(self.values(&schema["items"], within))],
        }
    }
}

fn round_trip<T>(schema: &str)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let mut schema: Value = serde_json::from_str(schema).unwrap();
    let defs = Schema(schema["$defs"].take());
    let messages = defs.values(&schema, &[]);
    assert!(messages.len() > 100, "{} messages", messages.len());
    for json in messages {
        let message: T =
            serde_json::from_value(json.clone()).unwrap_or_else(|err| panic!("{err}: {json}"));
        let line =
            serde_json::to_string(&message).unwrap_or_else(|err| panic!("{err}: {message:?}"));
        assert!(!line.contains('\n'));
        let again: T = serde_json::from_str(&line).unwrap_or_else(|err| panic!("{err}: {line}"));
        assert_eq!(again, message, "{line}");
    }
}

#[test]
fn what_interfaces_send_survives_its_json() {
    round_trip::<ClientMessage>(include_str!("../schema/client-message.json"));
}

#[test]
fn what_floon_tells_survives_its_json() {
    round_trip::<ServerMessage>(include_str!("../schema/server-message.json"));
}
