// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The members of a pool in tmsh, and the members that BIG-IP makes from a
//! domain name, in the forms that 21.1.0.4 gives.

use std::fmt::Write as _;
use std::iter::Peekable;

use serde_json::{Map, Value, json};

use crate::{Member, Pool, State, plain, traffic};

fn is_made(member: &Member) -> bool {
    member
        .other
        .get("ephemeral")
        .is_some_and(|text| text == "true")
}

/// Makes a member for each address of each domain name. Without
/// `autopopulate`, it makes one. A made member goes with the one that has the
/// name, and takes its ratio.
pub(crate) fn make(state: &mut State, generation: u64) {
    for pool in state.pools.values_mut() {
        let old = std::mem::take(&mut pool.members);
        let (before, own): (Vec<_>, Vec<_>) =
            old.into_iter().partition(|(_, member)| is_made(member));
        for (name, mut member) in own {
            let fqdn = member.other.get("fqdn").cloned().unwrap_or_default();
            let Some(domain) = fqdn["tmName"].as_str() else {
                pool.members.insert(name, member);
                continue;
            };
            let populate = fqdn["autopopulate"].as_str().unwrap_or("disabled");
            let fqdn = json!({"tmName": domain, "autopopulate": populate});
            let other = |address: &str, ephemeral: &str, shown: &str| {
                traffic::fields(json!({
                    "address": address, "ephemeral": ephemeral, "fqdn": fqdn, "state": shown,
                }))
            };
            member.other.extend(other("any6", "false", "fqdn-up"));
            let addresses = state.dns.get(domain).map_or(&[][..], Vec::as_slice);
            let count = if populate == "enabled" { usize::MAX } else { 1 };
            let port = name.rsplit(':').next().unwrap_or_default();
            for address in addresses.iter().take(count) {
                let made_name = format!("/Common/_auto_{address}:{port}");
                let mut made = Member {
                    ratio: member.ratio,
                    session: "user-enabled".into(),
                    generation,
                    other: other(address, "true", "unchecked"),
                };
                if let Some((_, old)) = before.iter().find(|(name, _)| *name == made_name)
                    && old.ratio == made.ratio
                {
                    made.generation = old.generation;
                }
                pool.members.insert(made_name, made);
            }
            pool.members.insert(name, member);
        }
    }
}

/// The refusal of a write of a member that BIG-IP made.
pub(crate) fn refusal(
    pool: &Pool,
    name: &str,
    method: &str,
    member: Option<&str>,
) -> Option<(u16, String)> {
    let member = member?;
    pool.members.get(member).filter(|found| is_made(found))?;
    let text = if method == "DELETE" {
        format!("0107189b:3: Cannot delete ephemeral object: {name}: {member}.")
    } else {
        format!(
            "01071c39:3: Modify of ephemeral pool member (pool {name} member {member}) is not permitted."
        )
    };
    Some((400, text))
}

/// The lines of tmsh that only some members have.
pub(crate) fn text(member: &Member) -> String {
    let word = |value: &Value| value.as_str().unwrap_or("none").to_owned();
    // The catalogue does not describe this option.
    let delay = member.other.get("delayTimeout");
    let mut own = delay.map_or_else(String::new, |n| format!("            delay-timeout {n}\n"));
    if let Some(monitor) = member.other.get("monitor").and_then(Value::as_str) {
        let monitor = if monitor == plain::NO_MONITOR {
            "none"
        } else {
            monitor
        };
        let _ = writeln!(own, "            monitor {monitor}");
    }
    let Some(fqdn) = member.other.get("fqdn").filter(|fqdn| fqdn.is_object()) else {
        return own;
    };
    format!(
        "{own}            ephemeral {}\n            state {}\n            fqdn {{\n                autopopulate {}\n                name {}\n            }}\n",
        word(&member.other["ephemeral"]),
        word(&member.other["state"]),
        word(&fqdn["autopopulate"]),
        word(&fqdn["tmName"]),
    )
}

/// The entries of a block, to its end, as REST has them.
pub(crate) fn entries<'w>(words: &mut Peekable<impl Iterator<Item = &'w str>>) -> Value {
    let mut all = vec![];
    while let Some(name) = words.next().filter(|word| *word != "}") {
        words.next();
        let mut entry: Map<String, Value> = traffic::settings(words);
        if let Some(fqdn) = entry.get_mut("fqdn").and_then(Value::as_object_mut)
            && let Some(domain) = fqdn.remove("name")
        {
            fqdn.insert("tmName".into(), domain);
        }
        entry.insert("name".into(), json!(name));
        all.push(Value::Object(entry));
    }
    Value::Array(all)
}

/// `modify ltm pool NAME members VERB { … }`, as the writes that REST has for it.
pub(crate) fn line(
    state: &mut State,
    folder: &str,
    pool: &str,
    words: &[&str],
) -> Result<(), String> {
    let full = if pool.starts_with('/') {
        pool.to_owned()
    } else {
        format!("{folder}/{pool}")
    };
    let [verb, "{", inside @ ..] = words else {
        return Err(format!(
            "Syntax Error: the fixture does not model {words:?}"
        ));
    };
    let path = format!("/mgmt/tm/ltm/pool/{}/members", full.replace('/', "~"));
    let of = |name: &Value| {
        let name = name.as_str().unwrap_or_default();
        format!("{path}/{}", name.replace('/', "~"))
    };
    let mut words = inside.iter().copied().peekable();
    let writes: Vec<(&str, String, Value)> = match *verb {
        "delete" => words
            .take_while(|word| *word != "}")
            .map(|name| ("DELETE", of(&json!(name)), Value::Null))
            .collect(),
        "add" | "modify" => {
            let entries = entries(&mut words);
            let entries = entries.as_array().cloned().unwrap_or_default();
            let write = |entry: Value| match *verb {
                "add" => ("POST", path.clone(), entry),
                _ => ("PATCH", of(&entry["name"]), entry),
            };
            entries.into_iter().map(write).collect()
        }
        _ => {
            return Err(format!("Syntax Error: \"{verb}\" is not in the fixture"));
        }
    };
    for (method, path, body) in writes {
        state
            .apply(method, &path, &body)
            .map_err(|(_, message)| message)?;
    }
    Ok(())
}
