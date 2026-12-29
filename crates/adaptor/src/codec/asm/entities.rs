// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The attack signatures and the signature sets, which belong to the device and
//! not to a policy. A name finds one. Every change to one is one bulk task, as
//! for a policy, and there is nothing to apply.

use bigip_call::{Call, Class, Problem};
use bigip_driver_rest::{encode, page_items};
use bigip_object::{Kind, ObjectRef, Observation};
use bigip_planner::{Change, Operation};
use bigip_transport::HttpExchange;
use serde_json::{Value as Json, json};

use super::{AsmCodec, plain_part, put, rest_name, rest_step, unreadable, waf_change};
use crate::port::{Guarantee, Step};
use crate::{Batch, Native};

/// The kinds of the entities of the device.
pub(super) const KINDS: [&str; 2] = ["asm/signature-sets", "asm/signatures"];

/// The placeholder of the entity in a step.
const ENTITY: &str = "{entity}";

/// True for an entity of the device.
pub(super) fn is_entity(kind: &Kind) -> bool {
    KINDS.contains(&kind.path().as_str())
}

/// Whether a failed bulk task takes the change back. It keeps a new or changed
/// signature, also with `isTransaction` (lab reads of 21.1.0.4).
pub(super) fn is_undone(kind: &Kind) -> bool {
    kind.path() != "asm/signatures"
}

pub(super) fn guarantee(kind: &Kind) -> Guarantee {
    if is_undone(kind) {
        Guarantee::Atomic
    } else {
        Guarantee::PerStep
    }
}

fn route(kind: &Kind) -> String {
    format!("/mgmt/tm/{}", kind.path())
}

fn input(kind: &Kind, mut item: Json) -> Result<Native, Problem> {
    if let Some(fields) = item.as_object_mut() {
        fields.remove("id");
        // The service finds these by the filter, and there can be thousands.
        if fields.get("type").is_some_and(|it| it == "filter-based") {
            fields.remove("signatureReferences");
        }
    }
    let name = plain_part(kind, &mut item);
    let name = name.ok_or_else(|| unreadable(format!("an entity of {kind} has no name")))?;
    item["fullPath"] = json!(name);
    let input = crate::codec::rest::read_object(kind, &item, crate::schema())
        .map_err(|error| unreadable(error.to_string()))?;
    Ok(Native {
        input,
        revision: None,
    })
}

/// The steps of the operations on one entity.
pub(super) fn steps(
    key: &ObjectRef,
    baseline: Option<&Observation>,
    ops: &[&Operation],
) -> Result<Vec<Step>, Problem> {
    let kind = &key.kind;
    let name = key.name.as_deref().unwrap_or_default();
    // The filter of the service has no form for a quote.
    if name.contains('\'') {
        return Err(super::unsupported(
            key,
            "the WAF service does not find a name with an apostrophe".into(),
        ));
    }
    let shipped = baseline
        .and_then(|it| it.field("user-defined").value().cloned())
        .is_some_and(|value| value == false.into());
    if shipped {
        return Err(super::unsupported(
            key,
            format!("{key} comes with BIG-IP: only a user-defined one can change"),
        ));
    }
    let path = format!("{}/{ENTITY}", route(kind));
    let mut steps = Vec::new();
    let mut body = json!({});
    for op in ops {
        match (&op.change, op.field.as_deref()) {
            (Change::Create(fields), None) => {
                let mut new = json!({});
                for (field, value) in fields {
                    let value = waf_change(kind, key, field, &Change::Set(value.clone()))?;
                    put(&mut new, &rest_name(kind, field), value);
                }
                new["name"] = json!(name);
                steps.push(rest_step("POST", route(kind), new));
            }
            (Change::Delete, None) => steps.push(rest_step("DELETE", path.clone(), Json::Null)),
            (change, Some(field)) => {
                let value = waf_change(kind, key, field, change)?;
                put(&mut body, &rest_name(kind, field), value);
            }
            _ => {
                return Err(super::unsupported(key, format!("{key} has no such change")));
            }
        }
    }
    if body != json!({}) {
        steps.push(rest_step("PATCH", path, body));
    }
    Ok(steps)
}

impl<X: HttpExchange> AsmCodec<X> {
    fn entity(&self, call: &Call, key: &ObjectRef) -> Result<Option<Json>, Problem> {
        let route = route(&key.kind);
        let name = key.name.as_deref().unwrap_or_default();
        let filter = encode(&format!("name eq '{name}'"));
        let mut reply = self
            .driver
            .get(call, &format!("{route}?%24filter={filter}"))?;
        let items = page_items(&mut reply, &route)?;
        Ok(items.into_iter().find(|item| item["name"] == *name))
    }

    /// Reads one entity into the batch, or records it absent.
    pub(super) fn read_entity(
        &self,
        call: &Call,
        key: &ObjectRef,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        match self.entity(call, key)? {
            Some(item) => batch.inputs.push(input(&key.kind, item)?),
            None => batch.absent.push(key.clone()),
        }
        Ok(())
    }

    /// Reads every entity of a kind into the batch.
    pub(super) fn read_entities(
        &self,
        call: &Call,
        kind: &Kind,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        for item in self.driver.collection(call, &route(kind))? {
            batch.inputs.push(input(kind, item)?);
        }
        Ok(())
    }

    /// The path of a step with the identifier of the entity.
    pub(super) fn entity_path(
        &self,
        call: &Call,
        key: &ObjectRef,
        path: &str,
    ) -> Result<String, Problem> {
        if !path.contains(ENTITY) {
            return Ok(path.to_owned());
        }
        let item = self.entity(call, key)?;
        let id = item.as_ref().and_then(|item| item["id"].as_str());
        let id = id.ok_or_else(|| {
            Problem::new(
                Class::NotFound,
                "bigip.waf.part",
                format!("{key} does not exist"),
            )
            .delivered(bigip_call::Delivery::NotSent)
        })?;
        Ok(path.replace(ENTITY, id))
    }
}
