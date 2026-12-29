// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads REST replies into native records, by the fields of the schema.

use bigip_object::{Field, Form, Input, Kind, KindSchema, Schema, is_verbatim, unescape};
use serde_json::{Map, Value};

/// These keys describe the reply, and not the object.
const ENVELOPE: [&str; 7] = [
    "kind",
    "selfLink",
    "generation",
    "name",
    "partition",
    "subPath",
    "fullPath",
];

/// REST returns this address for a node or member that has a host name.
const NO_ADDRESS: &str = "any6";

/// A reply that does not describe an object.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ReplyError {
    /// The reply for this kind is not a JSON object.
    #[error("{0} is not a JSON object")]
    NotAnObject(Kind),
    /// The reply for this kind has no `fullPath` and no `name`.
    #[error("{0} has no name")]
    NoName(Kind),
}

/// Reads one object of a kind.
///
/// Request the reply with `expandSubcollections=true`, because the members of a
/// pool are in a subcollection. Without it, the pool has no members.
///
/// # Errors
/// Returns the fault if the value is not an object with a name.
pub fn read_object(kind: &Kind, item: &Value, schema: &Schema) -> Result<Input, ReplyError> {
    let fields = item
        .as_object()
        .ok_or_else(|| ReplyError::NotAnObject(kind.clone()))?;
    let name = ["fullPath", "name"].iter().find_map(|key| fields.get(*key));
    let name = name
        .and_then(Value::as_str)
        .ok_or_else(|| ReplyError::NoName(kind.clone()))?;
    let mut input = Input::new(kind.clone(), name);
    if let Some(owner) = fields.get("appService").and_then(Value::as_str) {
        input
            .words
            .insert(bigip_planner::iapps::OWNER.into(), owner.into());
    }
    read_fields(&mut input, fields, schema, &ENVELOPE)?;
    Ok(input)
}

/// Reads the fields of an object, of a part or of a nested block. The keys in
/// `envelope` do not count as fields that the catalogue does not describe.
fn read_fields(
    input: &mut Input,
    fields: &Map<String, Value>,
    schema: &Schema,
    envelope: &[&str],
) -> Result<(), ReplyError> {
    let kind = input.kind.clone();
    let empty = KindSchema::new(kind.as_str());
    let known = schema.get(&kind).unwrap_or(&empty);
    let mut used = vec![];
    if let Some(key) = &known.code {
        used.push(key.to_string());
        let code = fields
            .get(&**key)
            .and_then(Value::as_str)
            .unwrap_or_default();
        // Only iRules have an analyser. The view searches other code.
        let module = kind.as_str().split(' ').next().unwrap_or("ltm");
        input.code_names = matches!(module, "ltm" | "gtm")
            .then(|| bigip_conf_tree::objects::code_names(module, code));
        input.code = Some(code.into());
    }
    for field in &known.fields {
        if let Form::Block(inner) | Form::Blocks(inner) = &field.form {
            // The JSON stays too, for a value in another form and for a delete.
            let many = matches!(field.form, Form::Blocks(_));
            if let Some(value) = fields.get(&*field.rest)
                && let Some(blocks) = read_blocks(inner, value, schema, many)?
            {
                input.blocks.insert((*field.name).into(), blocks);
            } else if many && let Some(entries) = raw_entries(inner, field, fields, schema) {
                input.blocks.insert((*field.name).into(), entries);
            }
            continue;
        }
        used.extend([field.rest.to_string(), format!("{}Reference", field.rest)]);
        if let Some((_, opposite)) = &field.opposite {
            used.push(opposite.to_string());
        }
        read_field(input, field, fields, schema)?;
    }
    // A field that the catalogue does not describe keeps its text under its
    // native name, and the view searches it for names.
    for (key, value) in fields {
        if !envelope.contains(&key.as_str()) && !used.contains(key) {
            let mut texts = vec![];
            // A profile without a value here shows the list of its parent.
            if kind.path().starts_with("ltm/profile/") && *value == Value::Array(vec![]) {
                texts.push("[]".into());
            } else if has_keys(value) || is_filled_list(value) {
                // The keys give the values their meaning, such as those of the
                // `fqdn` of a node. A list of words is not one text with lines.
                texts.push(plain_reply(value).to_string().into());
                keep_escaped(value, &mut input.unread);
            } else {
                keep_text(value, &mut texts);
            }
            if !texts.is_empty() {
                input.lists.insert(key.as_str().into(), texts);
            }
        }
    }
    Ok(())
}

/// Reads the entries that REST gives with a key for each one, such as
/// `"apiRawValues": {"userDefined NAME": "value"}` of an external monitor.
fn raw_entries(
    kind: &Kind,
    field: &Field,
    fields: &Map<String, Value>,
    schema: &Schema,
) -> Option<Vec<Input>> {
    let known = schema.get(kind)?;
    let key = known.key.as_deref()?;
    let mut others = known.fields.iter().filter(|field| *field.name != *key);
    let (Some(other), None) = (others.next(), others.next()) else {
        return None;
    };
    let mut entries = vec![];
    for (raw, value) in fields.get("apiRawValues")?.as_object()? {
        let name = raw.strip_prefix(&*field.rest);
        let Some(name) = name.and_then(|name| name.strip_prefix(' ')) else {
            continue;
        };
        let mut entry = Input::new(kind.clone(), name);
        entry.words.insert(key.into(), name.into());
        entry.words.insert((*other.name).into(), word(value)?);
        entries.push(entry);
    }
    (!entries.is_empty()).then_some(entries)
}

/// Reads the nested blocks in a value. `None` if the value does not have the
/// form of the catalogue, so only its JSON stays.
fn read_blocks(
    kind: &Kind,
    value: &Value,
    schema: &Schema,
    many: bool,
) -> Result<Option<Vec<Input>>, ReplyError> {
    let Some(known) = schema.get(kind) else {
        return Ok(None);
    };
    let items = match value {
        Value::Object(_) if !many => std::slice::from_ref(value),
        Value::Array(items) if many => items,
        Value::String(text) if text == "none" => &[],
        _ => return Ok(None),
    };
    let key = known.key.as_deref().and_then(|key| known.get(key));
    let mut blocks: Vec<Input> = vec![];
    for (position, item) in items.iter().enumerate() {
        let Some(fields) = item.as_object() else {
            return Ok(None);
        };
        let name = match key {
            _ if !many => Some(String::new()),
            Some(key) if matches!(key.form, Form::Link(_)) => link_name(item),
            Some(key) => {
                let given = fields.get(&*key.rest).or_else(|| fields.get("name"));
                match given {
                    Some(Value::String(text)) => Some(unescape(text)),
                    Some(Value::Number(number)) => Some(number.to_string()),
                    _ => None,
                }
            }
            None => Some(position.to_string()),
        };
        let Some(name) = name.filter(|name| {
            blocks
                .iter()
                .all(|b| b.name.as_deref() != Some(name.as_str()))
        }) else {
            return Ok(None);
        };
        let mut block = Input::new(kind.clone(), &name);
        let envelope: &[&str] = if key.is_some() {
            &["name", "partition", "nameReference"]
        } else {
            &[]
        };
        read_fields(&mut block, fields, schema, envelope)?;
        if let Some(key) = key {
            block.words.insert((*key.name).into(), name.into());
        }
        blocks.push(block);
    }
    Ok(Some(blocks))
}

fn read_field(
    input: &mut Input,
    field: &Field,
    fields: &Map<String, Value>,
    schema: &Schema,
) -> Result<(), ReplyError> {
    let name = &*field.name;
    let value = fields.get(&*field.rest);
    let is_true = |key: &str| fields.get(key).and_then(Value::as_bool) == Some(true);
    match &field.form {
        // One word is a list with one entry. A list with a block in it is one
        // text, which stays opaque.
        Form::List(_) => {
            let words = match value {
                Some(Value::Array(items)) => items.iter().map(word).collect(),
                Some(Value::String(text)) if text == "none" => Some(vec![]),
                Some(Value::Null) | None => return Ok(()),
                Some(value) => word(value).map(|word| vec![word]),
            };
            match (words, value) {
                (Some(words), _) => {
                    input.lists.insert(name.into(), words);
                }
                (None, value) => {
                    let text = value.map_or_else(String::new, ToString::to_string);
                    input.words.insert(name.into(), text.into());
                }
            }
        }
        // A list or an object that does not fit the form keeps its JSON form,
        // also when the links to the same objects are beside it.
        // It stays opaque, so it never reads as a field without a value.
        form if value.is_some_and(|value| !fits(form, value))
            && !(matches!(form, Form::Parts(_)) && has_collection(field, fields)) =>
        {
            let text = match value {
                Some(value @ (Value::Array(_) | Value::Object(_))) => value.to_string(),
                value => serde_json::json!([value]).to_string(),
            };
            input.lists.insert(name.into(), vec![text.into()]);
        }
        Form::Parts(kind) => {
            let parts = fields.get(&format!("{}Reference", field.rest));
            if parts.is_some() {
                *input.collections.entry(name.into()).or_default() += 1;
            }
            let parts = parts.and_then(|parts| parts.get("items"));
            for part in parts.and_then(Value::as_array).into_iter().flatten() {
                input.parts.push(read_object(kind, part, schema)?);
            }
        }
        Form::Links(_) => {
            let names = value.and_then(Value::as_array).into_iter().flatten();
            let names = names.filter_map(link_name).map(Into::into);
            input.lists.insert(name.into(), names.collect());
        }
        Form::Flag if field.opposite.as_ref().is_some_and(|(_, o)| is_true(o)) => {
            input.words.insert(name.into(), "false".into());
        }
        _ => {
            let text = match value {
                Some(Value::String(text))
                    if is_verbatim(&input.kind, name)
                        || bigip_planner::variables::is_variable(&input.kind) =>
                {
                    text.clone()
                }
                Some(Value::String(text)) => unescape(text),
                Some(value @ (Value::Bool(_) | Value::Number(_))) => value.to_string(),
                _ => return Ok(()),
            };
            let text = match &field.form {
                Form::Address if text == NO_ADDRESS => return Ok(()),
                _ if name == "monitor" && text.trim() == crate::codec::NO_MONITOR => "none".into(),
                _ => text,
            };
            input.words.insert(name.into(), text.into());
        }
    }
    Ok(())
}

/// Whether the reply has the link to the collection of the parts of this field.
fn has_collection(field: &Field, fields: &Map<String, Value>) -> bool {
    let link = fields.get(&format!("{}Reference", field.rest));
    link.is_some_and(Value::is_object)
}

/// Whether the reader of a form takes this value. It takes parts only from
/// the reference to their subcollection.
fn fits(form: &Form, value: &Value) -> bool {
    match (form, value) {
        (_, Value::Null) => true,
        (Form::Links(_), Value::Array(items)) => items.iter().all(|i| link_name(i).is_some()),
        (Form::Links(_), Value::String(text)) => matches!(text.as_str(), "" | "none"),
        (Form::Links(_), _) => false,
        (_, value) => !matches!(value, Value::Array(_) | Value::Object(_)),
    }
}

/// One word of a list.
fn word(item: &Value) -> Option<Box<str>> {
    match item {
        Value::String(text) => Some(unescape(text).into()),
        Value::Number(_) | Value::Bool(_) => Some(item.to_string().into()),
        _ => None,
    }
}

fn is_filled_list(value: &Value) -> bool {
    value.as_array().is_some_and(|items| !items.is_empty())
}

/// The JSON form of a value that does not fit the form of its field.
pub(crate) fn unfit<'i>(input: &'i Input, name: &str) -> Option<&'i str> {
    match input.lists.get(name)?.as_slice() {
        [text] if text.starts_with(['[', '{']) && serde_json::from_str::<Value>(text).is_ok() => {
            Some(text)
        }
        _ => None,
    }
}

/// Moves each value that does not fit to the text that no one described. The
/// view searches that text for names, and makes no link of the value itself.
pub(crate) fn unfit_as_text(input: &mut Input, schema: &Schema) {
    let known = schema.get(&input.kind);
    let fields = known.into_iter().flat_map(|known| &known.fields);
    for field in fields.filter(|field| !matches!(field.form, Form::List(_))) {
        if unfit(input, &field.name).is_some() {
            let texts = input.lists.remove(&*field.name);
            input.unread.extend(texts.into_iter().flatten());
        }
    }
    for part in &mut input.parts {
        unfit_as_text(part, schema);
    }
}

/// The full name in one item of a list of links. REST gives a name, or an
/// object with the name, the partition and the folder below it, as for the rules
/// of a cipher group and the pools of a wide IP (LAB-113).
pub(crate) fn link_name(item: &Value) -> Option<String> {
    if let Some(name) = item.as_str() {
        return Some(name.to_owned());
    }
    if let Some(path) = item.get("fullPath").and_then(Value::as_str) {
        return Some(path.to_owned());
    }
    let name = item.get("name").and_then(Value::as_str)?;
    match item.get("partition").and_then(Value::as_str) {
        Some(partition) if !name.starts_with('/') => {
            let folder = item.get("subPath").and_then(Value::as_str);
            let folder = folder.filter(|folder| !folder.is_empty());
            let folder = folder.map(|folder| format!("{folder}/"));
            Some(format!("/{partition}/{}{name}", folder.unwrap_or_default()))
        }
        _ => Some(name.to_owned()),
    }
}

/// True for an object with a value, or a list with one in it. The address of
/// another reply, the mark of a subcollection and an empty list are no values.
fn has_keys(value: &Value) -> bool {
    let empty = |value: &Value| value.as_array().is_some_and(Vec::is_empty);
    match value {
        Value::Object(fields) => fields
            .iter()
            .any(|(key, value)| !is_address(key) && key != "isSubcollection" && !empty(value)),
        Value::Array(items) => items.iter().any(has_keys),
        _ => false,
    }
}

/// These keys give the address of a reply, which is not configuration.
fn is_address(key: &str) -> bool {
    matches!(key, "kind" | "link" | "selfLink")
}

/// The value without the addresses of replies.
fn plain_reply(value: &Value) -> Value {
    match value {
        Value::Object(fields) => fields
            .iter()
            .filter(|(key, _)| !is_address(key))
            .map(|(key, value)| (key.clone(), plain_reply(value)))
            .collect(),
        Value::Array(items) => items.iter().map(plain_reply).collect(),
        value => value.clone(),
    }
}

/// Keeps each text that JSON writes with an escape. The view searches words,
/// and an escape can hide the start of a name.
fn keep_escaped(value: &Value, texts: &mut Vec<Box<str>>) {
    let mut all = vec![];
    keep_text(value, &mut all);
    texts.extend(
        all.into_iter()
            .filter(|text| text.contains(|c: char| c.is_control() || matches!(c, '"' | '\\'))),
    );
}

/// Skips the addresses of other replies, because they are not configuration.
fn keep_text(value: &Value, texts: &mut Vec<Box<str>>) {
    match value {
        Value::String(text) => texts.push(text.as_str().into()),
        Value::Number(number) => texts.push(number.to_string().into()),
        Value::Bool(flag) => texts.push(flag.to_string().into()),
        Value::Array(items) => items.iter().for_each(|item| keep_text(item, texts)),
        Value::Object(fields) => {
            for (key, value) in fields {
                if !is_address(key) {
                    keep_text(value, texts);
                }
            }
        }
        Value::Null => {}
    }
}

#[cfg(test)]
mod tests {
    use bigip_object::{FieldState, Observation};
    use bigip_planner::{Change, Operation};
    use serde_json::json;

    use super::*;

    /// The observation of an object whose reply has the value in each field.
    fn read(kind: &Kind, fields: &[&Field], value: &Value) -> Observation {
        let mut reply = json!({"generation": 1});
        for field in fields {
            reply[&*field.rest] = value.clone();
        }
        reply["fullPath"] = json!("/P/one");
        let batch = crate::Batch {
            inputs: vec![super::super::native(kind, &reply).unwrap()],
            absent: vec![],
            epochs: std::collections::BTreeMap::new(),
            source: "rest".into(),
            complete: true,
            supplied: true,
            reach: crate::Reach::Kinds,
            activations: std::collections::BTreeMap::new(),
            joined: crate::Joined::default(),
        };
        let mut seen = crate::normalise("east-a", &batch);
        assert_eq!(seen.len(), 1, "{kind}");
        seen.remove(0)
    }

    fn revision(seen: &Observation, field: &Field) -> String {
        let change = Operation {
            target: seen.key.clone(),
            field: Some(field.name.as_ref().into()),
            change: Change::Clear,
            inverse: Change::Clear,
        };
        super::super::projection_digest(seen, &[&change])
    }

    #[test]
    fn a_value_that_no_one_described_keeps_its_keys() {
        let kind = Kind::new("ltm/node");
        let reply = json!({
            "fullPath": "/P/web", "generation": 1,
            "fqdn": {"addressFamily": "ipv4", "autopopulate": "disabled", "tmName": "web.example"},
            "listReference": {"link": "https://localhost/x", "isSubcollection": true, "items": []},
            "entriesReference": {"link": "https://localhost/y", "items": [
                {"kind": "k", "selfLink": "https://localhost/z", "name": "a", "note": "first\n/P/pool"}]},
            "words": ["one", "two"],
        });
        let input = read_object(&kind, &reply, crate::schema()).unwrap();
        let text = |name: &str| input.lists[name].join("|");
        assert_eq!(
            serde_json::from_str::<Value>(&text("fqdn")).unwrap(),
            reply["fqdn"]
        );
        assert_eq!(
            serde_json::from_str::<Value>(&text("entriesReference")).unwrap(),
            json!({"items": [{"name": "a", "note": "first\n/P/pool"}]})
        );
        // An escape would hide the name from a search of the words.
        assert_eq!(input.unread, ["first\n/P/pool".into()]);
        assert_eq!(text("listReference"), "true");
        assert_eq!(text("words"), "[\"one\",\"two\"]");
    }

    #[test]
    fn no_field_loses_a_list_or_an_object() {
        let values = [
            json!([]),
            json!(["alpha"]),
            json!(["alpha", "beta"]),
            json!([{"name": "alpha", "port": 1}]),
            json!({"address": "alpha"}),
        ];
        let mut checked = 0;
        for known in crate::schema().kinds() {
            let fields: Vec<&Field> = known
                .fields
                .iter()
                .filter(|f| !ENVELOPE.contains(&&*f.rest) && f.form.block().is_none())
                .collect();
            let bare = read(&known.kind, &fields, &Value::Null);
            let seen = values.each_ref().map(|v| read(&known.kind, &fields, v));
            for field in fields {
                checked += 1;
                let mut revisions = vec![revision(&bare, field)];
                for (value, seen) in values.iter().zip(&seen) {
                    let what = format!("{} {}: {value}", known.kind, field.name);
                    let state = seen.field(&field.name);
                    if bigip_call::secret::is_secret(&known.kind.path(), &field.name) {
                        assert_eq!(state, FieldState::Opaque(crate::CLEAR.into()), "{what}");
                        continue;
                    }
                    let links = matches!(field.form, Form::Links(_) | Form::List(_));
                    let text = match state {
                        FieldState::Opaque(text) => text.to_string(),
                        FieldState::Known { value, .. } if links => value.to_string(),
                        state => panic!("{what} is lost: {state:?}"),
                    };
                    assert!(
                        *value == json!([]) || text.contains("alpha"),
                        "{what}: {text}"
                    );
                    let revision = revision(seen, field);
                    assert!(links || !revisions.contains(&revision), "{what}");
                    revisions.push(revision);
                }
            }
        }
        assert!(checked > 5000, "{checked}");
    }

    /// The JSON of a nested block stays under its REST name, also in a form that
    /// the catalogue does not know.
    #[test]
    fn no_nested_block_loses_its_json() {
        let mut checked = 0;
        for known in crate::schema().kinds() {
            let blocks = known.fields.iter().filter(|f| f.form.block().is_some());
            let fields: Vec<&Field> = blocks.collect();
            for value in [
                json!(["alpha"]),
                json!([{"a": "alpha"}]),
                json!({"a": "alpha"}),
            ] {
                let seen = read(&known.kind, &fields, &value);
                for field in &fields {
                    checked += 1;
                    let state = seen.field(&field.rest);
                    let kept = matches!(&state, FieldState::Opaque(text) if text.contains("alpha"));
                    assert!(kept, "{} {}: {state:?}", known.kind, field.name);
                }
            }
        }
        assert!(checked > 1000, "{checked}");
    }

    fn seen(kind: &str, reply: &Value) -> Observation {
        let kind = Kind::new(kind);
        let batch = crate::Batch {
            inputs: vec![super::super::native(&kind, reply).unwrap()],
            absent: vec![],
            epochs: std::collections::BTreeMap::new(),
            source: "rest".into(),
            complete: true,
            supplied: true,
            reach: crate::Reach::Kinds,
            activations: std::collections::BTreeMap::new(),
            joined: crate::Joined::default(),
        };
        crate::normalise("east-a", &batch).remove(0)
    }

    #[test]
    fn a_pool_of_a_wide_ip_keeps_its_folder() {
        let reply = json!({"fullPath": "/P/www.example.net", "pools": [
            {"name": "p2", "partition": "P", "subPath": "sub", "order": 0, "ratio": 1},
            {"name": "p2", "partition": "P", "order": 1, "ratio": 1},
        ]});
        let seen = seen("gtm/wideip/a", &reply);
        let names: Vec<_> = seen.parts.values().map(|p| p.key.name.as_deref()).collect();
        assert_eq!(names, [Some("/P/p2"), Some("/P/sub/p2")]);
    }

    #[test]
    fn the_translation_of_a_virtual_server_is_one_field() {
        let known = |text: &str| FieldState::explicit(text);
        for (native, expected) in [
            (json!({"type": "none"}), known("none")),
            (json!({"type": "automap"}), known("automap")),
            (
                json!({"type": "snat", "pool": "/P/sub/addresses", "poolReference": {"link": "x"}}),
                known("/P/sub/addresses"),
            ),
        ] {
            let reply = json!({"fullPath": "/P/shop", "sourceAddressTranslation": native});
            assert_eq!(seen("ltm/virtual", &reply).field("snat"), expected);
        }
        let lsn = json!({"type": "lsn", "pool": "/P/lsn"});
        let reply = json!({"fullPath": "/P/shop", "sourceAddressTranslation": lsn});
        let state = seen("ltm/virtual", &reply).field("snat");
        assert!(matches!(state, FieldState::Opaque(_)), "{state:?}");
    }

    #[test]
    fn the_alert_timeout_of_an_ssl_profile_is_read() {
        for native in [json!(17), json!("17")] {
            let reply = json!({"fullPath": "/P/tls", "alertTimeout": native});
            let state = seen("ltm/profile/client-ssl", &reply).field("alert-timeout");
            assert_eq!(state, FieldState::explicit("17"));
        }
    }

    #[test]
    fn the_view_makes_no_link_of_a_list_that_does_not_fit() {
        let kind = Kind::new("ltm/policy");
        let reply = json!({"fullPath": "/P/one", "description": ["asm"]});
        let mut input = read_object(&kind, &reply, crate::schema()).unwrap();
        assert_eq!(unfit(&input, "description"), Some("[\"asm\"]"));
        unfit_as_text(&mut input, crate::schema());
        assert!(!input.lists.contains_key("description"));
        assert_eq!(input.unread, ["[\"asm\"]".into()]);
    }
}
