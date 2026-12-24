// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The DNS module: wide IPs and pools of type A, in the REST form that
//! 21.1.0.4 gives. A wide IP holds its pools inline, each with its order.
//! iRules, nodes, TCP monitors and profiles use the same store, because each one
//! is a plain object.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::plain;

pub(crate) mod tmsh;

/// The kinds that the fixture keeps, by their REST path.
pub const KINDS: [&str; 17] = [
    "gtm/wideip/a",
    "gtm/pool/a",
    "gtm/server",
    "gtm/rule",
    "ltm/rule",
    "ltm/node",
    "ltm/monitor/tcp",
    "ltm/profile/http",
    "ltm/profile/client-ssl",
    "ltm/profile/server-ssl",
    "ltm/auth/radius-server",
    "ltm/cipher/rule",
    "ltm/cipher/group",
    "net/port-list",
    "net/self",
    "net/vlan",
    "cli/script",
];

/// The objects of each kind, by full path, in the REST form.
pub type Objects = BTreeMap<String, BTreeMap<String, Value>>;

/// The REST form of a new object of `kind` at `full_path`.
#[must_use]
pub fn object(kind: &str, full_path: &str, generation: u64, fields: &Value) -> Value {
    let rest = full_path.trim_start_matches('/');
    let (partition, name) = rest.split_once('/').unwrap_or(("Common", rest));
    let mut object = json!({
        "kind": format!("tm:{}:{}state", kind.replace('/', ":"), kind.rsplit('/').next().unwrap_or(kind)),
        "name": name,
        "partition": partition,
        "fullPath": full_path,
        "generation": generation,
    });
    if kind.starts_with("gtm/") {
        object["enabled"] = json!(true);
    }
    if let (Some(object), Some(fields)) = (object.as_object_mut(), fields.as_object()) {
        for (field, value) in fields {
            if !matches!(field.as_str(), "name" | "partition" | "fullPath") {
                object.insert(field.clone(), value.clone());
            }
        }
    }
    object
}

/// The entries of an object that REST has in a subcollection: the segment of
/// the route, the word in the body of a create, and the kind of an entry.
fn entries(kind: &str) -> &'static [(&'static str, &'static str, &'static str)] {
    match kind {
        "gtm/server" => &[
            ("devices", "devices", "tm:gtm:server:devices:devicesstate"),
            (
                "virtual-servers",
                "virtualServers",
                "tm:gtm:server:virtual-servers:virtual-serversstate",
            ),
        ],
        "gtm/pool/a" => &[("members", "members", "tm:gtm:pool:a:members:membersstate")],
        _ => &[],
    }
}

/// Refuses a new server outside `/Common` or without a device address (LAB-81).
fn server_is_complete(full_path: &str, body: &Value) -> Result<(), (u16, String)> {
    if !full_path.starts_with("/Common/") {
        return Err((
            400,
            format!("0107141a:3: The server ({full_path}) must be in /Common."),
        ));
    }
    let devices = body["devices"].as_array().map_or(&[][..], Vec::as_slice);
    let has_address = |device: &Value| {
        device["addresses"]
            .as_array()
            .is_some_and(|all| !all.is_empty())
    };
    if devices.is_empty() || !devices.iter().all(has_address) {
        return Err((
            400,
            format!("The server ({full_path}) needs a device with an address."),
        ));
    }
    Ok(())
}

/// The expanded reply of an object. That of a server has the addresses of its
/// devices in one list, and not in the devices (LAB-81).
fn expanded(object: &Value) -> Value {
    let mut server = object.clone();
    let mut all = Vec::new();
    for device in server
        .pointer_mut("/devicesReference/items")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let addresses = device.as_object_mut().and_then(|d| d.remove("addresses"));
        for address in addresses.iter().filter_map(Value::as_array).flatten() {
            all.push(json!({
                "name": address["name"],
                "deviceName": device["name"],
                "translation": address.get("translation").cloned().unwrap_or(json!("none")),
            }));
        }
    }
    if !all.is_empty() {
        server["addresses"] = json!(all);
    }
    server
}

fn entry(state: &str, body: &Value) -> Value {
    let mut entry = body.clone();
    if let Some(entry) = entry.as_object_mut() {
        // The device gives each member its limits, which the catalogue does not
        // describe.
        if state.starts_with("tm:gtm:pool:") {
            for limit in ["limitMaxBps", "limitMaxConnections", "limitMaxPps"] {
                entry.entry(limit).or_insert(json!(0));
                let status = entry.entry(format!("{limit}Status"));
                status.or_insert(json!("disabled"));
            }
            entry.entry("monitor").or_insert(json!("default"));
            plain::name_no_monitor(entry);
        }
        entry.insert("kind".into(), json!(state));
        entry.insert("fullPath".into(), body["name"].clone());
        if entry.get("disabled") != Some(&json!(true)) {
            entry.insert("enabled".into(), json!(true));
        }
    }
    entry
}

/// Refuses a pool member that no server of the device has.
fn member_exists(objects: &Objects, body: &Value) -> Result<(), (u16, String)> {
    let name = body["name"].as_str().unwrap_or_default();
    let known = objects
        .get("gtm/server")
        .into_iter()
        .flatten()
        .any(|(server, object)| {
            object["virtualServersReference"]["items"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|entry| {
                    entry["name"]
                        .as_str()
                        .is_some_and(|e| format!("{server}:{e}") == name)
                })
        });
    known.then_some(()).ok_or_else(|| {
        (
            400,
            format!("01020036:3: The requested GTM pool member ({name}) has no virtual server."),
        )
    })
}

/// A write of one entry in a subcollection.
fn apply_entry(
    objects: &mut Objects,
    method: &str,
    (kind, owner, tail): (&str, &str, &str),
    body: &Value,
    generation: u64,
) -> Option<Result<Value, (u16, String)>> {
    let (name, word, state) = entries(kind).iter().find_map(|(segment, word, state)| {
        let name = tail.strip_prefix(segment)?;
        Some((name.trim_start_matches('/'), word, state))
    })?;
    if method == "POST"
        && kind != "gtm/server"
        && let Err(refused) = member_exists(objects, body)
    {
        return Some(Err(refused));
    }
    let Some(object) = objects.get_mut(kind).and_then(|of| of.get_mut(owner)) else {
        return Some(Err((404, format!("{owner} was not found"))));
    };
    let reference = &mut object[format!("{word}Reference")];
    if reference["items"].is_null() {
        *reference = json!({"isSubcollection": true, "items": []});
    }
    let items = reference["items"].as_array_mut()?;
    let name = super::path_name(name);
    let at = items.iter().position(|item| {
        item["name"]
            == if method == "POST" {
                body["name"].clone()
            } else {
                json!(name)
            }
    });
    let answer = match (method, at) {
        ("POST", Some(_)) => Err((409, format!("01020066:3: {} already exists", body["name"]))),
        ("POST", None) => {
            // A new member on a taken place gets it, and the others move up.
            let at = if kind == "gtm/pool/a" { 0 } else { items.len() };
            items.insert(at, entry(state, body));
            Ok(json!({}))
        }
        ("DELETE", Some(at)) => {
            items.remove(at);
            Ok(json!({}))
        }
        ("PATCH", Some(at)) => {
            for (field, value) in body.as_object().into_iter().flatten() {
                items[at][field] = value.clone();
            }
            if let Some(item) = items[at].as_object_mut().filter(|_| kind == "gtm/pool/a") {
                plain::name_no_monitor(item);
            }
            Ok(json!({}))
        }
        (_, None) => Err((404, format!("01020036:3: {name} was not found"))),
        _ => Err((405, format!("{method} is not allowed on an entry"))),
    };
    if answer.is_ok() {
        object["generation"] = json!(generation);
    }
    Some(answer)
}

/// The kind and the full path of a REST route under `/mgmt/tm/`, or the
/// kind alone for a collection.
#[must_use]
pub fn route(route: &str) -> Option<(&'static str, Option<String>)> {
    let rest = route.strip_prefix("/mgmt/tm/")?;
    KINDS.iter().find_map(|kind| {
        let tail = rest.strip_prefix(kind)?;
        match tail.strip_prefix('/') {
            Some(name) if !name.is_empty() => Some((*kind, Some(super::path_name(name)))),
            _ if tail.is_empty() => Some((*kind, None)),
            _ => None,
        }
    })
}

/// A write to a GTM object.
///
/// # Errors
/// The status and the text of a refusal.
pub fn apply(
    objects: &mut Objects,
    method: &str,
    route: &str,
    body: &Value,
    generation: u64,
) -> Option<Result<Value, (u16, String)>> {
    let answer = write(objects, method, route, body, generation);
    if method != "DELETE" && matches!(answer, Some(Ok(_))) {
        close_gaps(objects);
    }
    answer
}

/// Gives the members of each pool and the pools of each wide IP the places from
/// 0 without a gap, as the device does when it gets a new one (LAB-96). A delete
/// alone leaves the gap.
fn close_gaps(objects: &mut Objects) {
    for (kind, list, place) in [
        ("gtm/pool/a", "/membersReference/items", "memberOrder"),
        ("gtm/wideip/a", "/pools", "order"),
    ] {
        for object in objects
            .get_mut(kind)
            .into_iter()
            .flat_map(BTreeMap::values_mut)
        {
            let Some(items) = object.pointer_mut(list).and_then(Value::as_array_mut) else {
                continue;
            };
            if items.iter().all(|item| item[place].is_u64()) {
                items.sort_by_key(|item| item[place].as_u64());
                for (at, item) in items.iter_mut().enumerate() {
                    item[place] = json!(at);
                }
            }
        }
    }
}

fn write(
    objects: &mut Objects,
    method: &str,
    route: &str,
    body: &Value,
    generation: u64,
) -> Option<Result<Value, (u16, String)>> {
    let (kind, name) = self::route(route)?;
    if let Some((owner, tail)) = name.as_deref().and_then(|_| {
        let rest = route.strip_prefix("/mgmt/tm/")?.strip_prefix(kind)?;
        rest.trim_start_matches('/').split_once('/')
    }) {
        let owner = super::path_name(owner);
        return apply_entry(objects, method, (kind, &owner, tail), body, generation);
    }
    if let ("POST", "gtm/pool/a") = (method, kind) {
        for member in body["members"].as_array().into_iter().flatten() {
            if let Err(refused) = member_exists(objects, member) {
                return Some(Err(refused));
            }
        }
    }
    let of_kind = objects.entry(kind.into()).or_default();
    Some(match (method, name) {
        ("POST", None) => {
            let full_path = body["fullPath"].as_str().map_or_else(
                || {
                    format!(
                        "/{}/{}",
                        body["partition"].as_str().unwrap_or("Common"),
                        body["name"].as_str().unwrap_or_default()
                    )
                },
                str::to_owned,
            );
            if of_kind.contains_key(&full_path) {
                return Some(Err((409, format!("{full_path} already exists"))));
            }
            if kind == "gtm/server"
                && let Err(refused) = server_is_complete(&full_path, body)
            {
                return Some(Err(refused));
            }
            if let Some(text) = plain::refused_options(kind, body) {
                return Some(Err((400, format!("\"{text}\" unexpected argument"))));
            }
            let mut created = object(kind, &full_path, generation, body);
            for (_, word, state) in entries(kind) {
                let items: Vec<Value> = body[word]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|item| entry(state, item))
                    .collect();
                created[format!("{word}Reference")] =
                    json!({"isSubcollection": true, "items": items});
                if let Some(created) = created.as_object_mut() {
                    created.remove(*word);
                }
            }
            plain::defaults(kind, &mut created);
            of_kind.insert(full_path, created.clone());
            Ok(created)
        }
        ("PATCH" | "PUT", Some(_)) if plain::refuses_code(kind, body) => Err((
            400,
            "\"proc\" may not be specified in the context of the \"modify\" command".into(),
        )),
        ("PATCH" | "PUT", Some(name)) => match of_kind.get_mut(&name) {
            Some(current) => {
                if let (Some(current), Some(fields)) = (current.as_object_mut(), body.as_object()) {
                    // BIG-IP erases code that the request leaves out.
                    if matches!(kind, "ltm/rule" | "cli/script")
                        && !fields.contains_key("apiAnonymous")
                    {
                        current.remove("apiAnonymous");
                    }
                    for (field, value) in fields {
                        plain::update(current, field, value);
                    }
                    // The device shows one of the pair, with the value true.
                    for (field, other) in [("enabled", "disabled"), ("disabled", "enabled")] {
                        if fields.get(field) == Some(&json!(true)) {
                            current.remove(other);
                        }
                    }
                    for field in ["enabled", "disabled"] {
                        if current.get(field) == Some(&json!(false)) {
                            current.remove(field);
                        }
                    }
                    current.insert("generation".into(), json!(generation));
                }
                plain::defaults(kind, current);
                Ok(current.clone())
            }
            None => Err((404, format!("{name} was not found"))),
        },
        ("DELETE", Some(name)) => match of_kind.remove(&name) {
            Some(_) => Ok(json!({})),
            None => Err((404, format!("{name} was not found"))),
        },
        _ => Err((405, format!("{method} is not allowed on {route}"))),
    })
}

/// A read of a GTM object or collection.
#[must_use]
pub fn get(objects: &Objects, route: &str) -> Option<Result<Value, (u16, String)>> {
    let (kind, name) = self::route(route)?;
    let of_kind = objects.get(kind);
    Some(match name {
        None => Ok(json!({
            "kind": format!("tm:{}:{}collectionstate", kind.replace('/', ":"), kind.rsplit('/').next().unwrap_or(kind)),
            "items": of_kind.map_or_else(Vec::new, |o| o.values().map(expanded).collect::<Vec<_>>()),
        })),
        Some(name) => of_kind
            .and_then(|o| o.get(&name))
            .map(expanded)
            .ok_or_else(|| (404, format!("{name} was not found"))),
    })
}
