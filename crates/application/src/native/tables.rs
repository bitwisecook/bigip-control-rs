// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Tables: the records of a data group, the rules of an LTM policy, the members of a pool, the profiles and
//! LTM policies of a virtual server, the devices and the virtual servers of a DNS
//! server, and the pools of a wide IP. Each of them is one entry with its own edit,
//! so the entries of other writers stay.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::Problem;
use bigip_object::name::split_port;
use bigip_object::{Address, Field, Form, Kind, ObjectRef, Schema, Value};
use bigip_planner::{Desired, Edit, root};
use serde_json::{Map, Value as Json};

use super::compile::{full_path, literal};
use super::invalid;

const POLICIES: &str = "policies";
const PROFILES: &str = "profiles";
/// The kinds of the profiles of a virtual server.
const PROFILE_KINDS: [&str; 3] = ["ltm/profile/*", "apm/profile/*", "security/*"];
const GROUP: &str = "ltm/data-group/internal";
/// No device has shown that a record keeps these characters.
const UNPROVEN: [char; 5] = ['\n', '\r', '\0', '"', '\\'];

/// The fields of a kind that a component states as a map of entries.
pub(super) fn tables(kind: &Kind) -> &'static [&'static str] {
    let path = kind.path();
    match path.split('/').collect::<Vec<_>>()[..] {
        ["ltm", "data-group", "internal"] => &["records"],
        ["ltm", "policy"] => &["rules"],
        ["ltm", "virtual"] => &[POLICIES, PROFILES],
        ["ltm", "pool"] | ["gtm", "pool", _] => &["members"],
        ["gtm", "server"] => &["devices", "virtual-servers"],
        ["gtm", "wideip", _] => &["pools"],
        _ => &[],
    }
}

/// Whether a field of a component states its table and not a native field.
pub(super) fn is_table_field(key: &ObjectRef, field: &str) -> bool {
    let tables = tables(&key.kind);
    tables.contains(&field) || field == "unlisted" && !tables.is_empty()
}

/// The pools that a wide IP can name through `uses`, and the profiles and LTM
/// policies that a virtual server can name.
pub(super) fn slot(key: &ObjectRef, field: &str) -> Option<Field> {
    let path = key.kind.path();
    if path == "ltm/virtual" && field == PROFILES {
        let kinds = PROFILE_KINDS.map(Kind::new).to_vec();
        return Some(Field::new(field, Form::Links(kinds)));
    }
    if path == "ltm/virtual" && field == POLICIES {
        let kinds = vec![Kind::new("ltm/policy")];
        return Some(Field::new(field, Form::Links(kinds)));
    }
    let record = path.strip_prefix("gtm/wideip/")?;
    (field == "pools").then(|| {
        let pool = Kind::new(&format!("gtm/pool/{record}"));
        Field::new(field, Form::Links(vec![pool]))
    })
}

/// The edits of the entries that a component lists. `used` has, for each table, the
/// names that it takes through `uses`, in their order, and they go first.
/// `components` are the objects of the document.
pub(super) fn edits(
    key: &ObjectRef,
    spec: &BTreeMap<String, Json>,
    used: &BTreeMap<&str, Vec<Value>>,
    components: &[&ObjectRef],
    schema: &Schema,
) -> Result<Vec<Edit>, Problem> {
    let words = tables(&key.kind);
    let all = words.join(" or ");
    if let Some(unlisted) = spec.get("unlisted") {
        if unlisted != "preserve" {
            return Err(invalid(format!(
                "{key} can only preserve the unlisted {all}"
            )));
        }
        if used.is_empty() && !words.iter().any(|word| spec.contains_key(*word)) {
            return Err(invalid(format!(
                "{key} lists no {all}, so it states no table"
            )));
        }
    }
    let mut edits = Vec::new();
    for word in words {
        let used = used.get(word).into_iter().flatten();
        let used: Vec<String> = used.map(ToString::to_string).collect();
        let empty = Map::new();
        let listed = match spec.get(*word) {
            None => &empty,
            Some(Json::Object(entries)) if !entries.is_empty() => entries,
            Some(Json::Object(_)) => {
                return Err(invalid(format!(
                    "{key} lists no {word}, so it states no table"
                )));
            }
            Some(_) => return Err(invalid(format!("{key} needs its {word} as a map"))),
        };
        if *word == "records" {
            return records(key, spec, listed);
        }
        let rest = listed.iter().filter(|(name, _)| !used.contains(name));
        let entries = used
            .iter()
            .map(|name| (name, listed.get(name).unwrap_or(&Json::Null)))
            .chain(rest)
            .map(|(name, fields)| object(key, word, (name, fields), components, schema));
        edits.extend(entries.collect::<Result<Vec<_>, _>>()?);
    }
    Ok(edits)
}

/// The addresses of a device of a DNS server: one, or a list of them.
fn addresses(key: &ObjectRef, name: &str, value: &Json) -> Result<Value, Problem> {
    let refused = || {
        invalid(format!(
            "{key} {name} needs an IP address or a list of them in addresses"
        ))
    };
    let all = match value {
        Json::Array(all) if !all.is_empty() => all.as_slice(),
        Json::String(_) => std::slice::from_ref(value),
        _ => return Err(refused()),
    };
    let all: Vec<String> = all
        .iter()
        .map(|one| {
            let address: Address = one.as_str()?.parse().ok()?;
            Some(address.to_string())
        })
        .collect::<Option<_>>()
        .ok_or_else(refused)?;
    Ok(Value::Text(all.join(" ").into()))
}

/// Whether an entry has a name of the form that its kind needs, and an example
/// of that form.
fn named(kind: &Kind, name: &str) -> (bool, &'static str) {
    let word = |name: &str| {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
    };
    let server = |name: &str| full_path(name) || word(name);
    match kind.path().split('/').collect::<Vec<_>>()[..] {
        ["ltm", "policy", ..] => (word(name), "api"),
        ["ltm", "virtual", ..] => (full_path(name), "/P/https"),
        ["ltm", ..] => (full_path(name) && split_port(name).is_some(), "/P/node:443"),
        ["gtm", "pool", ..] => (
            name.split_once(':')
                .is_some_and(|(owner, name)| full_path(owner) && server(name)),
            "/P/server:/P/virtual",
        ),
        ["gtm", "server", "devices"] => (word(name), "edge-1"),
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
    components: &[&ObjectRef],
    schema: &Schema,
) -> Result<Edit, Problem> {
    let kind = Kind::new(&format!("{}/{word}", key.kind.path()));
    let (valid, example) = named(&kind, name);
    if !valid {
        return Err(invalid(format!(
            "{key} has the entry {name} in {word}, which needs a name such as {example}"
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
    super::rules::check(&kind, name, fields)?;
    let mut desired = BTreeMap::new();
    for (field, value) in fields {
        let state = known
            .get(field)
            .filter(|state| !state.device && known.named_after.as_deref() != Some(field.as_str()))
            .ok_or_else(|| invalid(format!("{key} {name} has no writable field {field}")))?;
        let value = match value {
            Json::Null => Desired::Null,
            value if super::rules::is_text(&kind, field) => Desired::Value(
                super::rules::text(name, field, value, schema)?
                    .as_str()
                    .into(),
            ),
            value if word == "devices" && field == "addresses" => {
                Desired::Value(addresses(key, name, value)?)
            }
            value => Desired::Value(literal(&kind, state, value)?),
        };
        desired.insert(field.as_str().into(), value);
    }
    if *word == *PROFILES
        && !fields.contains_key("context")
        && let Some(side) = side(name, components)
    {
        desired.insert("context".into(), Desired::Value(side.into()));
    }
    Ok(entry(key.clone().part(kind, name), desired))
}

/// The fields of a rule of an LTM policy that a bridge makes.
pub(super) fn rule_fields(
    rule: &ObjectRef,
    fields: &Map<String, Json>,
    schema: &Schema,
) -> Result<BTreeMap<Box<str>, Value>, Problem> {
    let policy = root(rule);
    let name = rule.name.as_deref().unwrap_or_default().to_owned();
    let fields = Json::Object(fields.clone());
    let Edit::Converge { desired, .. } = object(policy, "rules", (&name, &fields), &[], schema)?
    else {
        unreachable!("an entry of a table converges")
    };
    desired
        .into_iter()
        .map(|(field, value)| match value {
            Desired::Value(value) => Ok((field, value)),
            _ => Err(invalid(format!("{rule} needs a value for {field}"))),
        })
        .collect()
}

/// The side of a virtual server that takes an SSL profile of the document.
fn side(name: &str, components: &[&ObjectRef]) -> Option<&'static str> {
    components
        .iter()
        .filter(|key| key.name.as_deref() == Some(name))
        .find_map(|key| match key.kind.path().as_str() {
            "ltm/profile/client-ssl" => Some("clientside"),
            "ltm/profile/server-ssl" => Some("serverside"),
            _ => None,
        })
}

/// The object that an entry names, which must be there before the entry. Its
/// kind can be the start of more than one kind, such as `ltm/profile/*`.
pub(super) fn target(entry: &ObjectRef) -> Option<(Vec<Kind>, &str)> {
    let name = entry.name.as_deref()?;
    match entry.kind.path().split('/').collect::<Vec<_>>()[..] {
        ["gtm", "pool", _, "members"] => {
            let (server, _) = name.split_once(':')?;
            Some((vec![Kind::new("gtm/server")], server))
        }
        ["gtm", "wideip", record, "pools"] => {
            Some((vec![Kind::new(&format!("gtm/pool/{record}"))], name))
        }
        ["ltm", "virtual", "policies"] => Some((vec![Kind::new("ltm/policy")], name)),
        ["ltm", "virtual", "profiles"] => Some((PROFILE_KINDS.map(Kind::new).to_vec(), name)),
        _ => None,
    }
}

/// A named LTM member without an address or FQDN can depend on a node
/// declared elsewhere in the workload.
pub(super) fn referenced_ltm_node(edit: &Edit) -> Option<&str> {
    let Edit::Converge { key, desired, .. } = edit else {
        return None;
    };
    if key.kind.path() != "ltm/pool/members"
        || desired.contains_key("address")
        || desired.contains_key("fqdn")
    {
        return None;
    }
    let (node, _) = split_port(key.name.as_deref()?)?;
    let (_, leaf) = node.rsplit_once('/')?;
    leaf.parse::<Address>().is_err().then_some(node)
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
    let group = spec.get("type").and_then(Json::as_str).unwrap_or_default();
    entries
        .iter()
        .map(|(name, data)| {
            if name.is_empty() || name.contains(UNPROVEN) {
                return Err(invalid(format!("{key} has a record with an invalid key")));
            }
            bigip_planner::names::check_record(group, name)
                .map_err(|need| invalid(format!("{key} record {name} {need}")))?;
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
