// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Fields that the catalogue does not have: the source address translation of
//! a virtual server, and the description and the alert timeout of an SSL profile. The device keeps
//! the translation in an object with a type and a pool, and here it is the one
//! field `snat`: `none`, `automap` or the name of a SNAT pool. Its profiles and
//! its LTM policies are entries.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use bigip_call::{Class, Problem};
use bigip_conf_tree::{objects::quote, tmsh};
use bigip_object::{
    Field, FieldState, Form, Input, Kind, KindSchema, ObjectRef, Observation, Schema, Value,
};
use bigip_planner::rule_text::takes_none;
use bigip_planner::{Change, Desired, Edit, FieldPath, Operation, Plan};
use serde_json::{Value as Json, json};

const VIRTUAL: &str = "ltm/virtual";
const ADDRESS: &str = "ltm/virtual-address";
const HOST6: &str = "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff";
pub(crate) const SNAT: &str = "snat";
/// The old name for a translation with a SNAT pool. A read gives it beside
/// `snat`, and a plan writes it as `snat`.
pub(crate) const SNATPOOL: &str = "snatpool";
/// The native names of the translation: in tmsh, then in REST.
const NATIVE: [&str; 2] = ["source-address-translation", "sourceAddressTranslation"];
const PROFILES: &str = "profiles";
/// The LTM policies of a virtual server. An entry has no fields.
pub(crate) const POLICIES: &str = "ltm/virtual/policies";
/// The partition of an object, by the name that the public reference gives it.
pub(crate) const PARTITION: &str = "tm-partition";

/// The kinds of the catalogue with the fields that it does not have.
pub(crate) fn kinds(catalogue: &Schema) -> Vec<KindSchema> {
    let snat = Field::new(SNAT, Form::Link(vec![Kind::new("ltm/snatpool")]))
        .keywords(&["none", "automap"])
        .omitted("none");
    let snatpool = Field::new(SNATPOOL, Form::Link(vec![Kind::new("ltm/snatpool")]));
    let ssl = vec![
        Field::new("description", Form::Text),
        Field::new("alert-timeout", Form::Text).named("alert-timeout", "alertTimeout"),
        Field::new("passphrase", Form::Text),
    ];
    let mut client = ssl.clone();
    client.push(Field::new("proxy-ca-passphrase", Form::Text));
    [
        (VIRTUAL, vec![snat, snatpool]),
        ("ltm/profile/client-ssl", client),
        ("ltm/profile/server-ssl", ssl),
    ]
    .into_iter()
    .filter_map(|(kind, fields)| {
        let known = catalogue.get(&Kind::new(kind))?;
        let new = fields.into_iter().filter(|f| known.get(&f.name).is_none());
        Some(new.fold(known.clone(), KindSchema::field))
    })
    .chain(entry(catalogue))
    .chain([KindSchema::new(POLICIES)])
    .collect()
}

/// A profile of a virtual server. The catalogue also has a field `null` here,
/// which is no property.
fn entry(catalogue: &Schema) -> Option<KindSchema> {
    let mut entry = catalogue.get(&Kind::new("ltm/virtual/profiles"))?.clone();
    entry.fields.retain(|field| &*field.name != "null");
    Some(entry)
}

/// Whether the device takes the default of the field from the name or the other
/// fields of a new object. The public reference names one fixed value for it.
#[must_use]
pub fn has_no_fixed_default(kind: &str, field: &str) -> bool {
    match kind {
        _ if field == PARTITION => true,
        VIRTUAL => matches!(
            field,
            "mask" | "source" | "translate-address" | "translate-port"
        ),
        ADDRESS => field == "mask",
        _ => false,
    }
}

/// Gives the values for IPv6 that a saved configuration leaves out. It always has
/// those for IPv4.
pub(crate) fn fill_saved(input: &mut Input) {
    let (address, left_out): (_, &[_]) = match input.kind.path().as_str() {
        VIRTUAL => ("destination", &[("mask", HOST6), ("source", "::/0")]),
        ADDRESS => ("address", &[("mask", HOST6)]),
        _ => return,
    };
    let given = input.words.get(address).map(AsRef::as_ref);
    let address: &str = given.or(input.name.as_deref()).unwrap_or_default();
    if address.matches(':').count() < 2 && !address.contains("any6") {
        return;
    }
    for (name, value) in left_out {
        let words = &mut input.words;
        words
            .entry((*name).into())
            .or_insert_with(|| (*value).into());
    }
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
    if snat.as_str().is_some_and(|name| name.starts_with('/')) {
        reply[SNATPOOL] = snat.clone();
    }
    reply[SNAT] = snat;
    Some(reply)
}

/// Reads the ACME challenge from its hidden profile. In the root folder, `list`
/// with `all-properties` gives this profile and prints the option as `disabled`; in
/// another folder it gives the option as it is, and no profile.
pub(crate) fn acme_challenge(input: &mut Input) {
    if !is_virtual(&input.kind) {
        return;
    }
    let Some([text]) = input.lists.get(PROFILES).map(Vec::as_slice) else {
        return;
    };
    let inside = text.trim().strip_prefix('{');
    let Some(inside) = inside.and_then(|text| text.strip_suffix('}')) else {
        return;
    };
    let (blocks, complete) = tmsh::stanzas(inside);
    let hidden = |block: &tmsh::Stanza| {
        tmsh::unquote(block.header.trim()).trim_start_matches('/') == "Common/acme-http01"
    };
    if !complete || !blocks.iter().any(hidden) {
        return;
    }
    let mut others = String::new();
    for block in blocks.iter().filter(|block| !hidden(block)) {
        let _ = writeln!(others, "{} {{{}}}", block.header.trim(), block.body);
    }
    if others.is_empty() {
        input.lists.remove(PROFILES);
    } else {
        let text = format!("{{\n{others}}}");
        input.lists.insert(PROFILES.into(), vec![text.into()]);
    }
    let words = &mut input.words;
    words.insert("acmev2-challenge".into(), "enabled".into());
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
        // An old configuration has only the name of the SNAT pool.
        if let Some(pool) = input.words.get(SNATPOOL).cloned() {
            input.words.entry(SNAT.into()).or_insert(pool);
        }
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
    if word.starts_with('/') {
        input.words.insert(SNATPOOL.into(), word.clone().into());
    }
    input.words.insert(SNAT.into(), word.into());
}

/// The edits with `snatpool` as `snat`, so that one field has the translation. An
/// edit that takes the SNAT pool away leaves another translation as it is. With
/// a value for both, `snatpool` stays, and the codec refuses it.
pub(crate) fn one_translation<'e>(
    edits: &'e [Edit],
    baselines: &BTreeMap<ObjectRef, Observation>,
) -> Cow<'e, [Edit]> {
    let is = |path: &FieldPath, name: &str| matches!(&*path.0, [one] if **one == *name);
    let names = |edit: &Edit, name: &str| match edit {
        Edit::Set { path, .. } | Edit::Clear { path, .. } => is(path, name),
        Edit::Add { fields, .. } | Edit::Restore { fields, .. } | Edit::Ensure { fields, .. } => {
            fields.contains_key(name)
        }
        Edit::Converge { managed, .. } => managed.contains(name),
        _ => false,
    };
    let old = |edit: &Edit| is_virtual(&edit.key().kind) && names(edit, SNATPOOL);
    if !edits.iter().any(old) {
        return Cow::Borrowed(edits);
    }
    let none = Value::from("none");
    let mut out = Vec::new();
    for edit in edits {
        if !old(edit) {
            out.push(edit.clone());
            continue;
        }
        let key = edit.key();
        let both = edits.iter().any(|it| it.key() == key && names(it, SNAT));
        let has_pool = baselines
            .get(key)
            .is_some_and(|seen| seen.field(SNATPOOL).value().is_some());
        let mut edit = edit.clone();
        let kept = match &mut edit {
            Edit::Set { path, value, .. } => {
                let gone = *value == none;
                if !both {
                    *path = FieldPath::new([SNAT]);
                }
                !gone || has_pool && !both
            }
            Edit::Clear { path, .. } => {
                *path = FieldPath::new([SNAT]);
                has_pool && !both
            }
            Edit::Add { fields, .. }
            | Edit::Restore { fields, .. }
            | Edit::Ensure { fields, .. } => {
                if fields.get(SNATPOOL) == Some(&none) {
                    fields.remove(SNATPOOL);
                } else if let (false, Some(value)) = (both, fields.remove(SNATPOOL)) {
                    fields.insert(SNAT.into(), value);
                }
                true
            }
            Edit::Converge {
                desired, managed, ..
            } => {
                let value = desired
                    .get(SNATPOOL)
                    .filter(|want| **want != Desired::Value(none.clone()))
                    .cloned();
                if value.is_none() || !both {
                    desired.remove(SNATPOOL);
                    managed.remove(SNATPOOL);
                }
                if !both && (value.is_some() || has_pool) {
                    managed.insert(SNAT.into());
                    desired.extend(value.map(|value| (SNAT.into(), value)));
                }
                true
            }
            _ => true,
        };
        if kept {
            out.push(edit);
        }
    }
    Cow::Owned(out)
}

/// Leaves out of a create what a new virtual server or pool has anyway: an option
/// with the word `none`, and a type that is not set, which has no word for that.
pub(crate) fn leave_out(plan: &mut Plan) {
    for op in &mut plan.operations {
        let kind = &op.target.kind;
        let Change::Create(fields) = &mut op.change else {
            continue;
        };
        let known = crate::schema().get(kind);
        fields.retain(|name, value| match value {
            Value::Flag(false) if is_virtual(kind) => !known
                .and_then(|known| known.get(name))
                .is_some_and(|field| field.fixed),
            Value::Text(word) => &**word != "none" || !takes_none(kind, name),
            _ => true,
        });
    }
}

/// The type of the translation, and its pool.
fn translation<'c>(
    kind: &Kind,
    key: &ObjectRef,
    name: &str,
    change: &'c Change,
) -> Option<Result<(&'c str, Option<&'c str>), Problem>> {
    if !is_virtual(kind) || ![SNAT, SNATPOOL].contains(&name) && !NATIVE.contains(&name) {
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
        VIRTUAL => matches!(name, "policies" | PROFILES | "vlans"),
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
