// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The domain name of a node or of a pool member. The device keeps the name and
//! its options in the object `fqdn`, and here each one is a field. BIG-IP asks
//! DNS for the name and makes nodes and members from the answer. Those belong to
//! the device.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Class, Problem};
use bigip_conf_tree::tmsh;
use bigip_object::{
    Field, Form, Input, Kind, KindSchema, ObjectRef, Observation, Presence, Schema,
};
use bigip_planner::{Change, Edit, parts::is_made};
use serde_json::{Map, Value as Json, json};

const NODE: &str = "ltm/node";
const NATIVE: &str = "fqdn";
/// The field, its name in the object of tmsh, and its name in that of REST.
const OPTIONS: [(&str, &str, &str); 5] = [
    ("fqdn", "name", "tmName"),
    ("fqdn-address-family", "address-family", "addressFamily"),
    ("fqdn-autopopulate", "autopopulate", "autopopulate"),
    ("fqdn-down-interval", "down-interval", "downInterval"),
    ("fqdn-interval", "interval", "interval"),
];

/// The options that a pool member has. The others are options of its node.
const OF_MEMBER: [&str; 2] = ["fqdn", "fqdn-autopopulate"];

/// The node and the pool member of the catalogue with the fields of the domain
/// name. BIG-IP changes only the two intervals of a node that exists. A monitor
/// of `none` is a value there: a create without the field takes `default`.
pub(crate) fn kinds(catalogue: &Schema) -> Vec<KindSchema> {
    let field = |at: usize, form| {
        let (name, tmsh, rest) = OPTIONS[at];
        Field::new(name, form).named(&format!("{NATIVE}.{tmsh}"), &format!("{NATIVE}.{rest}"))
    };
    let name = || field(0, Form::Text).omitted("none").fixed();
    let autopopulate = || {
        field(2, Form::Text)
            .keywords(&["disabled", "enabled"])
            .closed()
            .omitted("disabled")
            .fixed()
    };
    let known = |path: &str| {
        let mut kind = catalogue.get(&Kind::new(path)).cloned()?;
        // Here each option of the block is a field of the object.
        kind.fields.retain(|field| *field.name != *NATIVE);
        for field in &mut kind.fields {
            if *field.name == *"monitor" {
                field.keywords = vec!["none".into()];
            }
        }
        Some(kind)
    };
    let node = known(NODE).map(|node| {
        node.field(name())
            .field(
                field(1, Form::Text)
                    .keywords(&["ipv4", "ipv6", "all"])
                    .closed()
                    .omitted("ipv4")
                    .fixed(),
            )
            .field(autopopulate())
            .field(field(3, Form::Integer).omitted("5"))
            // A number of seconds, or `ttl`.
            .field(field(4, Form::Text).omitted("3600"))
    });
    let member = known(crate::MEMBER).map(|member| member.field(name()).field(autopopulate()));
    node.into_iter().chain(member).collect()
}

/// Whether objects of the kind have an option.
fn has(kind: &Kind, field: &str) -> bool {
    let path = kind.path();
    path == NODE || path == crate::MEMBER && OF_MEMBER.contains(&field)
}

fn option<'o>(kind: &Kind, name: &str) -> Option<&'o (&'o str, &'o str, &'o str)> {
    let found = OPTIONS.iter().find(|(field, ..)| *field == name);
    found.filter(|_| has(kind, name))
}

/// The reply of a node, or of a pool with its members, with each option of a
/// domain name as a field. An object with a key that no field has stays as it is.
pub(crate) fn flat(kind: &Kind, reply: &Json) -> Option<Json> {
    if kind.path() == NODE {
        return flat_one(kind, reply);
    }
    if kind.path() != "ltm/pool" {
        return None;
    }
    let member = Kind::new(crate::MEMBER);
    let mut reply = reply.clone();
    let items = reply.pointer_mut("/membersReference/items")?;
    for item in items.as_array_mut()? {
        if let Some(flat) = flat_one(&member, item) {
            *item = flat;
        }
    }
    Some(reply)
}

fn flat_one(kind: &Kind, reply: &Json) -> Option<Json> {
    let native = reply[NATIVE].as_object()?;
    let mut flat = reply.clone();
    flat.as_object_mut()?.remove(NATIVE);
    for (key, value) in native {
        let key = if key == "name" { "tmName" } else { key };
        let (field, _, rest) = OPTIONS.iter().find(|(.., rest)| *rest == key)?;
        if !has(kind, field) {
            return None;
        }
        flat[format!("{NATIVE}.{rest}")] = value.clone();
    }
    // Each member shows the option, also one with an address.
    let options = flat.as_object_mut()?;
    let is_none = |name: &Json| name == "none";
    if kind.path() == crate::MEMBER
        && options.get("fqdn.tmName").is_none_or(is_none)
        && options
            .get("fqdn.autopopulate")
            .is_none_or(|v| v == "disabled")
    {
        options.retain(|key, _| !key.starts_with("fqdn."));
    }
    Some(flat)
}

/// Reads the options of the domain name of a node, and of each member of a
/// pool, from the block of tmsh.
pub(crate) fn from_tmsh(input: &mut Input) {
    match input.kind.path().as_str() {
        NODE | crate::MEMBER => {
            if let Some(monitor) = input.words.get_mut("monitor")
                && **monitor == *super::NO_MONITOR
            {
                *monitor = "none".into();
            }
            options_from_tmsh(input);
        }
        "ltm/pool" => input.parts.iter_mut().for_each(from_tmsh),
        _ => {}
    }
}

fn options_from_tmsh(input: &mut Input) {
    let Some([text]) = input.lists.get(NATIVE).map(Vec::as_slice) else {
        return;
    };
    let inside = text.trim().strip_prefix('{');
    let Some(inside) = inside.and_then(|text| text.strip_suffix('}')) else {
        return;
    };
    let mut words = BTreeMap::new();
    for setting in tmsh::settings(inside) {
        let known = OPTIONS.iter().find(|(_, tmsh, _)| *tmsh == setting.key);
        let Some((field, ..)) = known.filter(|(field, ..)| has(&input.kind, field)) else {
            return;
        };
        words.insert(*field, tmsh::unquote(&setting.value).to_string());
    }
    input.lists.remove(NATIVE);
    let named = words.get("fqdn").is_some_and(|name| name != "none");
    let is_plain = words
        .get("fqdn-autopopulate")
        .is_none_or(|value| value == "disabled");
    if input.kind.path() == crate::MEMBER && !named && is_plain {
        return;
    }
    for (field, value) in words {
        input.words.insert(field.into(), value.into());
    }
    // Such an object has no address, and the device shows the word for none.
    let address = input.words.get("address").map(|address| &**address);
    if named && matches!(address, Some("any6" | "::")) {
        input.words.remove("address");
    }
}

/// The REST property of an option, or `None` for another field.
pub(crate) fn rest_property(
    kind: &Kind,
    key: &ObjectRef,
    name: &str,
    change: &Change,
) -> Option<Result<(String, Json), Problem>> {
    let (.., rest) = option(kind, name)?;
    let value = super::rest::rest_change(kind, key, name, change);
    Some(value.map(|value| (NATIVE.to_owned(), json!({ *rest: value }))))
}

/// Adds a property to a body. The options of one domain name share an object.
pub(crate) fn insert(body: &mut Map<String, Json>, word: String, value: Json) {
    match (body.get_mut(&word), value) {
        (Some(Json::Object(old)), Json::Object(new)) if word == NATIVE => old.extend(new),
        (_, value) => {
            body.insert(word, value);
        }
    }
}

/// The tmsh setting of an option with its value, or `None` for another field.
pub(crate) fn tmsh_setting(kind: &Kind, name: &str, value: &str) -> Option<String> {
    let (_, tmsh, _) = option(kind, name)?;
    Some(format!("{NATIVE} {{ {tmsh} {value} }}"))
}

/// Puts the options of one domain name in one block.
pub(crate) fn joined(kind: &Kind, settings: Vec<String>) -> Vec<String> {
    let inside = |setting: &String| {
        let text = setting.strip_prefix(NATIVE)?.strip_prefix(" { ")?;
        Some(text.strip_suffix(" }")?.to_owned())
    };
    if !has(kind, NATIVE) {
        return settings;
    }
    let (options, mut out): (Vec<_>, Vec<_>) =
        settings.into_iter().partition(|s| inside(s).is_some());
    let options: Vec<_> = options.iter().filter_map(inside).collect();
    if !options.is_empty() {
        out.push(format!("{NATIVE} {{ {} }}", options.join(" ")));
    }
    out
}

/// The node or the member that an edit names, if BIG-IP made it.
fn made<'b>(
    edit: &Edit,
    baselines: &'b BTreeMap<ObjectRef, Observation>,
) -> Option<&'b Observation> {
    let key = edit.key();
    let object = match key.parent.as_deref() {
        Some(owner) => baselines
            .get(owner)?
            .parts
            .values()
            .find(|part| part.key == *key),
        None => baselines.get(key),
    }?;
    let path = match edit {
        Edit::Set { path, .. } | Edit::Pending { path, .. } | Edit::Clear { path, .. } => {
            &path.0[..]
        }
        _ => &[],
    };
    let object = match path {
        [parts, name, _] if &**parts == "members" => {
            let mut parts = object.parts.values();
            parts.find(|part| part.key.name.as_ref() == Some(name))?
        }
        _ => object,
    };
    is_made(object).then_some(object)
}

/// The edits with the delete of each part of an object that goes, before that of
/// the object. The preview thus shows each part, and its inverse gives it back
/// (WB-086).
pub(crate) fn with_parts(
    edits: &[Edit],
    baselines: &BTreeMap<ObjectRef, Observation>,
) -> Vec<Edit> {
    let named: BTreeSet<&ObjectRef> = edits.iter().map(Edit::key).collect();
    let mut all = Vec::new();
    for edit in edits {
        if let Edit::Delete { key } = edit
            && let Some(object) = baselines.get(key)
            && object.presence == Presence::Present
        {
            let parts = object.parts.values().map(|part| part.key.clone());
            let parts = parts.filter(|key| !named.contains(key));
            all.extend(parts.map(|key| Edit::Delete { key }));
        }
        all.push(edit.clone());
    }
    all
}

/// The edits without the delete of each member that BIG-IP made, if the pool
/// goes too. The device deletes such a member with its pool.
pub(crate) fn without_made(
    edits: &[Edit],
    baselines: &BTreeMap<ObjectRef, Observation>,
) -> Vec<Edit> {
    let goes = |key: &ObjectRef| {
        edits
            .iter()
            .any(|edit| matches!(edit, Edit::Delete { key: other } if other == key))
    };
    let with_pool = |edit: &Edit| {
        matches!(edit, Edit::Delete { key } if key.parent.as_deref().is_some_and(goes))
            && made(edit, baselines).is_some()
    };
    edits
        .iter()
        .filter(|edit| !with_pool(edit))
        .cloned()
        .collect()
}

/// Refuses each edit of a node or of a member that BIG-IP made from a domain
/// name.
pub(crate) fn refuse_made(
    edits: &[Edit],
    baselines: &BTreeMap<ObjectRef, Observation>,
) -> Vec<Problem> {
    let keys: std::collections::BTreeSet<_> = edits
        .iter()
        .filter(|edit| !edit.is_requirement())
        .filter_map(|edit| Some(&made(edit, baselines)?.key))
        .collect();
    keys.into_iter()
        .map(|key| {
            let what = if key.parent.is_some() { "member" } else { "node" };
            Problem::new(
                Class::Conflict,
                "bigip.ownership.other",
                format!("{key} belongs to the device, which made it from a domain name: change the {what} that has the name"),
            )
            .target(key.to_string())
        })
        .collect()
}
