// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Tables: the records of a data group, the members of a pool, the virtual
//! servers of a DNS server and the pools of a wide IP. Each of them is one entry with its own edit, so the entries of other writers stay.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::Problem;
use bigip_object::name::split_port;
use bigip_object::{Field, Form, Kind, ObjectRef, Schema, Value};
use bigip_planner::{Desired, Edit};
use serde_json::{Map, Value as Json};

use super::compile::{full_path, literal};
use super::invalid;

const GROUP: &str = "ltm/data-group/internal";
/// No device has shown that a record keeps these characters.
const UNPROVEN: [char; 5] = ['\n', '\r', '\0', '"', '\\'];

/// The field of a kind that a component states as a map of entries.
fn table(kind: &Kind) -> Option<&'static str> {
    let path = kind.path();
    match path.split('/').collect::<Vec<_>>()[..] {
        ["ltm", "data-group", "internal"] => Some("records"),
        ["ltm", "pool"] | ["gtm", "pool", _] => Some("members"),
        ["gtm", "server"] => Some("virtual-servers"),
        ["gtm", "wideip", _] => Some("pools"),
        _ => None,
    }
}

/// Whether a field of a component states its table and not a native field.
pub(super) fn is_table_field(key: &ObjectRef, field: &str) -> bool {
    table(&key.kind).is_some_and(|word| field == word || field == "unlisted")
}

/// The pools that a wide IP can name through `uses`.
pub(super) fn slot(key: &ObjectRef, field: &str) -> Option<Field> {
    let path = key.kind.path();
    let record = path.strip_prefix("gtm/wideip/")?;
    (field == "pools").then(|| {
        let pool = Kind::new(&format!("gtm/pool/{record}"));
        Field::new(field, Form::Links(vec![pool]))
    })
}

/// The edits of the entries that a component lists. `used` has the names that
/// it takes through `uses`, in their order, and they go first.
pub(super) fn edits(
    key: &ObjectRef,
    spec: &BTreeMap<String, Json>,
    used: &[Value],
    schema: &Schema,
) -> Result<Vec<Edit>, Problem> {
    let Some(word) = table(&key.kind) else {
        return Ok(vec![]);
    };
    if let Some(unlisted) = spec.get("unlisted")
        && unlisted != "preserve"
    {
        return Err(invalid(format!(
            "{key} can only preserve the unlisted {word}"
        )));
    }
    let empty = Map::new();
    let listed = match spec.get(word) {
        None if !used.is_empty() || !spec.contains_key("unlisted") => &empty,
        Some(Json::Object(entries)) if !entries.is_empty() => entries,
        Some(Json::Object(_)) | None => {
            return Err(invalid(format!(
                "{key} lists no {word}, so it states no table"
            )));
        }
        Some(_) => return Err(invalid(format!("{key} needs its {word} as a map"))),
    };
    if word == "records" {
        return records(key, spec, listed);
    }
    let used: Vec<String> = used.iter().map(ToString::to_string).collect();
    let rest = listed.iter().filter(|(name, _)| !used.contains(name));
    used.iter()
        .map(|name| (name, listed.get(name).unwrap_or(&Json::Null)))
        .chain(rest)
        .map(|(name, fields)| object(key, word, (name, fields), schema))
        .collect()
}

/// Whether an entry has a name of the form that its kind needs, and an example
/// of that form.
fn named(kind: &Kind, name: &str) -> (bool, &'static str) {
    let server = |name: &str| {
        full_path(name)
            || !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
    };
    match kind.path().split('/').collect::<Vec<_>>()[..] {
        ["ltm", ..] => (full_path(name) && split_port(name).is_some(), "/P/node:443"),
        ["gtm", "pool", ..] => (
            name.split_once(':')
                .is_some_and(|(owner, name)| full_path(owner) && server(name)),
            "/P/server:/P/virtual",
        ),
        ["gtm", "server", ..] => (server(name), "/P/virtual"),
        _ => (full_path(name), "/P/pool"),
    }
}

/// The edit of an entry that has fields. A field that it does not state stays
/// as it is.
fn object(
    key: &ObjectRef,
    word: &str,
    (name, fields): (&String, &Json),
    schema: &Schema,
) -> Result<Edit, Problem> {
    let kind = Kind::new(&format!("{}/{word}", key.kind.path()));
    let (valid, example) = named(&kind, name);
    if !valid {
        return Err(invalid(format!(
            "{key} has the entry {name} in {word}, which needs a full name such as {example}"
        )));
    }
    let known = schema
        .get(&kind)
        .ok_or_else(|| invalid(format!("the catalogue does not describe {}", kind.path())))?;
    let empty = Map::new();
    let fields = match fields {
        Json::Null => &empty,
        Json::Object(fields) => fields,
        _ => return Err(invalid(format!("{key} needs a map of fields for {name}"))),
    };
    let mut desired = BTreeMap::new();
    for (field, value) in fields {
        let state = known
            .get(field)
            .filter(|state| !state.device && known.named_after.as_deref() != Some(field.as_str()))
            .ok_or_else(|| invalid(format!("{key} {name} has no writable field {field}")))?;
        let value = match value {
            Json::Null => Desired::Null,
            value => Desired::Value(literal(state, value)?),
        };
        desired.insert(field.as_str().into(), value);
    }
    Ok(entry(key.clone().part(kind, name), desired))
}

/// The object that an entry names, which must be there before the entry.
pub(super) fn target(entry: &ObjectRef) -> Option<ObjectRef> {
    let name = entry.name.as_deref()?;
    match entry.kind.path().split('/').collect::<Vec<_>>()[..] {
        ["gtm", "pool", _, "members"] => {
            let (server, _) = name.split_once(':')?;
            Some(ObjectRef::new("gtm/server", server))
        }
        ["gtm", "wideip", record, "pools"] => {
            Some(ObjectRef::new(&*format!("gtm/pool/{record}"), name))
        }
        _ => None,
    }
}

fn entry(key: ObjectRef, desired: BTreeMap<Box<str>, Desired>) -> Edit {
    Edit::Converge {
        key,
        managed: desired.keys().cloned().collect::<BTreeSet<_>>(),
        desired,
    }
}

/// The records of a data group. A null record has no data.
fn records(
    key: &ObjectRef,
    spec: &BTreeMap<String, Json>,
    entries: &Map<String, Json>,
) -> Result<Vec<Edit>, Problem> {
    let addresses = spec.get("type").is_some_and(|value| value == "ip");
    entries
        .iter()
        .map(|(name, data)| {
            if name.is_empty() || name.contains(UNPROVEN) {
                return Err(invalid(format!("{key} has a record with an invalid key")));
            }
            // The device adds the prefix, and then the key is another one.
            if addresses && !name.contains('/') {
                return Err(invalid(format!(
                    "{key} record {name} needs its prefix length, such as {name}/{}",
                    if name.contains(':') { 128 } else { 32 }
                )));
            }
            let data = match data {
                Json::Null => None,
                Json::String(text) if !text.contains(UNPROVEN) => Some(text.clone()),
                Json::Number(number) => Some(number.to_string()),
                Json::Bool(flag) => Some(flag.to_string()),
                _ => {
                    return Err(invalid(format!(
                        "{key} record {name} needs one line of text without quotes, a number or a boolean"
                    )));
                }
            };
            // The group that states no data leaves the data of a record alone.
            let desired: BTreeMap<Box<str>, Desired> = data
                .map(|data| ("data".into(), Desired::Value(Value::Text(data.into()))))
                .into_iter()
                .collect();
            let record = key.clone().part(format!("{GROUP}/records").as_str(), name);
            Ok(entry(record, desired))
        })
        .collect()
}
