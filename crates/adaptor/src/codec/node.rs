// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The domain name of a node. The device keeps the name and its options in the
//! object `fqdn`, and here each one is a field of the node. BIG-IP asks DNS for
//! the name and makes nodes from the answer. Those belong to the device.

use std::collections::BTreeMap;

use bigip_call::{Class, Problem};
use bigip_conf_tree::tmsh;
use bigip_object::{Field, Form, Input, Kind, KindSchema, ObjectRef, Observation, Schema, Value};
use bigip_planner::{Change, Edit};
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

/// The node of the catalogue with the fields of its domain name. BIG-IP changes
/// only the two intervals of a node that exists.
pub(crate) fn kind(catalogue: &Schema) -> Option<KindSchema> {
    let field = |at: usize, form| {
        let (name, tmsh, rest) = OPTIONS[at];
        Field::new(name, form).named(&format!("{NATIVE}.{tmsh}"), &format!("{NATIVE}.{rest}"))
    };
    let node = catalogue.get(&Kind::new(NODE))?.clone();
    Some(
        node.field(field(0, Form::Text).omitted("none").fixed())
            .field(
                field(1, Form::Text)
                    .keywords(&["ipv4", "ipv6", "all"])
                    .omitted("ipv4")
                    .fixed(),
            )
            .field(
                field(2, Form::Text)
                    .keywords(&["disabled", "enabled"])
                    .omitted("disabled")
                    .fixed(),
            )
            .field(field(3, Form::Integer).omitted("5"))
            // A number of seconds, or `ttl`.
            .field(field(4, Form::Text).omitted("3600")),
    )
}

fn option<'o>(kind: &Kind, name: &str) -> Option<&'o (&'o str, &'o str, &'o str)> {
    let found = OPTIONS.iter().find(|(field, ..)| *field == name);
    found.filter(|_| kind.path() == NODE)
}

/// The reply of a node with each option of its domain name as a field. An
/// object with a key that no field has stays as it is.
pub(crate) fn flat(kind: &Kind, reply: &Json) -> Option<Json> {
    let native = reply[NATIVE].as_object().filter(|_| kind.path() == NODE)?;
    let mut flat = reply.clone();
    flat.as_object_mut()?.remove(NATIVE);
    for (key, value) in native {
        let key = if key == "name" { "tmName" } else { key };
        let (.., rest) = OPTIONS.iter().find(|(.., rest)| *rest == key)?;
        flat[format!("{NATIVE}.{rest}")] = value.clone();
    }
    Some(flat)
}

/// Reads the options of the domain name of a node from the block of tmsh.
pub(crate) fn from_tmsh(input: &mut Input) {
    if input.kind.path() != NODE {
        return;
    }
    let Some([text]) = input.lists.get(NATIVE).map(Vec::as_slice) else {
        return;
    };
    let inside = text.trim().strip_prefix('{');
    let Some(inside) = inside.and_then(|text| text.strip_suffix('}')) else {
        return;
    };
    let mut words = vec![];
    for setting in tmsh::settings(inside) {
        let known = OPTIONS.iter().find(|(_, tmsh, _)| *tmsh == setting.key);
        let Some((field, ..)) = known else { return };
        words.push((*field, tmsh::unquote(&setting.value).to_string()));
    }
    input.lists.remove(NATIVE);
    for (field, value) in words {
        input.words.insert(field.into(), value.into());
    }
    // Such a node has no address, and the device shows the word for none.
    let named = input
        .words
        .get("fqdn")
        .is_some_and(|name| &**name != "none");
    if named
        && matches!(
            input.words.get("address").map(|a| &**a),
            Some("any6" | "::")
        )
    {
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
    if kind.path() != NODE {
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

/// Refuses each edit of a node that BIG-IP made from a domain name.
pub(crate) fn refuse_made(
    edits: &[Edit],
    baselines: &BTreeMap<ObjectRef, Observation>,
) -> Vec<Problem> {
    let made = |key: &ObjectRef| {
        let state = baselines.get(key)?.fields.get("ephemeral")?;
        matches!(state.value()?, Value::Text(text) if &**text == "true").then_some(())
    };
    let keys: std::collections::BTreeSet<_> = edits
        .iter()
        .filter(|edit| !edit.is_requirement())
        .map(Edit::key)
        .filter(|key| key.kind.path() == NODE && made(key).is_some())
        .collect();
    keys.into_iter()
        .map(|key| {
            Problem::new(
                Class::Conflict,
                "bigip.ownership.other",
                format!("{key} belongs to the device, which made it from a domain name: change the node that has the name"),
            )
            .target(key.to_string())
        })
        .collect()
}
