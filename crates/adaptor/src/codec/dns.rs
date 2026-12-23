// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The entries of DNS objects, and the devices of a DNS server. A device has
//! its addresses in a list of objects, and the catalogue has a device with no
//! fields, so the field `addresses` is text here: one address, or more with a
//! space between them.

use bigip_call::Problem;
use bigip_conf_tree::tmsh;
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
            KindSchema::new(kind.as_str())
                .field(
                    Field::new("member-order", Form::Integer).named("member-order", "memberOrder"),
                )
                .field(Field::new("ratio", Form::Integer).omitted("1"))
                .field(
                    Field::new("enabled", Form::Flag)
                        .opposite("disabled", "disabled")
                        .omitted("true"),
                )
                .field(Field::new("description", Form::Text).keywords(&["none"]))
                .field(Field::new("monitor", Form::Text))
        });
    let devices = KindSchema::new(DEVICE)
        .field(Field::new(ADDRESSES, Form::Text))
        .field(Field::new("description", Form::Text).keywords(&["none"]));
    wide_ip_pools.chain(members).chain([devices]).collect()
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

/// Reads the addresses of a device from its REST reply.
pub(crate) fn from_rest(device: &mut Input, item: &Json) {
    if device.kind.path() != DEVICE {
        return;
    }
    let plain = |address: &Json| {
        let other = address.as_object()?.iter().any(|(name, value)| {
            !matches!(name.as_str(), "name" | "kind" | "selfLink" | "generation")
                && !matches!(value.as_str(), Some("" | "none"))
        });
        (!other).then(|| address["name"].as_str().map(str::to_owned))?
    };
    let all = item[ADDRESSES].as_array();
    device.lists.remove(ADDRESSES);
    put(
        device,
        all.and_then(|all| all.iter().map(plain).collect::<Option<_>>()),
    );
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

/// The server reply has the addresses of all devices again, in the form of
/// older versions. They are no setting of their own.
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
