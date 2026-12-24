// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Projects the legacy managed fields from a canonical view. The bindings
//! retain this wire shape while their object readers move to typed views.

use std::collections::BTreeMap;

use bigip_call::Problem;
use bigip_conf_tree::value::{Address, Endpoint, ObjectPath, Port};
use bigip_object::{FieldState, Kind, Object, ObjectId, ObjectRef, Presence, Value as Field, View};
use bigip_object::{
    graph::{Graph, NodeId, Target},
    name,
};
use bigip_planner::lifecycle::Observation;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

mod monitors;
pub use monitors::{MonitorPolicy, MonitorPolicyError};

/// A source that can read the managed fields of one object.
pub trait ObservationSource {
    /// Reads the fields that the keys of `projection` name, through the writer
    /// of the authority.
    ///
    /// The value of `record_type` selects between two DNS objects with one
    /// name. The other values have no effect.
    ///
    /// # Errors
    /// Returns the failure if the read does not complete, or if the source is
    /// bound to a different writer.
    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, Problem>;
}

/// What the source proved for every requested field.
#[derive(Debug)]
pub enum Projected {
    Unknown,
    Absent,
    Present { revision: String, value: Value },
}

impl From<Projected> for Observation {
    fn from(projected: Projected) -> Self {
        match projected {
            Projected::Unknown => Self::Unknown,
            Projected::Absent => Self::Absent,
            Projected::Present { revision, value } => Self::Present {
                revision,
                owner: None,
                value,
                restorable: false,
            },
        }
    }
}

/// How a driver names the revision of what it read.
#[derive(Debug)]
pub enum Revision {
    /// Each object has a generation. The text joins it to the identity of the
    /// device, such as `east-a:21.1.0.4:0.0.3:12`.
    Generation(String),
    /// A digest of the configuration, such as that of an archive.
    Fixed(String),
}

/// What changes with the source of the view.
#[derive(Debug)]
pub struct Options {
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
#[must_use]
pub fn exact(kind: &Kind) -> Option<&str> {
    managed(kind)?;
    (!kind.as_str().ends_with('*')).then_some(kind.as_str())
}

/// True when the view reader knows each field of `fields` for this kind,
/// with its native name. A driver asks before it reads.
#[must_use]
pub fn reads(kind: &Kind, fields: &Value) -> bool {
    let known = managed(kind).unwrap_or_default();
    fields.as_object().is_some_and(|fields| {
        !fields.is_empty() && fields.keys().all(|field| known.contains(&field.as_str()))
    })
}

/// Reads the fields that `fields` names, with their native names, from a view.
#[must_use]
pub fn observe_in(view: &View, id: &ObjectId, fields: &Value, options: &Options) -> Projected {
    let Some(requested) = fields.as_object().filter(|fields| !fields.is_empty()) else {
        return Projected::Unknown;
    };
    if managed(id.kind()).is_none() || !id.is_qualified() {
        return Projected::Unknown;
    }
    let family = id.kind();
    let Some(object) = find(view, family, id.name(), requested.get("record_type")) else {
        // Only a read of the key itself can prove that the object is absent.
        let key = ObjectRef::new(family.clone(), id.name());
        let absent = view.observation(&key).map(|o| &o.presence) == Some(&Presence::Absent);
        return if absent {
            Projected::Absent
        } else {
            Projected::Unknown
        };
    };
    // A text that defines the object two times does not say which one is in use.
    if object
        .observation()
        .is_some_and(|seen| matches!(seen.presence, Presence::Unknown(_)))
    {
        return Projected::Unknown;
    }
    let value: Option<Map<String, Value>> = requested
        .keys()
        .map(|key| Some((key.clone(), field(object, key, options)?)))
        .collect();
    let Some(value) = value else {
        return Projected::Unknown;
    };
    let revision = match &options.revision {
        Revision::Fixed(revision) => revision.clone(),
        Revision::Generation(device) => {
            let generation = object.observation().and_then(|o| o.provenance.revision);
            let Some(generation) = generation else {
                return Projected::Unknown;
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
    Projected::Present {
        revision,
        value: Value::Object(value),
    }
}

fn digest(value: &Value) -> String {
    hex::encode(Sha256::digest(value.to_string()))
}

/// Maps a projection to the native field names and retains its requested names.
#[derive(Debug)]
pub struct Fields {
    requested: BTreeMap<String, String>,
    native: Value,
}

/// The same property was requested under both its native and managed names.
#[derive(Debug, thiserror::Error)]
#[error("it names the same property twice")]
pub struct DuplicateField;

impl Fields {
    /// Returns no fields for an empty or non-object projection.
    /// # Errors
    /// The projection names the same property more than once.
    pub fn new(kind: &Kind, projection: &Value) -> Result<Option<Self>, DuplicateField> {
        let Some(fields) = projection.as_object().filter(|fields| !fields.is_empty()) else {
            return Ok(None);
        };
        let requested = fields
            .keys()
            .map(|name| (name.clone(), native_field(kind, name).into()))
            .collect::<BTreeMap<_, _>>();
        let native: Map<_, _> = fields
            .iter()
            .map(|(name, value)| (native_field(kind, name).into(), value.clone()))
            .collect();
        if native.len() != requested.len() {
            return Err(DuplicateField);
        }
        Ok(Some(Self {
            requested,
            native: Value::Object(native),
        }))
    }

    /// The native names with any values used to narrow the request.
    #[must_use]
    pub fn native(&self) -> &Value {
        &self.native
    }

    /// Restores the names requested by the caller.
    #[must_use]
    pub fn output(&self, value: &Value) -> Option<Value> {
        let source = value.as_object()?;
        let fields: Option<Map<_, _>> = self
            .requested
            .iter()
            .map(|(name, native)| Some((name.clone(), source.get(native)?.clone())))
            .collect();
        fields.map(Value::Object)
    }
}

impl Fields {
    /// Converts the native field names back to the requested names.
    #[must_use]
    pub fn project(&self, projected: Projected) -> Projected {
        match projected {
            Projected::Present { revision, value } => {
                self.output(&value)
                    .map_or(Projected::Unknown, |value| Projected::Present {
                        revision,
                        value,
                    })
            }
            projected => projected,
        }
    }
}

fn native_field<'a>(kind: &Kind, field: &'a str) -> &'a str {
    match (kind.as_str(), field) {
        ("ltm rule", "source") => "apiAnonymous",
        ("ltm virtual", "rule_paths") => "rules",
        _ => field,
    }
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

/// The monitor policy of the pool with this name in a view.
#[must_use]
pub fn pool_monitor(view: &View, name: &str) -> Option<MonitorPolicy> {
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
                .map(|member| host_endpoint(member.name()?))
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

/// An endpoint with an IP address or a host name. A bare object name is neither.
fn host_endpoint(text: &str) -> Option<Endpoint> {
    Endpoint::parse(text)
        .ok()
        .filter(|endpoint| matches!(endpoint.address, Address::Ip(_) | Address::Fqdn(_)))
}

fn member_endpoint(member: Object<'_>) -> Option<Endpoint> {
    let address = known(member, "address").map(|address| address.to_string());
    resolve_pool_member_endpoint(member.name()?, address.as_deref())
}

/// Resolves a member's configured name and optional address to an IP endpoint.
/// The name supplies the folder, port and any route domain the address omits.
#[must_use]
pub fn resolve_pool_member_endpoint(name: &str, address: Option<&str>) -> Option<Endpoint> {
    let named = Endpoint::parse(name).ok();
    let (folder, port, route_domain) = if let Some(host) = &named {
        (host.folder.clone()?, host.port, host.route_domain.clone())
    } else {
        let (node, service) = name.rsplit_once(':')?;
        let path = ObjectPath::parse_qualified(node).ok()?;
        (path.folder, Some(Port::try_parse(service)?.port), None)
    };
    let resolved = address
        .and_then(|address| Endpoint::parse(address).ok())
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

/// Resolves a pool member in a canonical view or draft. The member address
/// takes precedence over its linked node, and the numeric port comes from its name.
#[must_use]
pub fn pool_member_destination(
    graph: &impl Graph,
    member: NodeId,
) -> Option<bigip_object::Endpoint> {
    let node = graph.node(member)?;
    if node.kind.as_str() != bigip_conf_tree::ltm::MEMBER {
        return None;
    }
    let address = node.values.get("address").or_else(|| {
        let link = node.links.iter().find(|link| &*link.field == "node")?;
        let Target::Object(target) = link.target else {
            return None;
        };
        graph.node(target)?.values.get("address")
    });
    let Field::Address(address) = *address? else {
        return None;
    };
    let name = graph.name_of(member)?;
    let (_, port) = name::split_port(&name)?;
    let port = port.parse().ok()?;
    Some(bigip_object::Endpoint { address, port })
}
