// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The plain options of a pool and of a virtual server, in REST and in tmsh.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::iter::Peekable;

use bigip_conf_tree::{objects, tmsh};
use bigip_transport::TmshReply;
use serde_json::{Map, Value, json};

use crate::{Device, Pool, State};

/// The refusal of a commit that deletes a pool of a virtual server.
pub(crate) fn pool_in_use(state: &State, before: &BTreeMap<String, Pool>) -> Option<String> {
    state.virtual_fields.iter().find_map(|(server, fields)| {
        let pool = fields.get("pool")?.as_str()?;
        (before.contains_key(pool) && !state.pools.contains_key(pool)).then(|| {
            format!("01070265:3: The Pool ({pool}) cannot be deleted because it is in use by a Virtual Server ({server}).")
        })
    })
}

/// The options that a device shows for a pool with none set.
pub(crate) fn pool_defaults() -> Value {
    json!({
        "allowNat": "yes", "allowSnat": "yes", "ignorePersistedWeight": "disabled",
        "ipTosToClient": "pass-through", "ipTosToServer": "pass-through",
        "linkQosToClient": "pass-through", "linkQosToServer": "pass-through",
        "minActiveMembers": 0, "minUpMembers": 0, "minUpMembersAction": "failover",
        "minUpMembersChecking": "disabled", "queueDepthLimit": 0,
        "queueOnConnectionLimit": "disabled", "queueTimeLimit": 0, "reselectTries": 0,
        "serviceDownAction": "none", "slowRampTime": 10,
    })
}

/// The options that a device shows for a virtual server with none set.
pub(crate) fn virtual_defaults() -> Value {
    json!({
        "acmev2Challenge": "disabled", "addressStatus": "yes", "autoLasthop": "default",
        "cmpEnabled": "yes", "connectionLimit": 0, "evictionProtected": "disabled",
        "gtmScore": 0, "mask": "255.255.255.255", "mirror": "disabled", "nat64": "disabled",
        "rateLimit": "disabled", "rateLimitDstMask": 0, "rateLimitMode": "object",
        "rateLimitSrcMask": 0, "serversslUseSni": "disabled",
        "serviceDownImmediateAction": "none", "source": "0.0.0.0/0", "sourcePort": "preserve",
        "translateAddress": "enabled", "translatePort": "enabled",
        "creationTime": "2026-12-23T19:15:25Z", "lastModifiedTime": "2026-12-23T19:15:25Z",
        "synCookieStatus": "not-activated", "vsIndex": 26,
    })
}

/// The properties that tmsh lists and does not take.
const READ_ONLY: [&str; 7] = [
    "partition",
    "creation-time",
    "inherit-ca-certkeychain",
    "inherit-certkeychain",
    "last-modified-time",
    "syn-cookie-status",
    "vs-index",
];

/// The first read-only property that a `create` or a `modify` gives to the
/// object itself.
pub(crate) fn read_only<'w>(words: &[&'w str]) -> Option<&'w str> {
    if !matches!(words, ["create" | "modify", ..]) {
        return None;
    }
    let mut depth = 0;
    words.iter().copied().find(|word| {
        match *word {
            "{" => depth += 1,
            "}" => depth -= 1,
            _ => {}
        }
        depth == 1 && READ_ONLY.contains(word)
    })
}

/// The text of a `list`, with the partition in each object that has one. A tmsh
/// script has its options after the code.
pub(crate) fn with_partition(text: &str) -> String {
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        out.push_str(line);
        let header = line.strip_suffix(" {\n").filter(|_| !line.starts_with(' '));
        let name = header.and_then(|header| header.rsplit(' ').next());
        let Some((partition, _)) = name.and_then(|name| name.split_once('/')) else {
            continue;
        };
        let partition = format!("    partition {partition}\n");
        if line.starts_with("cli script ") {
            let inside = text.strip_suffix("}\n").unwrap_or(text);
            return format!("{inside}{partition}}}\n");
        }
        out.push_str(&partition);
    }
    out
}

/// The options that a device takes from the destination of a new virtual server.
/// A later change of the destination leaves them.
pub(crate) fn from_destination(body: &Value) -> Map<String, Value> {
    let destination = body["destination"].as_str().unwrap_or_default();
    let last = destination.rsplit('/').next().unwrap_or_default();
    let v6 = last.matches(':').count() > 1;
    let (address, port) = last
        .rsplit_once(if v6 { '.' } else { ':' })
        .unwrap_or((last, ""));
    let every = matches!(address, "0.0.0.0" | "::");
    let host = if v6 {
        "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff"
    } else {
        "255.255.255.255"
    };
    let mask = match body["mask"].as_str() {
        _ if every => {
            if v6 {
                "any6"
            } else {
                "any"
            }
        }
        Some(mask) => mask,
        None => host,
    };
    let word = |on: bool| if on { "enabled" } else { "disabled" };
    let routes = body["ipForward"] == true;
    fields(json!({
        "mask": mask,
        "source": if v6 { "::/0" } else { "0.0.0.0/0" },
        "translateAddress": word(mask == host && !routes),
        "translatePort": word(!matches!(port, "0" | "any") && !routes),
    }))
}

pub(crate) fn fields(object: Value) -> Map<String, Value> {
    match object {
        Value::Object(fields) => fields,
        _ => Map::new(),
    }
}

/// Keeps the options of a write. The device leaves out a reference that is
/// `none`, and gives the word of an action.
pub(crate) fn keep(options: &mut Map<String, Value>, body: &Value) {
    for (field, value) in body.as_object().into_iter().flatten() {
        match field.as_str() {
            "name" | "partition" | "subPath" | "profiles" | "policies" | "members"
            | "destination" | "enabled" | "disabled" | "loadBalancingMode" | "monitor" => {}
            _ if value == "none" && !field.ends_with("Action") => {
                options.remove(field);
            }
            _ => {
                let mut value = value.clone();
                if value["pool"] == "none" {
                    value.as_object_mut().map(|all| all.remove("pool"));
                }
                options.insert(field.clone(), value);
            }
        }
    }
}

/// `slowRampTime` for `slow-ramp-time`.
pub(crate) fn rest_name(tmsh: &str) -> String {
    let mut parts = tmsh.split('-');
    let mut name = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (first, rest) = part.split_at(1.min(part.len()));
        name.push_str(&first.to_uppercase());
        name.push_str(rest);
    }
    name
}

pub(crate) fn tmsh_name(rest: &str) -> String {
    let mut name = String::new();
    for c in rest.chars() {
        if c.is_uppercase() {
            name.push('-');
        }
        name.extend(c.to_lowercase());
    }
    name
}

/// The settings of an object in tmsh, for each option that is not a structure.
/// In the root folder, tmsh writes a name relative to `/`.
pub(crate) fn text(object: &Value) -> String {
    let mut text = String::new();
    for (field, value) in object.as_object().into_iter().flatten() {
        let name = tmsh_name(field);
        let _ = match value {
            _ if matches!(
                &**field,
                "kind" | "name" | "partition" | "fullPath" | "generation"
            ) =>
            {
                Ok(())
            }
            Value::Bool(true) => writeln!(text, "    {name}"),
            Value::Number(number) => writeln!(text, "    {name} {number}"),
            Value::String(word) => {
                let word = word.strip_prefix('/').unwrap_or(word);
                writeln!(text, "    {name} {}", objects::quote(word))
            }
            _ => Ok(()),
        };
    }
    text
}

/// Whether the line gives settings of the object itself, not of its entries.
pub(crate) fn whole(line: &str, verb: &str) -> bool {
    let word = tmsh::words(line).get(4).cloned();
    matches!(verb, "create" | "delete") || verb == "modify" && word.as_deref() == Some("{")
}

/// The words that take no value.
const BARE: [&str; 9] = [
    "dhcp-relay",
    "disabled",
    "enabled",
    "internal",
    "ip-forward",
    "l2-forward",
    "reject",
    "vlans-disabled",
    "vlans-enabled",
];

/// The entries of a list such as `add { /P/a { } /P/b { context all } }`, after its
/// verb. A delete gives only names.
fn entries<'w>(words: &mut Peekable<impl Iterator<Item = &'w str>>) -> Vec<Value> {
    let mut all = Vec::new();
    words.next_if_eq(&"{");
    while let Some(name) = words.next().filter(|word| *word != "}") {
        let mut entry = Map::new();
        if words.next_if_eq(&"{").is_some() {
            entry = settings(words);
        }
        entry.insert("name".into(), json!(name));
        all.push(Value::Object(entry));
    }
    all
}

/// The LTM policies of a virtual server.
pub(crate) fn policies(fields: &mut Map<String, Value>) -> &mut Vec<Value> {
    let empty = || json!({"link": "x", "isSubcollection": true, "items": []});
    let list = fields.entry("policiesReference").or_insert_with(empty);
    list["items"].as_array_mut().expect("a list")
}

pub(crate) fn attach(all: &mut Vec<Value>, name: &str) -> Result<(), String> {
    if all.iter().any(|item| item["fullPath"] == name) {
        return Err(format!("01020066:3: the policy {name} is there already"));
    }
    let (partition, short) = name[1..].split_once('/').unwrap_or(("Common", name));
    all.push(json!({"name": short, "partition": partition, "fullPath": name}));
    Ok(())
}

pub(crate) fn detach(all: &mut Vec<Value>, name: &str) -> Result<(), String> {
    let before = all.len();
    all.retain(|item| item["fullPath"] != name);
    if all.len() == before {
        return Err(format!("01020036:3: the policy {name} was not found"));
    }
    Ok(())
}

/// The line `modify ltm virtual NAME policies add { ... }`, or its `delete`.
pub(crate) fn policy_line(state: &mut State, name: &str, words: &[&str]) -> Result<(), String> {
    if !state.virtuals.contains_key(name) {
        return Err(format!("01020036:3: {name} was not found"));
    }
    let all = policies(state.virtual_fields.entry(name.into()).or_default());
    for entry in entries(&mut words[1..].iter().copied().peekable()) {
        let policy = entry["name"].as_str().unwrap_or_default();
        match words[0] {
            "add" => attach(all, policy)?,
            "delete" => detach(all, policy)?,
            verb => return Err(format!("Syntax Error: {verb}")),
        }
    }
    state.generation += 1;
    Ok(())
}

/// `profiles add { … }` or `profiles delete { … }`, as the writes of REST.
pub(crate) fn profile_line(state: &mut State, name: &str, rest: &[&str]) -> Result<(), String> {
    let [verb, rest @ ..] = rest else {
        return Err("Syntax Error: profiles needs a verb".into());
    };
    let server = name.replace('/', "~");
    let generation = state.generation + 1;
    for entry in entries(&mut rest.iter().copied().peekable()) {
        let profile = entry["name"].as_str().unwrap_or_default().replace('/', "~");
        let (method, tail) = match *verb {
            "add" => ("POST", format!("{server}/profiles")),
            "modify" => ("PATCH", format!("{server}/profiles/{profile}")),
            _ => ("DELETE", format!("{server}/profiles/{profile}")),
        };
        state
            .apply_virtual(method, &tail, &entry, generation)
            .map_err(|(_, refusal)| refusal)?;
    }
    Ok(())
}

/// The settings of one block, to its end.
pub(crate) fn settings<'w>(
    words: &mut Peekable<impl Iterator<Item = &'w str>>,
) -> Map<String, Value> {
    let mut all = Map::new();
    while let Some(name) = words.next().filter(|word| *word != "}") {
        if name == "members" {
            if words.next_if_eq(&"none").is_some() {
                continue;
            }
            // `members add { NAME { … } }`
            words.by_ref().take(2).for_each(drop);
            all.insert(name.into(), crate::members::entries(words));
            continue;
        }
        let value = if BARE.contains(&name) {
            json!(true)
        } else if matches!(name, "policies" | "profiles") && words.next_if_eq(&"add").is_some() {
            Value::Array(entries(words))
        } else {
            match words.next().unwrap_or_default() {
                "{" => Value::Object(settings(words)),
                word => word
                    .parse::<i64>()
                    .map_or_else(|_| json!(word), |n| json!(n)),
            }
        };
        all.insert(rest_name(name), value);
    }
    all
}

/// One `create`, `modify` or `delete` line, as the write that REST has for it.
pub(crate) fn line(
    state: &mut State,
    line: &str,
    verb: &str,
    kind: &str,
    name: &str,
) -> Result<(), String> {
    let words = tmsh::words(line);
    let mut body = json!({});
    if verb != "delete" {
        let inside = words.get(5..words.len() - 1).unwrap_or_default();
        body = Value::Object(settings(&mut inside.iter().map(String::as_str).peekable()));
    }
    let (method, path) = match verb {
        "create" => {
            let (partition, short) = name[1..].split_once('/').unwrap_or(("Common", name));
            body["partition"] = json!(partition);
            body["name"] = json!(short);
            ("POST", format!("/mgmt/tm/ltm/{kind}"))
        }
        verb => {
            let method = if verb == "delete" { "DELETE" } else { "PATCH" };
            let path = format!("/mgmt/tm/ltm/{kind}/{}", name.replace('/', "~"));
            (method, path)
        }
    };
    let applied = state.apply(method, &path, &body);
    applied.map(|_| ()).map_err(|(_, message)| message)
}

impl Device {
    /// The tmsh text of one virtual server.
    pub(crate) fn tmsh_virtual(&self, name: &str) -> TmshReply {
        let Some(mut object) = self.state().virtual_json(name) else {
            return TmshReply {
                stdout: String::new(),
                stderr: format!("01020036:3: The requested Virtual Server ({name}) was not found."),
                exit: Some(1),
            };
        };
        let mut blocks = String::new();
        let snat = object["sourceAddressTranslation"].take();
        if let Some(kind) = snat["type"].as_str() {
            let pool = snat["pool"].as_str().map_or("none", |pool| &pool[1..]);
            let _ = writeln!(
                blocks,
                "    source-address-translation {{\n        pool {pool}\n        type {kind}\n    }}"
            );
        }
        let attached = object["policiesReference"]["items"].take();
        if let Some(all) = attached.as_array().filter(|all| !all.is_empty()) {
            blocks.push_str("    policies {\n");
            for item in all {
                let policy = item["fullPath"].as_str().unwrap_or_default();
                let _ = writeln!(blocks, "        {} {{ }}", policy.trim_start_matches('/'));
            }
            blocks.push_str("    }\n");
        }
        let mut items = object["profilesReference"]["items"].take();
        // In the root folder, tmsh does not find its hidden profile.
        if object["acmev2Challenge"] == "enabled" {
            object["acmev2Challenge"] = json!("disabled");
            let hidden = json!({"fullPath": "/Common/acme-http01", "context": "clientside"});
            items = json!(
                [hidden]
                    .into_iter()
                    .chain(items.as_array().into_iter().flatten().cloned())
                    .collect::<Vec<_>>()
            );
        }
        let any = items.as_array().is_some_and(|items| !items.is_empty());
        if any {
            blocks.push_str("    profiles {\n");
        }
        for item in items.as_array().into_iter().flatten() {
            let profile = item["fullPath"].as_str().unwrap_or_default();
            let context = item["context"].as_str().unwrap_or("all");
            let profile = profile.trim_start_matches('/');
            let _ = writeln!(
                blocks,
                "        {profile} {{\n            context {context}\n        }}"
            );
        }
        if any {
            blocks.push_str("    }\n");
        }
        TmshReply {
            stdout: format!(
                "ltm virtual {} {{\n{}{blocks}}}\n",
                &name[1..],
                text(&object)
            ),
            stderr: String::new(),
            exit: Some(0),
        }
    }
}
