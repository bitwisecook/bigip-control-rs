// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The entries of an object in REST. A subcollection takes one request for
//! each entry, so the other entries do not change. A wide IP has its pools in
//! the object, and a data group its records, so a change writes the whole list.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

use bigip_call::{Problem, secret::is_secret};
use bigip_driver_rest::rest_name;
use bigip_object::{FieldState, Kind, ObjectRef, Observation, Presence, Value, catalogue::Part};
use bigip_planner::{
    Change, Operation,
    parts::{by_place, is_reported, order_field},
};
use serde_json::{Map, Value as Json, json};

use super::{object_path, rest_change, rest_field, unsupported};
use crate::port::Step;

/// The route of a create, a change or a delete of the entries of one object
/// through a fenced REST transaction.
pub const PART_ROUTE: &str = "route:rest-part:1";

/// Where REST has the entries of a kind.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// A subcollection under the object, with its name in a create.
    Subcollection(&'static str, &'static str),
    /// A list in the object.
    Inline(&'static str),
}

/// Whether REST has the entries of a kind in a subcollection. A reply always has
/// the reference to it, also when it is empty.
#[must_use]
pub fn is_subcollection(kind: &Kind) -> bool {
    static ROUTES: LazyLock<BTreeSet<&str>> = LazyLock::new(|| {
        let routes = crate::catalogue().records_of(Part::Rest, "route");
        routes
            .filter_map(|route| route.id.strip_prefix("/mgmt/tm/"))
            .collect()
    });
    let owner = ObjectRef::new(kind.clone(), "");
    match place(&owner, kind) {
        Ok(place) => matches!(place, Place::Subcollection(..)),
        // No change goes to these entries, such as the firewall rules that the
        // device makes for a self IP.
        Err(_) => ROUTES.contains(kind.path().as_str()),
    }
}

fn place(owner: &ObjectRef, kind: &Kind) -> Result<Place, Problem> {
    let path = kind.path();
    match path.split('/').collect::<Vec<_>>()[..] {
        ["ltm", "pool", "members"] | ["gtm", "pool", _, "members"] => {
            Ok(Place::Subcollection("members", "members"))
        }
        ["ltm", "virtual", "policies"] => Ok(Place::Subcollection("policies", "policies")),
        ["ltm", "virtual", "profiles"] => Ok(Place::Subcollection("profiles", "profiles")),
        ["gtm", "server", "virtual-servers"] => {
            Ok(Place::Subcollection("virtual-servers", "virtualServers"))
        }
        ["gtm", "server", "devices"] => Ok(Place::Subcollection("devices", "devices")),
        ["gtm", "wideip", _, "pools"] => Ok(Place::Inline("pools")),
        ["ltm", "data-group", "internal", "records"] => Ok(Place::Inline("records")),
        ["ltm", "profile", "client-ssl", crate::codec::ssl::ENTRIES] => {
            Ok(Place::Inline(crate::codec::ssl::PROPERTY))
        }
        ["ltm", "policy", "rules"] | ["security", "firewall", "policy", "rules"] => {
            Ok(Place::Subcollection("rules", "rules"))
        }
        // A PATCH of the owner would replace the whole list.
        ["sys", "snmp", "communities"] => Ok(Place::Subcollection("communities", "communities")),
        ["sys", "snmp", "traps"] => Ok(Place::Subcollection("traps", "traps")),
        ["sys", "snmp", "users"] => Ok(Place::Subcollection("users", "users")),
        _ => Err(unsupported(
            owner,
            format!("no REST route adds, changes or removes an entry of {path}"),
        )),
    }
}

fn name(op: &Operation) -> &str {
    op.target.name.as_deref().unwrap_or_default()
}

/// The body of a new entry. BIG-IP 21.1.0.4 takes the name of a record of a data
/// group as it is, also with a quotation mark, and gives it back so. A backslash
/// before the mark becomes a part of the name.
fn entry(op: &Operation, fields: &BTreeMap<Box<str>, Value>) -> Result<Map<String, Json>, Problem> {
    crate::codec::snmp::check(op)?;
    // The lab showed only this form of the name in a new entry of SNMP.
    let name = match name(op).strip_prefix("/Common/") {
        Some(short) if crate::codec::snmp::is_entry(&op.target.kind) => short,
        _ => name(op),
    };
    let mut body = Map::from_iter([("name".to_owned(), json!(name))]);
    for (field, value) in fields {
        if crate::codec::ssl::needless(&op.target.kind, field, value) {
            continue;
        }
        let change = Change::Set(value.clone());
        let (word, value) = rest_field(&op.target.kind, &op.target, field, &change)?;
        crate::codec::node::insert(&mut body, word, value);
    }
    Ok(body)
}

/// The tokens for the secrets of an entry, by their names in REST.
fn tokens(parts: &[&Operation], target: &ObjectRef) -> Result<Vec<(String, Json)>, Problem> {
    parts
        .iter()
        .filter(|op| op.target == *target && matches!(op.change, Change::Secret(_)))
        .map(|op| {
            rest_field(
                &target.kind,
                target,
                op.field.as_deref().unwrap_or_default(),
                &op.change,
            )
        })
        .collect()
}

/// Whether the operation is the secret of a new entry, which goes with it.
fn is_with_create(parts: &[&Operation], op: &Operation) -> bool {
    matches!(op.change, Change::Secret(_))
        && parts
            .iter()
            .any(|other| other.target == op.target && matches!(other.change, Change::Create(_)))
}

/// Adds the entries of a new object to the body of its create.
pub(super) fn into_create(
    owner: &ObjectRef,
    parts: &[&Operation],
    body: &mut Map<String, Json>,
) -> Result<(), Problem> {
    let mut lists: BTreeMap<&str, Vec<(Option<i64>, Json)>> = BTreeMap::new();
    for op in parts.iter().filter(|op| !is_with_create(parts, op)) {
        let Change::Create(fields) = &op.change else {
            return Err(unsupported(
                owner,
                format!("{} is new, so it takes only new entries", op.target),
            ));
        };
        crate::codec::firewall::check_entry(op)?;
        let word = match place(owner, &op.target.kind)? {
            Place::Subcollection(_, word) | Place::Inline(word) => word,
        };
        let mut body = entry(op, fields)?;
        body.extend(tokens(parts, &op.target)?);
        lists
            .entry(word)
            .or_default()
            .push((position(op, fields), Json::Object(body)));
    }
    for (word, mut list) in lists {
        list.sort_by_key(|(position, _)| *position);
        body.insert(
            word.into(),
            list.into_iter().map(|(_, entry)| entry).collect(),
        );
    }
    Ok(())
}

fn position(op: &Operation, fields: &BTreeMap<Box<str>, Value>) -> Option<i64> {
    match fields.get(order_field(&op.target.kind)?) {
        Some(Value::Integer(position)) => Some(*position),
        _ => None,
    }
}

/// The steps of the operations on the entries of an object that exists: the
/// deletes first, because a new entry can take the place of an old one.
pub(super) fn steps(object: &Observation, parts: &[&Operation]) -> Result<Vec<Step>, Problem> {
    let owner = &object.key;
    let base = object_path(owner);
    let (mut deletes, mut adds) = (Vec::new(), Vec::new());
    let mut changes: Vec<(String, Map<String, Json>)> = Vec::new();
    let mut inline: Vec<(&Kind, &str)> = Vec::new();
    for op in by_place(parts)
        .iter()
        .filter(|op| !is_with_create(parts, op))
    {
        let kind = &op.target.kind;
        let word = match place(owner, kind)? {
            Place::Subcollection(word, _) => word,
            Place::Inline(word) => {
                if !inline.contains(&(kind, word)) {
                    inline.push((kind, word));
                }
                continue;
            }
        };
        crate::codec::firewall::check_entry(op)?;
        let path = format!("{base}/{word}/{}", rest_name(name(op)));
        match (&op.change, op.field.as_deref()) {
            (Change::Create(fields), _) => {
                let mut body = entry(op, fields)?;
                body.extend(tokens(parts, &op.target)?);
                adds.push(Step::Rest {
                    method: "POST".into(),
                    path: format!("{base}/{word}"),
                    body: Json::Object(body),
                });
            }
            (Change::Delete, _) => deletes.push(Step::Rest {
                method: "DELETE".into(),
                path,
                body: Json::Null,
            }),
            (change, Some(field)) => {
                let (word, value) = rest_field(kind, &op.target, field, change)?;
                let (word, value) = crate::codec::firewall::nested(&word, value);
                match changes.iter_mut().find(|(at, _)| *at == path) {
                    Some((_, body)) => {
                        body.insert(word, value);
                    }
                    None => changes.push((path, Map::from_iter([(word, value)]))),
                }
            }
            (change, None) => {
                rest_change(kind, &op.target, "", change)?;
            }
        }
    }
    let mut out = deletes;
    out.extend(changes.into_iter().map(|(path, body)| Step::Rest {
        method: "PATCH".into(),
        path,
        body: Json::Object(body),
    }));
    out.extend(adds);
    for (kind, word) in inline {
        out.push(Step::Rest {
            method: "PATCH".into(),
            path: base.clone(),
            body: json!({ word: list(object, kind, parts)? }),
        });
    }
    Ok(out)
}

/// The whole list of the entries of one kind after the operations, in order.
fn list(object: &Observation, kind: &Kind, parts: &[&Operation]) -> Result<Json, Problem> {
    let mut entries: BTreeMap<&ObjectRef, BTreeMap<Box<str>, Value>> = BTreeMap::new();
    for part in object.parts.values().filter(|part| part.key.kind == *kind) {
        let mut fields = BTreeMap::new();
        let own: Vec<_> = parts.iter().filter(|op| op.target == part.key).collect();
        if own.iter().any(|op| op.change == Change::Delete) {
            continue;
        }
        for (field, state) in &part.fields {
            if is_reported(kind, field, state) {
                continue;
            }
            let written = own.iter().any(|op| op.field.as_ref() == Some(field));
            match state {
                _ if is_secret(&part.key.kind.path(), field) && written => {}
                FieldState::Opaque(_) | FieldState::Unread(_)
                    if is_secret(&part.key.kind.path(), field) =>
                {
                    return Err(unsupported(
                        &object.key,
                        format!(
                            "{} has a {field}, and BIG-IP erases it when a REST change of the list does not send it: give its token in the same change, or use tmsh",
                            part.key
                        ),
                    ));
                }
                FieldState::Known { value, .. } => {
                    fields.insert(field.clone(), value.clone());
                }
                FieldState::Unset => {}
                _ => {
                    return Err(unsupported(
                        &object.key,
                        format!("{} {field} would be lost in a write of the list", part.key),
                    ));
                }
            }
        }
        entries.insert(&part.key, fields);
    }
    for op in parts.iter().filter(|op| op.target.kind == *kind) {
        match (&op.change, op.field.as_deref()) {
            (Change::Create(fields), _) => {
                entries.insert(&op.target, fields.clone());
            }
            (Change::Delete, _) => {
                entries.remove(&op.target);
            }
            (Change::Secret(_), Some(_)) => {}
            (Change::Set(value), Some(field)) => {
                entries
                    .entry(&op.target)
                    .or_default()
                    .insert(field.into(), value.clone());
            }
            (Change::Clear, Some(field)) => {
                entries.entry(&op.target).or_default().remove(field);
            }
            _ => {
                return Err(unsupported(
                    &object.key,
                    format!("{} takes a value or a clear", op.target),
                ));
            }
        }
    }
    let order = order_field(kind);
    in_places(&mut entries, order, parts);
    let mut list = Vec::new();
    for (key, fields) in entries {
        let place = match order.and_then(|field| fields.get(field)) {
            Some(Value::Integer(place)) => Some(*place),
            _ if order.is_some() => {
                return Err(unsupported(
                    &object.key,
                    format!("{key} has no place in the list"),
                ));
            }
            _ => None,
        };
        let mut body = Map::from_iter([("name".to_owned(), json!(key.name))]);
        for (field, value) in fields {
            if crate::codec::ssl::needless(kind, &field, &value) {
                continue;
            }
            let (word, value) = rest_field(kind, key, &field, &Change::Set(value))?;
            body.insert(word, value);
        }
        body.extend(tokens(parts, key)?);
        list.push((place, Json::Object(body)));
    }
    list.sort_by_key(|(place, _)| *place);
    Ok(list.into_iter().map(|(_, entry)| entry).collect())
}

/// Gives the entries the places from 0 without a gap, and puts each new entry
/// before the one that has its place. The device stores such a list as sent. In
/// a list with a place twice, it keeps the place of the first of the two.
fn in_places(
    entries: &mut BTreeMap<&ObjectRef, BTreeMap<Box<str>, Value>>,
    order: Option<&str>,
    parts: &[&Operation],
) {
    let Some(order) = order else { return };
    let created = |key: &ObjectRef| {
        parts
            .iter()
            .any(|op| op.target == *key && matches!(op.change, Change::Create(_)))
    };
    let mut places: Vec<(i64, ObjectRef)> = Vec::new();
    for (key, fields) in &*entries {
        // The caller refuses a list with an entry without a place.
        let Some(Value::Integer(place)) = fields.get(order) else {
            return;
        };
        places.push((*place, (*key).clone()));
    }
    places.sort();
    let (new, mut all): (Vec<_>, Vec<_>) = places.into_iter().partition(|(_, key)| created(key));
    for (place, key) in new {
        let at = usize::try_from(place).unwrap_or_default().min(all.len());
        all.insert(at, (place, key));
    }
    for (at, (_, key)) in all.iter().enumerate() {
        if let (Some(fields), Ok(at)) = (entries.get_mut(key), i64::try_from(at)) {
            fields.insert(order.into(), Value::Integer(at));
        }
    }
}

/// The entries that the steps write: those of the operations, or each one
/// for a write of the whole list.
pub(super) fn footprint(object: &Observation, parts: &[&Operation]) -> Vec<String> {
    let owner = object.key.name.as_deref().unwrap_or_default();
    let mut out = Vec::new();
    let mut add = |key: &ObjectRef| {
        let kind = key.kind.path();
        let word = kind.rsplit('/').next().unwrap_or_default();
        let write = format!("{owner}.{word}.{}", key.name.as_deref().unwrap_or_default());
        if !out.contains(&write) {
            out.push(write);
        }
    };
    for op in parts {
        if matches!(place(&object.key, &op.target.kind), Ok(Place::Inline(_)))
            && object.presence == Presence::Present
        {
            object
                .parts
                .values()
                .filter(|part| part.key.kind == op.target.kind)
                .for_each(|part| add(&part.key));
        }
        add(&op.target);
    }
    out
}
