// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The one observation of the managed fields. Each driver loads a view
//! through the adaptor: REST and tmsh with the reply readers of its codecs,
//! and an archive with its codec. This module reads the fields from the view.

use bigip_conf_tree::value::{Address, Endpoint, ObjectPath, Port};
use bigip_model::lifecycle::{Kind, ObjectId, Observation};
use bigip_model::object::{FieldState, Object, ObjectRef, Presence, Value as Field, View};
use serde_json::{Map, Value, json};
#[cfg(not(target_family = "wasm"))]
use sha2::{Digest, Sha256};

use super::MonitorPolicy;

/// How a driver names the revision of what it read.
pub(crate) enum Revision {
    /// Each object has a generation. The text joins it to the identity of the
    /// device, such as `east-a:21.1.0.4:0.0.3:12`.
    #[cfg(not(target_family = "wasm"))]
    Generation(String),
    /// A digest of the configuration, such as that of an archive.
    Fixed(String),
}

/// What changes with the source of the view.
pub(crate) struct Options {
    pub revision: Revision,
    /// A source that can leave the iRules of a virtual server out, such as a
    /// `QKView`, cannot prove that there are none.
    pub implicit_empty_rules: bool,
}

/// The families that the view reader knows, with the native names of the
/// fields that it reads for each.
const MANAGED: [(&str, &[&str]); 6] = [
    ("ltm rule", &["apiAnonymous"]),
    ("ltm virtual", &["destination", "pool", "rules"]),
    (
        "ltm pool",
        &["members", "member_endpoints", "monitor_policy"],
    ),
    ("ltm monitor *", &["type", "interval", "timeout"]),
    ("gtm pool *", &["members", "record_type"]),
    ("gtm wideip *", &["pools", "record_type"]),
];

/// The fields that the view reader knows for a kind, or `None` for a kind
/// that it does not read.
fn managed(kind: &Kind) -> Option<&'static [&'static str]> {
    let wildcard = |family: &str| family.ends_with('*');
    MANAGED.iter().find_map(|(family, fields)| {
        let family = Kind::new(family);
        // A key can name a family, such as a DNS pool with its record type in
        // the projection.
        (kind.is(&family) || (wildcard(kind.as_str()) && *kind == family)).then_some(*fields)
    })
}

/// The exact kind that a driver reads for a key: the kind of the key, when
/// it is not a family.
pub(crate) fn exact(kind: &Kind) -> Option<&str> {
    managed(kind)?;
    (!kind.as_str().ends_with('*')).then_some(kind.as_str())
}

#[cfg(not(target_family = "wasm"))]
/// True when the view reader knows each field of `fields` for this kind,
/// with its native name. A driver asks before it reads.
pub(crate) fn reads(kind: &Kind, fields: &Value) -> bool {
    let known = managed(kind).unwrap_or_default();
    fields.as_object().is_some_and(|fields| {
        !fields.is_empty() && fields.keys().all(|field| known.contains(&field.as_str()))
    })
}

/// Reads the fields that `fields` names, with their native names, from a view.
pub(crate) fn observe_in(
    view: &View,
    id: &ObjectId,
    fields: &Value,
    options: &Options,
) -> Observation {
    let Some(requested) = fields.as_object().filter(|fields| !fields.is_empty()) else {
        return Observation::Unknown;
    };
    if managed(id.kind()).is_none() || !id.is_qualified() {
        return Observation::Unknown;
    }
    let family = id.kind();
    let Some(object) = find(view, family, id.name(), requested.get("record_type")) else {
        // Only a read of the key itself can prove that the object is absent.
        let key = ObjectRef::new(family.clone(), id.name());
        let absent = view.observation(&key).map(|o| &o.presence) == Some(&Presence::Absent);
        return if absent {
            Observation::Absent
        } else {
            Observation::Unknown
        };
    };
    let value: Option<Map<String, Value>> = requested
        .keys()
        .map(|key| Some((key.clone(), field(object, key, options)?)))
        .collect();
    let Some(value) = value else {
        return Observation::Unknown;
    };
    let revision = match &options.revision {
        Revision::Fixed(revision) => revision.clone(),
        #[cfg(not(target_family = "wasm"))]
        Revision::Generation(device) => {
            let generation = object.observation().and_then(|o| o.provenance.revision);
            let Some(generation) = generation else {
                return Observation::Unknown;
            };
            // A pool member has its own generation, so the members join the
            // revision by their digest.
            match value
                .get("members")
                .or_else(|| value.get("member_endpoints"))
            {
                Some(members) => format!("{device}:{generation}/{}", digest(members)),
                None => format!("{device}:{generation}"),
            }
        }
    };
    Observation::Present {
        revision,
        owner: None,
        value: Value::Object(value),
        restorable: false,
    }
}

#[cfg(not(target_family = "wasm"))]
fn digest(value: &Value) -> String {
    hex::encode(Sha256::digest(value.to_string()))
}

/// The object with this name. A DNS name can have one object for each record
/// type, and `record_type` selects one.
fn find<'v>(
    view: &'v View,
    family: &Kind,
    name: &str,
    record_type: Option<&Value>,
) -> Option<Object<'v>> {
    let record_type = record_type.and_then(Value::as_str);
    let mut found = view.objects().filter(|object| {
        object.kind().is(family)
            && object.name() == Some(name)
            && record_type.is_none_or(|wanted| last_word(*object).eq_ignore_ascii_case(wanted))
    });
    let object = found.next()?;
    found.next().is_none().then_some(object)
}

fn last_word(object: Object<'_>) -> &str {
    object
        .kind()
        .as_str()
        .rsplit(' ')
        .next()
        .unwrap_or_default()
}

/// The destination of a virtual server: its endpoint, in the folder of the
/// virtual address that it links to. The device makes a virtual address that
/// is not there, so a missing one still gives its folder.
fn destination(object: Object<'_>) -> Option<Endpoint> {
    let Some(Field::Endpoint(endpoint)) = known(object, "destination") else {
        return None;
    };
    let address: Box<str> = object.link("destination").map_or_else(
        |error| error.target,
        |address| address.name().map(Into::into),
    )?;
    let (folder, _) = address.rsplit_once('/')?;
    Endpoint::parse(&format!("{folder}/{endpoint}")).ok()
}

/// The monitor policy of a pool. A pool without a monitor has a disabled
/// policy: REST leaves the field out, and the text writes `none`.
fn monitor_policy(object: Object<'_>) -> Option<MonitorPolicy> {
    let expression = text(object, "monitor")?;
    if expression.is_empty() {
        return Some(MonitorPolicy::Disabled);
    }
    expression.parse().ok()
}

#[cfg(not(target_family = "wasm"))]
/// The monitor policy of the pool with this name in a view.
pub(crate) fn pool_monitor(view: &View, name: &str) -> Option<MonitorPolicy> {
    monitor_policy(find(view, &Kind::new("ltm pool"), name, None)?)
}

/// The state of a field: its value when the source gave one.
fn known(object: Object<'_>, name: &str) -> Option<Field> {
    match object.field(name) {
        FieldState::Known { value, .. } => Some(value),
        _ => None,
    }
}

fn text(object: Object<'_>, name: &str) -> Option<String> {
    match object.field(name) {
        FieldState::Known { value, .. } => Some(value.to_string()),
        FieldState::Unset => Some(String::new()),
        _ => None,
    }
}

fn names(object: Object<'_>, name: &str) -> Option<Vec<String>> {
    match object.field(name) {
        FieldState::Known {
            value: Field::List(items),
            ..
        } => Some(items.iter().map(ToString::to_string).collect()),
        FieldState::Known { value, .. } => Some(vec![value.to_string()]),
        FieldState::Unset => Some(vec![]),
        _ => None,
    }
}

/// One managed field, with its native name.
fn field(object: Object<'_>, key: &str, options: &Options) -> Option<Value> {
    let kind = object.kind().as_str();
    match key {
        "apiAnonymous" if kind == "ltm rule" => {
            Some(json!(text(object, "code").filter(|code| !code.is_empty())?))
        }
        "destination" if kind == "ltm virtual" => Some(json!(destination(object)?)),
        "pool" if kind == "ltm virtual" => match text(object, "default-pool")?.as_str() {
            "" | "none" => Some(Value::Null),
            pool => Some(json!(ObjectPath::parse_qualified(pool).ok()?.to_string())),
        },
        "rules" if kind == "ltm virtual" => {
            let rules = names(object, "rules")?;
            if rules.is_empty() && !options.implicit_empty_rules {
                return None;
            }
            let rules: Option<Vec<_>> = rules
                .iter()
                .map(|rule| {
                    ObjectPath::parse_qualified(rule)
                        .ok()
                        .map(|p| p.to_string())
                })
                .collect();
            Some(json!(rules?))
        }
        "monitor_policy" if kind == "ltm pool" => Some(monitor_policy(object)?.projection()),
        // Only a member list that the source stated once proves the members.
        "members" | "member_endpoints"
            if kind == "ltm pool" && known(object, "members").is_none() =>
        {
            None
        }
        "members" if kind == "ltm pool" => {
            let members: Option<Vec<_>> = object
                .parts()
                .map(|member| Endpoint::parse(member.name()?).ok())
                .collect();
            Some(json!(members?))
        }
        "member_endpoints" if kind == "ltm pool" => {
            let members: Vec<_> = object
                .parts()
                .map(|member| {
                    let name = member.name().unwrap_or_default();
                    json!({"name": name, "endpoint": member_endpoint(member)})
                })
                .collect();
            Some(json!(members))
        }
        "type" if kind.starts_with("ltm monitor ") => Some(json!(last_word(object))),
        "interval" | "timeout" if kind.starts_with("ltm monitor ") => match known(object, key)? {
            Field::Integer(seconds) => Some(json!(u64::try_from(seconds).ok()?)),
            _ => None,
        },
        // The catalogue does not describe these collections yet, so the view
        // keeps them as the source wrote them.
        "members" if kind.starts_with("gtm pool ") => block_names(object, "members"),
        "pools" if kind.starts_with("gtm wideip ") => block_names(object, "pools"),
        "record_type" if kind.starts_with("gtm ") => {
            Some(json!(last_word(object).to_ascii_uppercase()))
        }
        _ => None,
    }
}

/// The names of the blocks in a collection that the view keeps as text, such
/// as `{ /Common/ipv4 { order 0 } }`.
fn block_names(object: Object<'_>, name: &str) -> Option<Value> {
    let FieldState::Opaque(text) = object.field(name) else {
        return None;
    };
    let inside = text.trim().strip_prefix('{')?.strip_suffix('}')?;
    let (blocks, complete) = bigip_conf_tree::tmsh::stanzas(inside);
    let names: Vec<_> = blocks
        .iter()
        .map(|block| block.header.trim().to_owned())
        .collect();
    (complete && !names.is_empty()).then(|| json!(names))
}

/// The address and port that a member sends traffic to, in the folder of the
/// member, such as `/Common/10.0.0.1:80`. The name of a member is an address
/// or a node name, and a service. The address of the node gives the address,
/// and the name gives the folder, the port and a route domain that the address
/// leaves out.
fn member_endpoint(member: Object<'_>) -> Option<Endpoint> {
    let name = member.name()?;
    let named = Endpoint::parse(name).ok();
    let (folder, port, route_domain) = if let Some(host) = &named {
        (host.folder.clone()?, host.port, host.route_domain.clone())
    } else {
        let (node, service) = name.rsplit_once(':')?;
        let path = ObjectPath::parse_qualified(node).ok()?;
        (path.folder, Some(Port::try_parse(service)?.port), None)
    };
    let resolved = known(member, "address")
        .and_then(|address| Endpoint::parse(&address.to_string()).ok())
        .filter(|host| {
            host.folder.is_none() && host.port.is_none() && matches!(host.address, Address::Ip(_))
        });
    match resolved {
        Some(mut host) => {
            host.folder = Some(folder);
            host.port = port;
            host.route_domain = host.route_domain.or(route_domain);
            Some(host)
        }
        None => named.filter(|host| matches!(host.address, Address::Ip(_))),
    }
}
