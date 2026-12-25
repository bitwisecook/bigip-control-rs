// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The names of entries that a device writes again in its own form. A data group
//! of addresses keeps `192.0.2.7` as `192.0.2.7/32` (LAB-124). An entry with
//! another form of the name is never found again: a second plan adds it one more
//! time, and a revert leaves it.

use std::collections::BTreeMap;
use std::net::IpAddr;

use bigip_call::Class;
use bigip_conf_tree::objects::port_number;
use bigip_object::name::split_port;
use bigip_object::{Kind, ObjectRef, Observation, Presence, Value};

use crate::baseline::network_objects::{canonical_address, canonical_prefix, network};
use crate::rule_text::prefix;
use crate::{Change, Desired, Edit, Plan, blocker, root};

const RECORDS: &str = "ltm/data-group/internal/records";
const MEMBERS: &str = "ltm/pool/members";

/// Checks the name of a record of an internal data group of this type.
///
/// # Errors
/// What the name needs, as the end of a sentence that starts with the name.
pub fn check_record(group_type: &str, name: &str) -> Result<(), String> {
    match group_type {
        "ip" => check_address(name),
        "integer" => check_integer(name),
        _ => Ok(()),
    }
}

fn check_address(name: &str) -> Result<(), String> {
    // The device keeps the network of all addresses without its prefix.
    match name {
        "0.0.0.0" | "0.0.0.0/32" | "::" | "::/128" => return Ok(()),
        "0.0.0.0/0" | "default" => return Err("needs the form 0.0.0.0".into()),
        "::/0" | "default-inet6" => return Err("needs the form ::".into()),
        _ => {}
    }
    let host = name.split(['/', '%']).next().unwrap_or_default();
    if host.parse::<IpAddr>().is_ok_and(|ip| ip.is_unspecified()) {
        return Err("has a form that no device has shown to keep".into());
    }
    if !name.contains('/') {
        return Err(match canonical_address(name) {
            Some(short) => {
                let length = if short.contains(':') { 128 } else { 32 };
                format!("needs its prefix length, such as {short}/{length}")
            }
            None => "needs an IP address and its prefix length".into(),
        });
    }
    match canonical_prefix(name) {
        None => Err("needs an IP address and its prefix length".into()),
        Some(short) if !network(&short) => Err("has address bits outside its prefix".into()),
        Some(short) if short != name => Err(format!("needs the form {short}")),
        Some(_) => Ok(()),
    }
}

fn check_integer(name: &str) -> Result<(), String> {
    match name.parse::<i64>() {
        Ok(number) if number.to_string() == name => Ok(()),
        Ok(number) => Err(format!("needs the form {number}")),
        Err(_) => Err("needs a whole number".into()),
    }
}

/// A name or a destination with its port as the device writes it, or `None` if
/// it has that form.
fn with_plain_port(text: &str) -> Option<String> {
    let named = port_number(text);
    let (host, port) = split_port(&named)?;
    // The device reads `0443` as octal, which is port 291.
    let port: u16 = port.parse().ok()?;
    let separator = &named[host.len()..=host.len()];
    let plain = format!("{host}{separator}{port}");
    (plain != text).then_some(plain)
}

/// A destination with its service as a number, such as `192.0.2.1:443`.
#[must_use]
pub fn with_port_number(destination: &str) -> String {
    port_number(destination)
}

/// Checks the port in the name of a pool member. The device writes a service as
/// its number, and keeps the address as it is written (LAB-124).
fn check_member(name: &str) -> Result<(), String> {
    if let Some(plain) = with_plain_port(name) {
        return Err(format!("needs the form {plain}"));
    }
    match split_port(name) {
        Some((_, port)) if port.parse::<u16>().is_err() => Err("needs its port as a number".into()),
        _ => Ok(()),
    }
}

/// Whether this is the name of a URL of a WAF policy, such as `https:/login`.
fn is_url(name: &str) -> bool {
    has_protocol(name, &["http", "https"])
}

fn has_protocol(name: &str, protocols: &[&str]) -> bool {
    name.split_once(':')
        .is_some_and(|(protocol, path)| protocols.contains(&protocol) && !path.is_empty())
}

/// Checks the name of a new part of a WAF policy that has more than one value.
/// The service gets the values apart, and refuses a wrong one only when it is
/// written.
fn check_waf_part(kind: &str, name: &str) -> Result<(), String> {
    let pair = |separator: char| {
        name.split_once(separator)
            .is_some_and(|(one, other)| !one.is_empty() && !other.is_empty())
    };
    let words: Vec<&str> = name.split(' ').collect();
    let is_flow = |words: &[&str]| {
        matches!(words, [from, to, method]
            if (*from == "-" || is_url(from)) && is_url(to) && !method.is_empty())
    };
    let (right, form) = match kind {
        "asm/policy/url" => (is_url(name), "http:/path or https:/path"),
        "asm/policy/websocket-url" => (has_protocol(name, &["ws", "wss"]), "ws:/path or wss:/path"),
        // The protection that the service makes for the other login pages.
        "asm/policy/brute-force" if name == "default" => return Ok(()),
        "asm/policy/login-page" | "asm/policy/brute-force" => {
            (is_url(name), "http:/path or https:/path")
        }
        "asm/policy/csrf-url" => (
            pair(':') && !name.starts_with('/'),
            "METHOD:/path, such as POST:/path",
        ),
        "asm/policy/microservice" => (pair(':'), "host:/path, such as svc.example:/api/*"),
        "asm/policy/navigation-parameter" => (pair(':'), "/path:parameter"),
        "asm/policy/url-parameter" => (
            pair(' ') && is_url(words[0]),
            "URL parameter, such as https:/path user",
        ),
        "asm/policy/flow" => (
            is_flow(&words),
            "FROM TO METHOD, such as https:/from https:/to GET, with - for an entry point",
        ),
        "asm/policy/flow-parameter" => (
            words.len() > 3 && is_flow(&words[..3]) && !words[3].is_empty(),
            "FROM TO METHOD parameter, such as https:/from https:/to GET user",
        ),
        _ => return Ok(()),
    };
    if right {
        Ok(())
    } else {
        Err(format!("needs the form {form}"))
    }
}

/// Refuses a new part of a WAF policy with a name of another form.
fn check_waf_parts(plan: &mut Plan) {
    let mut blockers = Vec::new();
    for op in &plan.operations {
        let (Change::Create(_), Some(name)) = (&op.change, op.target.name.as_deref()) else {
            continue;
        };
        if let Err(need) = check_waf_part(&op.target.kind.path(), name) {
            blockers.push(blocker(
                Class::Invalid,
                "bigip.preview.path",
                format!("{} {need}", op.target),
                &op.target,
            ));
        }
    }
    plan.blockers.extend(blockers);
}

/// The member that has the same address and port under another name.
fn same_member<'a>(owner: &'a Observation, name: &str) -> Option<&'a str> {
    let endpoint = |name: &str| {
        let (node, port) = split_port(name)?;
        let (folder, leaf) = node.split_at(node.rfind('/').map_or(0, |at| at + 1));
        Some((
            folder.to_owned(),
            canonical_address(leaf)?,
            port.parse::<u16>().ok()?,
        ))
    };
    let wanted = endpoint(name)?;
    owner
        .parts
        .values()
        .filter(|part| part.key.kind.path() == MEMBERS && part.presence == Presence::Present)
        .filter_map(|part| part.key.name.as_deref())
        .find(|other| *other != name && endpoint(other).as_ref() == Some(&wanted))
}

/// The form that a new value of a field needs, if the device takes another value
/// or refuses this one.
fn needed_form(kind: &Kind, field: &str, text: &str) -> Option<String> {
    match field {
        // The device reads a port with a zero in front as octal.
        "destination" => {
            let (_, port) = split_port(text)?;
            (port.len() > 1 && port.starts_with('0')).then(|| with_plain_port(text))?
        }
        // The device takes `none` for a DNS pool, and keeps `default`. The other
        // types of DNS pool have no monitor.
        "monitor" if text == "none" => {
            matches!(&*kind.path(), "gtm/pool/a" | "gtm/pool/aaaa").then(|| "default".into())
        }
        "source" if kind.path() == "ltm/virtual" && !text.contains('/') => prefix(text),
        _ => None,
    }
}

/// Refuses a value of a field that the device refuses or takes as another one.
fn check_values(plan: &mut Plan) {
    let mut blockers = Vec::new();
    for op in &plan.operations {
        let values: Vec<(&str, &Value)> = match (&op.change, &op.field) {
            (Change::Set(value), Some(field)) => vec![(field, value)],
            (Change::Create(fields), _) => fields
                .iter()
                .map(|(name, value)| (&**name, value))
                .collect(),
            _ => continue,
        };
        for (field, value) in values {
            let Value::Text(text) = value else { continue };
            if let Some(form) = needed_form(&op.target.kind, field, text) {
                blockers.push(blocker(
                    Class::Invalid,
                    "bigip.preview.path",
                    format!("{} {field} {text} needs the form {form}", op.target),
                    &op.target,
                ));
            }
        }
    }
    plan.blockers.extend(blockers);
}

/// The type of a data group: the one that the edits give, or the one that it has.
fn group_type(
    baselines: &BTreeMap<ObjectRef, Observation>,
    edits: &[Edit],
    group: &ObjectRef,
) -> Option<String> {
    let given = edits
        .iter()
        .filter(|edit| edit.key() == group)
        .find_map(|edit| match edit {
            Edit::Add { fields, .. }
            | Edit::Ensure { fields, .. }
            | Edit::Restore { fields, .. } => fields.get("type"),
            Edit::Converge { desired, .. } => match desired.get("type") {
                Some(Desired::Value(value)) => Some(value),
                _ => None,
            },
            _ => None,
        });
    given.map(ToString::to_string).or_else(|| {
        let state = baselines.get(group)?.field("type");
        state.value().map(ToString::to_string)
    })
}

/// Refuses an entry that the read does not show, if the device writes its name in
/// another form.
pub(crate) fn check(baselines: &BTreeMap<ObjectRef, Observation>, edits: &[Edit], plan: &mut Plan) {
    check_values(plan);
    check_waf_parts(plan);
    for edit in edits.iter().filter(|edit| !edit.is_requirement()) {
        let key = edit.key();
        let Some(name) = key.name.as_deref() else {
            continue;
        };
        let checked = match key.kind.path().as_str() {
            RECORDS => {
                let group = group_type(baselines, edits, root(key));
                group.map_or(Ok(()), |group| check_record(&group, name))
            }
            MEMBERS => check_member(name),
            _ => continue,
        };
        let owner = baselines.get(root(key));
        let checked = match owner.and_then(|owner| same_member(owner, name)) {
            Some(other) if key.kind.path() == MEMBERS => {
                checked.and(Err(format!("needs the name that the pool has, {other}")))
            }
            _ => checked,
        };
        let shown = owner.is_some_and(|owner| {
            owner
                .parts
                .values()
                .any(|part| part.key == *key && part.presence == Presence::Present)
        });
        if let Err(need) = checked
            && !shown
        {
            plan.blockers.push(blocker(
                Class::Invalid,
                "bigip.preview.path",
                format!("{key} {need}: the device can write this name in another form"),
                key,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_has_the_form_that_the_device_keeps() {
        for name in [
            "192.0.2.0/24",
            "203.0.113.7/32",
            "2001:db8::/32",
            "2001:db8::7/128",
            "192.0.2.7%5/32",
            "0.0.0.0",
            "0.0.0.0/32",
            "::",
            "::/128",
        ] {
            assert_eq!(check_record("ip", name), Ok(()), "{name}");
        }
        for (group, name, need) in [
            ("ip", "203.0.113.7", "such as 203.0.113.7/32"),
            ("ip", "2001:0DB8::7", "such as 2001:db8::7/128"),
            ("ip", "2001:0DB8:0::9/128", "the form 2001:db8::9/128"),
            ("ip", "192.0.2.7/24", "bits outside"),
            ("ip", "0.0.0.0/0", "the form 0.0.0.0"),
            ("ip", "::/0", "the form ::"),
            ("ip", "0.0.0.0%5/0", "no device has shown"),
            ("ip", "www.example.net", "an IP address"),
            ("integer", "007", "the form 7"),
            ("integer", "+7", "the form 7"),
            ("integer", "0x10", "a whole number"),
        ] {
            let found = check_record(group, name).unwrap_err();
            assert!(found.contains(need), "{name}: {found}");
        }
        assert_eq!(check_record("integer", "-7"), Ok(()));
        assert_eq!(check_record("string", "203.0.113.7"), Ok(()));
    }

    #[test]
    fn a_part_of_a_waf_policy_has_all_its_values() {
        for (kind, right, wrong) in [
            (
                "url",
                &["http:/a", "https:/a:b", "https:*"][..],
                &["/c6one", "c6one", "http:", "ftp:/a", "HTTP:/a"][..],
            ),
            ("websocket-url", &["wss:/chat"], &["/chat", "https:/chat"]),
            ("login-page", &["https:/login"], &["/login", "default"]),
            ("brute-force", &["https:/login", "default"], &["/login"]),
            (
                "csrf-url",
                &["POST:/c:*", "any:*"],
                &["/c", "/c:d", "POST:"],
            ),
            (
                "microservice",
                &["svc.example:/api/*"],
                &["svc.example", ":/api"],
            ),
            ("navigation-parameter", &["/a:nav"], &["/a", ":nav"]),
            (
                "url-parameter",
                &["https:/from a user", "https:/from *"],
                &["user", "/from user", "https:/from", "https:/from "],
            ),
            (
                "flow",
                &["https:/a https:/b GET", "- https:/b GET"],
                &["https:/a https:/b", "/a /b GET", "https:/a - GET"],
            ),
            (
                "flow-parameter",
                &["- https:/b GET a user"],
                &["- https:/b GET", "/a https:/b GET user", "user"],
            ),
            ("parameter", &["user", "a:b"], &[]),
        ] {
            let kind = format!("asm/policy/{kind}");
            for name in right {
                assert_eq!(check_waf_part(&kind, name), Ok(()), "{kind} {name}");
            }
            for name in wrong {
                let need = check_waf_part(&kind, name).unwrap_err();
                assert!(need.starts_with("needs the form "), "{kind} {name}: {need}");
            }
        }
    }

    #[test]
    fn a_member_has_its_port_as_a_number() {
        for name in [
            "/P/web1:8443",
            "/P/192.0.2.1:443",
            "/P/192.0.2.1%5:443",
            "/P/2001:db8::1.443",
            "/P/2001:0DB8::1.443",
            "/P/any6.0",
        ] {
            assert_eq!(check_member(name), Ok(()), "{name}");
        }
        for (name, need) in [
            ("/P/2001:0DB8::1.0443", "the form /P/2001:0DB8::1.443"),
            ("/P/web1:0443", "the form /P/web1:443"),
            ("/P/web1:https", "the form /P/web1:443"),
            ("/P/2001:0DB8::1.https", "the form /P/2001:0DB8::1.443"),
            ("/P/192.0.2.1:any", "the form /P/192.0.2.1:0"),
            ("/P/web1:no-service", "its port as a number"),
        ] {
            let found = check_member(name).unwrap_err();
            assert!(found.contains(need), "{name}: {found}");
        }
    }
}
