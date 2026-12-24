// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The entries of DNS objects, and the devices of a DNS server. A device has
//! its addresses in a list of objects, and the catalogue has a device with no
//! fields, so the field `addresses` is text here: one address, or more with a
//! space between them.

use bigip_call::Problem;
use bigip_conf_tree::{objects::port_number, tmsh};
use bigip_object::{Address, Field, Form, Input, Kind, KindSchema, ObjectRef, Schema, Value};
use bigip_planner::Change;
use serde_json::{Value as Json, json};

const DEVICE: &str = "gtm/server/devices";
const ADDRESSES: &str = "addresses";

/// The kinds of the entries of DNS objects that the catalogue does not
/// describe in full.
pub(crate) fn kinds(catalogue: &Schema) -> Vec<KindSchema> {
    // The catalogue has no kind for an entry of a wide IP.
    let wide_ip_pools = catalogue
        .kinds()
        .filter(|known| known.kind.path().starts_with("gtm/wideip/"))
        .flat_map(|known| super::text_entries(&known.kind))
        .map(|(_, kind)| {
            ["order", "ratio"]
                .into_iter()
                .fold(KindSchema::new(kind.as_str()), |schema, field| {
                    schema.field(Field::new(field, Form::Integer))
                })
        });
    // The catalogue has this kind with no fields.
    let members = catalogue
        .kinds()
        .filter(|known| known.kind.path().starts_with("gtm/pool/"))
        .flat_map(|known| super::text_entries(&known.kind))
        .map(|(_, kind)| {
            let member = KindSchema::new(kind.as_str())
                .field(
                    Field::new("member-order", Form::Integer).named("member-order", "memberOrder"),
                )
                .field(Field::new("ratio", Form::Integer).omitted("1"))
                .field(
                    Field::new("enabled", Form::Flag)
                        .opposite("disabled", "disabled")
                        .omitted("true"),
                )
                .field(Field::new("description", Form::Text).keywords(&["none"]));
            // A member of another type has no monitor, and REST drops one
            // without a message.
            let monitor = Field::new("monitor", Form::Text)
                .keywords(&["none"])
                .omitted("default");
            match kind.path().as_str() {
                "gtm/pool/a/members" | "gtm/pool/aaaa/members" => member.field(monitor),
                _ => member,
            }
        });
    let devices = KindSchema::new(DEVICE)
        .field(Field::new(ADDRESSES, Form::Text))
        .field(Field::new("description", Form::Text).keywords(&["none"]));
    wide_ip_pools.chain(members).chain([devices]).collect()
}

/// The default that the device gives a field, where the public reference names
/// another one. A new DNS pool has the fallback address `any`, and not `0.0.0.0`.
#[must_use]
pub fn corrected_default(kind: &str, field: &str) -> Option<&'static str> {
    matches!(
        (kind, field),
        ("gtm/pool/a" | "gtm/pool/aaaa", "fallback-ip")
    )
    .then_some("any")
}

fn is_addresses(kind: &Kind, name: &str) -> bool {
    name == ADDRESSES && kind.path() == DEVICE
}

/// Gives a device its addresses. An address with a setting of its own, such as
/// a translation, leaves the field unread, because a write would lose it.
fn put(device: &mut Input, addresses: Option<Vec<String>>) {
    match addresses {
        Some(all) => {
            device.words.insert(ADDRESSES.into(), all.join(" ").into());
        }
        None => {
            device.not_given.insert(ADDRESSES.into());
        }
    }
}

/// Reads the addresses of a device from its REST entry, or from the list of the
/// server. In an expanded reply only the server has them, each with the name of
/// its device (LAB-81).
pub(crate) fn from_rest(device: &mut Input, item: &Json, server: &Json) {
    if device.kind.path() != DEVICE {
        return;
    }
    let plain = |address: &Json| {
        let other = address.as_object()?.iter().any(|(name, value)| {
            !matches!(
                name.as_str(),
                "name" | "deviceName" | "kind" | "selfLink" | "generation"
            ) && !matches!(value.as_str(), Some("" | "none"))
        });
        (!other).then(|| address["name"].as_str().map(str::to_owned))?
    };
    let own = item[ADDRESSES].as_array().map(|all| all.iter().collect());
    let all: Vec<_> = own.unwrap_or_else(|| {
        let all = server[ADDRESSES].as_array().into_iter().flatten();
        all.filter(|address| address["deviceName"] == item["name"])
            .collect()
    });
    device.lists.remove(ADDRESSES);
    // A device has an address, so none means that the reply does not give them.
    let read = all.into_iter().map(plain).collect::<Option<Vec<_>>>();
    put(device, read.filter(|all| !all.is_empty()));
}

/// Reads the addresses of a device from the block of tmsh.
pub(crate) fn from_tmsh(device: &mut Input) {
    if device.kind.path() != DEVICE {
        return;
    }
    let read = |text: &str| {
        let inside = text.trim().strip_prefix('{')?.strip_suffix('}')?;
        let (blocks, complete) = tmsh::stanzas(inside);
        let plain = |block: &tmsh::Stanza| {
            tmsh::settings(&block.body)
                .iter()
                .all(|setting| setting.value == "none")
                .then(|| tmsh::unquote(block.header.trim()).to_string())
        };
        complete.then(|| blocks.iter().map(plain).collect::<Option<Vec<_>>>())?
    };
    let text = device.words.remove(ADDRESSES);
    put(device, text.and_then(|text| read(&text)));
}

/// Gives the names and the destinations of a DNS object the form that REST has.
/// The catalogue has them as text, so the text reader leaves them as tmsh
/// writes them, such as `Common/dc` and `192.0.2.1:http` (LAB-81).
pub(crate) fn full_names(input: &mut Input, folder: &str) {
    let folder = folder.trim_end_matches('/');
    let full = |name: &str| match name {
        "none" | "default" => name.to_owned(),
        _ if name.starts_with('/') => name.to_owned(),
        _ => format!("{folder}/{name}"),
    };
    let rule = |text: &str| {
        let words = text.split_whitespace().map(|word| match word {
            "and" | "min" | "of" | "{" | "}" => word.to_owned(),
            _ if word.bytes().all(|byte| byte.is_ascii_digit()) => word.to_owned(),
            _ => full(word),
        });
        words.collect::<Vec<_>>().join(" ")
    };
    // tmsh lists `""` for a wide IP without this pool, and refuses it in a create.
    if matches!(input.words.get("last-resort-pool"), Some(text) if text.is_empty() || &**text == "\"\"")
    {
        input.words.remove("last-resort-pool");
    }
    for (field, text) in &mut input.words {
        let new = match &**field {
            "datacenter" | "prober-pool" | "explicit-link-name" => full(text),
            "monitor" => match rule(text) {
                rule if rule == super::NO_MONITOR => "none".to_owned(),
                rule => rule,
            },
            // The type of the pool goes first, such as `a /Common/last`.
            "last-resort-pool" => match text.split_once(' ') {
                Some((kind, name)) => format!("{kind} {}", full(name.trim())),
                None => full(text),
            },
            "destination" => port_number(text),
            _ => continue,
        };
        *text = new.into();
    }
    for part in &mut input.parts {
        full_names(part, folder);
    }
}

/// The addresses in the server reply belong to the devices, which have them
/// now. They are no setting of their own.
pub(crate) fn drop_copies(server: &mut Input) {
    if server.kind.path() == "gtm/server" && server.parts.iter().any(|p| p.kind.path() == DEVICE) {
        server.lists.remove(ADDRESSES);
    }
}

fn addresses(key: &ObjectRef, change: &Change) -> Result<Vec<String>, Problem> {
    let refused = || {
        super::rest::unsupported(
            key,
            "addresses needs one or more IP addresses, with a space between them".into(),
        )
    };
    let Change::Set(Value::Text(text)) = change else {
        return Err(refused());
    };
    let all: Vec<String> = text
        .split_whitespace()
        .map(|word| word.parse::<Address>().map(|address| address.to_string()))
        .collect::<Result<_, _>>()
        .map_err(|_| refused())?;
    (!all.is_empty()).then_some(all).ok_or_else(refused)
}

/// The REST form of the addresses, or `None` for another field.
pub(crate) fn rest_value(
    kind: &Kind,
    key: &ObjectRef,
    name: &str,
    change: &Change,
) -> Option<Result<Json, Problem>> {
    is_addresses(kind, name).then(|| {
        let all = addresses(key, change)?;
        Ok(all.iter().map(|name| json!({"name": name})).collect())
    })
}

/// The tmsh setting of the addresses, or `None` for another field.
pub(crate) fn tmsh_setting(
    kind: &Kind,
    key: &ObjectRef,
    name: &str,
    change: &Change,
    new: bool,
) -> Option<Result<String, Problem>> {
    is_addresses(kind, name).then(|| {
        let all: Vec<_> = addresses(key, change)?
            .iter()
            .map(|name| format!("{name} {{ }}"))
            .collect();
        let verb = if new { "add" } else { "replace-all-with" };
        Ok(format!("{ADDRESSES} {verb} {{ {} }}", all.join(" ")))
    })
}
