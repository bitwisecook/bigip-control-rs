// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Fields that the catalogue does not have: the source address translation of
//! a virtual server, and the description and the alert timeout of an SSL profile. The device keeps
//! the translation in an object with a type and a pool, and here it is the one
//! field `snat`: `none`, `automap` or the name of a SNAT pool. Its profiles are
//! entries.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Class, Problem};
use bigip_conf_tree::{objects::quote, tmsh};
use bigip_object::{
    Field, FieldState, Form, Input, Kind, KindSchema, ObjectRef, Observation, Schema, Value,
};
use bigip_planner::{Change, Operation};
use serde_json::{Value as Json, json};

const VIRTUAL: &str = "ltm/virtual";
const SNAT: &str = "snat";
/// The native names of the translation: in tmsh, then in REST.
const NATIVE: [&str; 2] = ["source-address-translation", "sourceAddressTranslation"];
const PROFILES: &str = "profiles";

/// The kinds of the catalogue with the fields that it does not have.
pub(crate) fn kinds(catalogue: &Schema) -> Vec<KindSchema> {
    let snat = Field::new(SNAT, Form::Link(vec![Kind::new("ltm/snatpool")]))
        .keywords(&["none", "automap"])
        .omitted("none");
    let ssl = vec![
        Field::new("description", Form::Text),
        Field::new("alert-timeout", Form::Text).named("alert-timeout", "alertTimeout"),
    ];
    [
        (VIRTUAL, vec![snat]),
        ("ltm/profile/client-ssl", ssl.clone()),
        ("ltm/profile/server-ssl", ssl),
    ]
    .into_iter()
    .filter_map(|(kind, fields)| {
        let known = catalogue.get(&Kind::new(kind))?;
        let new = fields.into_iter().filter(|f| known.get(&f.name).is_none());
        Some(new.fold(known.clone(), KindSchema::field))
    })
    // The catalogue also has a field `null` here, which is no property.
    .chain([KindSchema::new("ltm/virtual/profiles")
        .field(Field::new("context", Form::Text).omitted("all"))])
    .collect()
}

fn is_virtual(kind: &Kind) -> bool {
    kind.path() == VIRTUAL
}

/// The reply of a virtual server with its translation as one field. A type that
/// the field does not have, such as `lsn`, keeps its native form there.
pub(crate) fn flat(kind: &Kind, reply: &Json) -> Option<Json> {
    let native = reply.get(NATIVE[1]).filter(|_| is_virtual(kind))?;
    let snat = match native["type"].as_str() {
        Some(word @ ("none" | "automap")) => json!(word),
        Some("snat") => super::rest::link_name(&native["pool"])
            .filter(|pool| pool.starts_with('/'))
            .map_or_else(|| native.clone(), Json::from),
        _ => native.clone(),
    };
    let mut reply = reply.clone();
    reply[SNAT] = snat;
    Some(reply)
}

/// Reads the translation of a virtual server from the block of tmsh, and a size
/// of an SSL profile without its unit.
pub(crate) fn from_tmsh(input: &mut Input, folder: &str) {
    // tmsh adds the unit, and REST does not. Both take the number alone.
    if input.kind.path() == "ltm/profile/client-ssl"
        && let Some(size) = input.words.get_mut("renegotiate-size")
        && let Some(number) = size.strip_suffix("mb").map(Into::into)
    {
        *size = number;
    }
    if !is_virtual(&input.kind) {
        return;
    }
    let Some([text]) = input.lists.get(NATIVE[0]).map(Vec::as_slice) else {
        return;
    };
    let inside = text.trim().strip_prefix('{');
    let Some(inside) = inside.and_then(|text| text.strip_suffix('}')) else {
        return;
    };
    let settings = tmsh::settings(inside);
    let setting = |name: &str| {
        let found = settings.iter().find(|setting| setting.key == name)?;
        Some(tmsh::unquote(&found.value).to_string())
    };
    let word = match (setting("type").as_deref(), setting("pool").as_deref()) {
        (None | Some("none"), None | Some("none")) => "none".to_owned(),
        (Some("automap"), _) => "automap".to_owned(),
        (Some("snat"), Some(pool)) if pool.starts_with('/') => pool.to_owned(),
        (Some("snat"), Some(pool)) if pool != "none" => {
            format!("{}/{pool}", folder.trim_end_matches('/'))
        }
        (kind, pool) => {
            let native = json!({"type": kind, "pool": pool}).to_string();
            input.lists.insert(SNAT.into(), vec![native.into()]);
            return;
        }
    };
    input.words.insert(SNAT.into(), word.into());
}

/// The type of the translation, and its pool.
fn translation<'c>(
    kind: &Kind,
    key: &ObjectRef,
    name: &str,
    change: &'c Change,
) -> Option<Result<(&'c str, Option<&'c str>), Problem>> {
    if !is_virtual(kind) || name != SNAT && !NATIVE.contains(&name) {
        return None;
    }
    let refused = || {
        super::rest::unsupported(
            key,
            format!(
                "{name} is not a value that BIG-IP takes: set snat to none, to automap or to the full name of a SNAT pool"
            ),
        )
    };
    Some(match change {
        _ if name != SNAT => Err(refused()),
        Change::Clear | Change::Null => Ok(("none", None)),
        Change::Set(Value::Text(text)) => match &**text {
            word @ ("none" | "automap") => Ok((word, None)),
            pool if pool.starts_with('/') => Ok(("snat", Some(pool))),
            _ => Err(refused()),
        },
        _ => Err(refused()),
    })
}

/// The REST property of the translation, or `None` for another field.
pub(crate) fn rest_property(
    kind: &Kind,
    key: &ObjectRef,
    name: &str,
    change: &Change,
) -> Option<Result<(String, Json), Problem>> {
    let property = translation(kind, key, name, change)?.map(|(word, pool)| {
        let mut value = json!({"type": word});
        if let Some(pool) = pool {
            value["pool"] = json!(pool);
        }
        (NATIVE[1].to_owned(), value)
    });
    Some(property)
}

/// Takes the pool away in a change to a translation without one. The device
/// refuses the change while the old pool stays.
pub(crate) fn drop_pool(body: &mut serde_json::Map<String, Json>) {
    if let Some(value) = body.get_mut(NATIVE[1])
        && value["pool"].is_null()
    {
        value["pool"] = json!("none");
    }
}

/// Whether tmsh takes the list only after a verb. The names of the rules of a
/// virtual server need none.
fn needs_verb(kind: &Kind, name: &str) -> bool {
    match kind.path().as_str() {
        VIRTUAL => matches!(name, PROFILES | "vlans"),
        "ltm/snatpool" => name == "members",
        _ => false,
    }
}

/// The tmsh setting of the translation or of a list that needs a verb, or
/// `None` for another field.
pub(crate) fn tmsh_setting(
    kind: &Kind,
    key: &ObjectRef,
    name: &str,
    change: &Change,
    new: bool,
) -> Option<Result<String, Problem>> {
    if let (true, Change::Set(Value::List(all))) = (needs_verb(kind, name), change)
        && !all.is_empty()
    {
        let all: Vec<_> = all
            .iter()
            .map(|item| quote(&item.to_string()).into_owned())
            .collect();
        let verb = if new { "add" } else { "replace-all-with" };
        return Some(Ok(format!("{name} {verb} {{ {} }}", all.join(" "))));
    }
    let setting = translation(kind, key, name, change)?.map(|(word, pool)| {
        let pool = pool.or((!new).then_some("none"));
        let pool = pool.map(|pool| format!(" pool {}", quote(pool)));
        format!(
            "{} {{ type {word}{} }}",
            NATIVE[0],
            pool.unwrap_or_default()
        )
    });
    Some(setting)
}

/// One warning for each virtual server whose list of VLANs or its flag changes,
/// if it then listens on all the VLANs that are not in the list, or on none.
pub(crate) fn excluded_vlans(
    operations: &[Operation],
    baselines: &BTreeMap<ObjectRef, Observation>,
) -> Vec<Problem> {
    const LIST: &str = "vlans";
    const LISTEN: &str = "vlans-enabled";
    let given = |op: &Operation, name: &str| match (&op.change, op.field.as_deref()) {
        (Change::Create(fields), _) => fields.get(name).cloned(),
        (Change::Set(value), Some(field)) if field == name => Some(value.clone()),
        (Change::Clear | Change::Null, Some(LISTEN)) if name == LISTEN => Some(Value::Flag(false)),
        (Change::Clear | Change::Null, Some(LIST)) if name == LIST => Some(Value::List(vec![])),
        _ => None,
    };
    let after = |key: &ObjectRef, name: &str| {
        let own = operations.iter().filter(|op| op.target == *key);
        let now = || baselines.get(key)?.fields.get(name)?.value().cloned();
        own.filter_map(|op| given(op, name))
            .next_back()
            .or_else(now)
    };
    let changed: BTreeSet<&ObjectRef> = operations
        .iter()
        .filter(|op| is_virtual(&op.target.kind))
        .filter(|op| given(op, LIST).is_some() || given(op, LISTEN).is_some())
        .map(|op| &op.target)
        .collect();
    let warn = |key: &ObjectRef| {
        let list = baselines.get(key).and_then(|seen| seen.fields.get(LIST));
        let unknown = matches!(list, Some(FieldState::Opaque(_) | FieldState::Unread(_)));
        if unknown && after(key, LIST).is_none() {
            return None;
        }
        let listed = matches!(after(key, LIST), Some(Value::List(all)) if !all.is_empty());
        let listens = after(key, LISTEN) == Some(Value::Flag(true));
        let text = match (listed, listens) {
            (true, false) => format!(
                "{key} listens on every VLAN except the ones in vlans, because vlans-enabled is not true: set vlans-enabled to true to listen only on them"
            ),
            (false, true) => format!(
                "{key} listens on no VLAN, because vlans-enabled is true and vlans is empty: set vlans-enabled to false to listen on every VLAN"
            ),
            _ => return None,
        };
        let problem = Problem::new(Class::Invalid, "bigip.preview.vlans", text);
        Some(problem.target(key.to_string()))
    };
    changed.into_iter().filter_map(warn).collect()
}
