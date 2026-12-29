// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! References that need an object between the two ends, such as the entry of a
//! DNS server for a virtual server on another authority.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::Problem;
use bigip_object::{Kind, ObjectRef, Schema, Value};
use bigip_planner::Edit;
use serde::Deserialize;
use serde_json::{Map, Value as Json};

use super::{
    BridgeFacts, Management, Workload,
    compile::{Inputs, full_path, literal},
    dimensions::{Instance, render_name},
    invalid,
};

/// The object between a DNS pool and a virtual server.
const SERVER_ENTRY: &str = "gtm/server/virtual-servers";
/// The object between a virtual server and a WAF policy.
const POLICY_RULE: &str = "ltm/policy/rules";
/// The profile that a virtual server needs for a WAF policy.
const WEB_SECURITY: &str = "/Common/websecurity";

const BORROWED_FIELDS: &str = "a borrowed bridge writes no fields: remove them, or make it managed";
const MANAGEMENT: &str = "management is managed or borrowed";

/// A bridge as a document declares it.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Declared {
    /// The component at the other end.
    pub to: String,
    /// The kind of the object between the ends.
    through: String,
    /// The native path of the object that holds the entry.
    pub name: String,
    /// The name of the entry. The default is the native path of `to`.
    pub entry: Option<String>,
    /// Whether the stage makes the entry and the member when they are absent.
    #[serde(default = "borrowed")]
    management: Management,
    /// The fields of the entry. The default for `destination` is the
    /// destination of `to`.
    #[serde(default)]
    spec: BTreeMap<String, Json>,
    /// The fields of the member.
    #[serde(default)]
    member: BTreeMap<String, Json>,
}

/// The bridge that a component of a kind can have.
pub(super) fn facts(kind: &Kind) -> Option<BridgeFacts> {
    let path = kind.path();
    if path == "ltm/virtual" {
        return Some(BridgeFacts {
            to: Kind::new("asm/policy"),
            through: Kind::new(POLICY_RULE),
            member: None,
            names_entry: true,
        });
    }
    path.starts_with("gtm/pool/").then(|| BridgeFacts {
        to: Kind::new("ltm/virtual"),
        through: Kind::new(SERVER_ENTRY),
        member: Some(Kind::new(&format!("{path}/members"))),
        names_entry: false,
    })
}

fn borrowed() -> Management {
    Management::Borrowed
}

/// The fields of one entry.
type Fields = BTreeMap<Box<str>, Value>;

/// One resolved bridge. The plan reads the two objects on the authority of the
/// consumer. It makes an absent one only for a managed bridge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bridge {
    /// The component instance that needs the other end.
    pub consumer: String,
    /// The entry of the consumer that names the bridge, such as a pool member.
    pub member: ObjectRef,
    /// The object between the ends.
    pub through: ObjectRef,
    /// The component instance at the other end.
    pub provider: String,
    /// The authority of the other end.
    pub authority: String,
    /// The native object at the other end.
    pub target: ObjectRef,
    /// The fields of the object between the ends and of the member, for a
    /// managed bridge: the stage makes each of them that is absent.
    pub creates: Option<[Fields; 2]>,
}

impl Bridge {
    /// The edit of the object between the ends, which goes before those of
    /// the consumer, and the edit of the member, which goes after them.
    ///
    /// A virtual server with a WAF policy must have the LTM policy and the web
    /// security profile, and the rule must name the WAF policy. A managed bridge
    /// makes each of the three that is absent.
    pub(super) fn edits(&self) -> (Vec<Edit>, Vec<Edit>) {
        let link = |key: &ObjectRef, field: &str, name: &str| Edit::RequireLink {
            key: key.clone(),
            field: field.into(),
            name: name.into(),
        };
        let name = |key: &ObjectRef| key.name.as_deref().unwrap_or_default().to_owned();
        if self.through.kind.path() == POLICY_RULE {
            let server = bigip_planner::root(&self.member);
            if let Some([rule, _]) = &self.creates {
                let ensure = |key: ObjectRef, fields: Fields| Edit::Ensure { key, fields };
                let profile = server.clone().part("ltm/virtual/profiles", WEB_SECURITY);
                return (
                    vec![ensure(self.through.clone(), rule.clone())],
                    vec![
                        ensure(profile, Fields::new()),
                        ensure(self.member.clone(), Fields::new()),
                    ],
                );
            }
            return (
                vec![
                    link(&self.through, "policy", &name(&self.target)),
                    link(server, "policies", &name(&self.member)),
                    link(server, "profiles", WEB_SECURITY),
                ],
                vec![],
            );
        }
        let [through, member] = self.entries();
        (vec![through], vec![member])
    }

    fn entries(&self) -> [Edit; 2] {
        let keys = [self.through.clone(), self.member.clone()];
        match &self.creates {
            None => keys.map(|key| Edit::RequirePresent { key }),
            Some([entry, member]) => {
                let [through, consumer] = keys;
                [(through, entry), (consumer, member)].map(|(key, fields)| Edit::Ensure {
                    key,
                    fields: fields.clone(),
                })
            }
        }
    }
}

/// The bridge from a virtual server to a WAF policy, through a rule of an LTM
/// policy. All of them are on one device.
fn policy_rule(
    consumer: &Instance<'_>,
    declared: &Declared,
    inputs: &Inputs<'_>,
    schema: &Schema,
    authority: &str,
) -> Result<Bridge, Problem> {
    let id = &consumer.id;
    let refuse = |message: String| invalid(format!("component {id} bridge: {message}"));
    let managed = match declared.management {
        Management::Managed => true,
        Management::Borrowed if declared.spec.is_empty() => false,
        Management::Borrowed => return Err(refuse(BORROWED_FIELDS.into())),
        _ => return Err(refuse(MANAGEMENT.into())),
    };
    if !declared.member.is_empty() {
        return Err(refuse(
            "the entry of an LTM policy in a virtual server has no fields".into(),
        ));
    }
    let mut targets = inputs
        .instances
        .get(declared.to.as_str())
        .ok_or_else(|| refuse(format!("unknown component {}", declared.to)))?
        .iter()
        .filter(|target| target.aligned_with(consumer));
    let (Some(target), None) = (targets.next(), targets.next()) else {
        return Err(refuse(format!(
            "needs one aligned instance of {}",
            declared.to
        )));
    };
    let native = &inputs.keys[&target.id];
    if native.kind.path() != "asm/policy" {
        return Err(refuse(format!("{} is not a WAF policy", target.id)));
    }
    if inputs.locations[&target.id].is_some_and(|other| other != authority) {
        return Err(refuse(format!("{} is on another authority", target.id)));
    }
    let mut bindings = consumer.bindings.clone();
    bindings.extend(target.bindings.clone());
    let policy = render_name(id, &declared.name, &bindings)?;
    if !full_path(&policy) {
        return Err(refuse("needs explicit native partition paths".into()));
    }
    let rule = declared
        .entry
        .as_deref()
        .ok_or_else(|| refuse(format!("needs the rule of {policy} as its entry")))?;
    let rule = render_name(id, rule, &bindings)?;
    let through = ObjectRef::new("ltm/policy", &policy).part(POLICY_RULE, &rule);
    let creates = if managed {
        let waf = native.name.as_deref().unwrap_or_default();
        Some([
            rule_fields(&through, waf, &declared.spec, schema)?,
            Fields::new(),
        ])
    } else {
        None
    };
    Ok(Bridge {
        consumer: id.clone(),
        member: inputs.keys[id]
            .clone()
            .part("ltm/virtual/policies", &policy),
        through,
        provider: target.id.clone(),
        authority: authority.to_owned(),
        target: native.clone(),
        creates,
    })
}

/// The fields of a rule that enables a WAF policy. The actions of the document go
/// after that one.
fn rule_fields(
    through: &ObjectRef,
    waf: &str,
    spec: &BTreeMap<String, Json>,
    schema: &Schema,
) -> Result<Fields, Problem> {
    let mut actions = vec![Json::from(format!("asm enable policy {waf}"))];
    match spec.get("actions") {
        None => {}
        Some(Json::Array(more)) => actions.extend(more.iter().cloned()),
        Some(_) => return Err(invalid(format!("{through} needs a list of actions"))),
    }
    let mut rule: Map<String, Json> = spec.clone().into_iter().collect();
    rule.insert("actions".into(), actions.into());
    let fields = super::tables::rule_fields(through, &rule, schema)?;
    let waf_actions = match fields.get("actions") {
        Some(Value::Text(text)) => text.lines().filter(|line| line.starts_with("asm ")).count(),
        _ => 0,
    };
    if waf_actions != 1 {
        return Err(invalid(format!(
            "{through} gets its asm action from the bridge, so remove the other one"
        )));
    }
    Ok(fields)
}

/// The literal fields of an entry of a kind.
fn fields(schema: &Schema, kind: &Kind, spec: &BTreeMap<String, Json>) -> Result<Fields, Problem> {
    let known = schema
        .get(kind)
        .ok_or_else(|| invalid(format!("the catalogue has no kind {}", kind.path())))?;
    spec.iter()
        .map(|(name, value)| {
            let field = known
                .get(name)
                .filter(|field| !field.device)
                .ok_or_else(|| invalid(format!("{} has no writable field {name}", kind.path())))?;
            Ok((name.as_str().into(), literal(kind, field, value)?))
        })
        .collect()
}

/// The destination of a virtual server as a DNS server names it: without the
/// partition. A route domain has no meaning on another device.
fn destination(target: &Instance<'_>) -> Option<Json> {
    let text = target.component.spec.get("destination")?.as_str()?;
    let address = text.rsplit('/').next()?;
    (!address.is_empty() && !address.contains('%')).then(|| address.into())
}

pub(super) fn resolve(
    consumer: &Instance<'_>,
    inputs: &Inputs<'_>,
    schema: &Schema,
    authority: &str,
) -> Result<Vec<Bridge>, Problem> {
    let id = &consumer.id;
    let key = &inputs.keys[id];
    let mut found: Vec<Bridge> = Vec::new();
    for declared in &consumer.component.bridges {
        let refuse = |message: String| invalid(format!("component {id} bridge: {message}"));
        let kind = key.kind.path();
        if kind == "ltm/virtual" && declared.through == POLICY_RULE {
            found.push(policy_rule(consumer, declared, inputs, schema, authority)?);
            continue;
        }
        if !kind.starts_with("gtm/pool/") || declared.through != SERVER_ENTRY {
            return Err(refuse(format!(
                "no pack bridges {kind} through {}",
                declared.through
            )));
        }
        let managed = match declared.management {
            Management::Managed => true,
            Management::Borrowed if declared.spec.is_empty() && declared.member.is_empty() => false,
            Management::Borrowed => {
                return Err(refuse(BORROWED_FIELDS.into()));
            }
            _ => return Err(refuse(MANAGEMENT.into())),
        };
        let targets: Vec<_> = inputs
            .instances
            .get(declared.to.as_str())
            .ok_or_else(|| refuse(format!("unknown component {}", declared.to)))?
            .iter()
            .filter(|target| target.aligned_with(consumer))
            .collect();
        if targets.is_empty() {
            return Err(refuse(format!("no aligned instance of {}", declared.to)));
        }
        for target in targets {
            let native = &inputs.keys[&target.id];
            if native.kind.path() != "ltm/virtual" {
                return Err(refuse(format!("{} is not a virtual server", target.id)));
            }
            let mut bindings = consumer.bindings.clone();
            bindings.extend(target.bindings.clone());
            let server = render_name(id, &declared.name, &bindings)?;
            let entry = declared.entry.as_deref().map_or_else(
                || Ok(native.name.as_deref().unwrap_or_default().to_owned()),
                |entry| render_name(id, entry, &bindings),
            )?;
            if !full_path(&server) || !full_path(&entry) {
                return Err(refuse("needs explicit native partition paths".into()));
            }
            let through = ObjectRef::new("gtm/server", &server).part(SERVER_ENTRY, &entry);
            if found.iter().any(|bridge| bridge.through == through) {
                return Err(refuse(format!("{through} is the bridge of two targets")));
            }
            let member = key.clone().part(
                format!("{kind}/members").as_str(),
                &format!("{server}:{entry}"),
            );
            let creates = if managed {
                let mut spec = declared.spec.clone();
                if !spec.contains_key("destination") {
                    let address = destination(target).ok_or_else(|| {
                        refuse(format!(
                            "{through} needs a destination, because {} gives no literal address",
                            target.id
                        ))
                    })?;
                    spec.insert("destination".into(), address);
                }
                Some([
                    fields(schema, &through.kind, &spec)?,
                    fields(schema, &member.kind, &declared.member)?,
                ])
            } else {
                None
            };
            found.push(Bridge {
                consumer: id.clone(),
                member,
                creates,
                through,
                provider: target.id.clone(),
                // A borrowed target without a role is on the consumer.
                authority: inputs.locations[&target.id].unwrap_or(authority).to_owned(),
                target: native.clone(),
            });
        }
    }
    Ok(found)
}

/// The authorities of a compiled document, each one after those that its
/// bridges need.
///
/// # Errors
/// The bridges of two authorities need each other.
pub fn authority_order(plans: &BTreeMap<String, Workload>) -> Result<Vec<String>, Problem> {
    let mut order: Vec<String> = Vec::new();
    let mut waiting: BTreeSet<&str> = plans.keys().map(String::as_str).collect();
    while !waiting.is_empty() {
        let next = waiting
            .iter()
            .copied()
            .find(|authority| {
                plans[*authority].bridges.iter().all(|bridge| {
                    bridge.authority == *authority || !waiting.contains(bridge.authority.as_str())
                })
            })
            .ok_or_else(|| invalid("the bridges between the authorities contain a cycle"))?;
        waiting.remove(next);
        order.push(next.to_owned());
    }
    Ok(order)
}
