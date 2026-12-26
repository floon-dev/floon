//! Every message either side may send survives its JSON, in every form the
//! schemas allow: an interface in another process misses nothing one in
//! floon's own is told.

use protocol::{
    Command, ErrorCode, Failure, RequestId,
    reference::openrpc,
    wire::{Calls, ClientMessage, Id, Notification, ServerMessage, Told},
};
use serde_json::{Map, Value, json};

/// An id, also as the key of a map.
const ID: &str = "01MAQ3SHTDK9TKBQMNVRVW5CSD";

struct Schema(Value);

impl Schema {
    /// Values of `schema`: each form it and what it is made of come in at
    /// least once, optional fields given. None where it only repeats what
    /// it is `within`.
    fn values(&self, schema: &Value, within: &[&str]) -> Vec<Value> {
        let mut found = match schema["$ref"].as_str().map(|name| name.rsplit('/').next().unwrap()) {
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

/// Every call of `method`, or telling of an event, as the document has it.
fn calls(schema: &Schema, method: &Value) -> Vec<Value> {
    let (mut fields, mut required) = (Map::new(), Vec::new());
    for param in method["params"].as_array().unwrap() {
        fields.insert(param["name"].as_str().unwrap().into(), param["schema"].clone());
        required.extend((param["required"] == true).then(|| param["name"].clone()));
    }
    if fields.is_empty() {
        return vec![json!({ "method": method["name"] })];
    }
    let params = json!({ "type": "object", "properties": fields, "required": required });
    let call = |params| json!({ "method": method["name"], "params": params });
    schema.values(&params, &[]).into_iter().map(call).collect()
}

fn schema(document: &Value) -> Schema {
    Schema(document["components"]["schemas"].clone())
}

fn read<T: serde::de::DeserializeOwned>(json: &Value) -> T {
    serde_json::from_value(json.clone()).unwrap_or_else(|err| panic!("{err}: {json}"))
}

/// `told`, written and read again by the client that made `asked`.
fn told(calls: &mut Calls, told: &ServerMessage) -> Told {
    let line = serde_json::to_string(told).unwrap_or_else(|err| panic!("{err}: {told:?}"));
    assert!(!line.contains('\n'));
    let again = calls.read(&line).unwrap_or_else(|err| panic!("{err}: {line}"));
    again.unwrap_or_else(|| panic!("not heard: {line}"))
}

#[test]
fn what_interfaces_ask_survives_its_json() {
    let document = openrpc();
    let schema = schema(&document);
    let mut asked = 0;
    for method in &document["methods"].as_array().unwrap()[1..] {
        for call in calls(&schema, method) {
            let command: Command = read(&call);
            let request = ClientMessage::Request { id: Some(Id::Number(1)), command };
            let line = serde_json::to_vec(&request).unwrap();
            assert_eq!(ClientMessage::read(&line), Ok(request), "{call}");
            asked += 1;
        }
    }
    assert!(asked > 400, "{asked} requests");
}

#[test]
fn what_floon_tells_survives_its_json() {
    let document = openrpc();
    let schema = schema(&document);
    let mut heard = 0;
    for event in document["x-events"].as_array().unwrap() {
        for json in calls(&schema, event) {
            let event: Notification = read(&json);
            let again = told(&mut Calls::default(), &ServerMessage::Notification(event.clone()));
            assert_eq!(again, Told::Notification(event), "{json}");
            heard += 1;
        }
    }
    assert!(heard > 200, "{heard} events");
}

/// Every result a method has, and every error, is read as the answer it
/// was, by a client that knows what it asked.
#[test]
fn what_floon_answers_survives_its_json() {
    let document = openrpc();
    let schema = schema(&document);
    let request = RequestId(1);
    let mut answers = 0;
    for method in &document["methods"].as_array().unwrap()[1..] {
        let command: Command = read(&calls(&schema, method)[0]);
        let ask = || {
            let mut calls = Calls::default();
            calls.write(Some(request), &command).unwrap();
            calls
        };
        let mut check = |line: String| {
            let first = ask().read(&line).unwrap_or_else(|err| panic!("{err}: {line}")).unwrap();
            let Told::Answer { answer, .. } = first.clone() else { panic!("{first:?}") };
            let again = told(&mut ask(), &ServerMessage::Answer { id: Id::Number(1), answer });
            assert_eq!(again, first, "{line}");
            answers += 1;
        };
        for result in schema.values(&method["result"]["schema"], &[]) {
            check(json!({ "jsonrpc": "2.0", "id": 1, "result": result }).to_string());
        }
        for error in method["errors"].as_array().unwrap() {
            let kind = error["$ref"].as_str().unwrap().rsplit('/').next().unwrap();
            let code: ErrorCode = read(&json!(kind));
            let data = &document["components"]["errors"][kind]["x-data"];
            let details = if data.is_null() { vec![json!({})] } else { schema.values(data, &[]) };
            for detail in details {
                let failure = Failure::new(code, "why").with(&detail);
                let failed = ServerMessage::Failed { id: Some(Id::Number(1)), failure };
                check(serde_json::to_string(&failed).unwrap());
            }
        }
    }
    assert!(answers > 300, "{answers} answers");
}
