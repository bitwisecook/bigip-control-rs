// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Semantic operations on the tenants of AS3.
//!
//! AS3 owns the whole partition of a tenant, and it deletes each object there
//! that the declaration does not have. Only a comparison on the device shows
//! those objects, so each operation has the review of such a comparison.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Class, Problem, secret::is_secret_field};
use bigip_object::{ObjectRef, Observation, Presence, Value};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::{Change, Edit, FieldPath, Operation, Plan, Requirement, blocker};

pub mod files;

/// The internal kind of a tenant.
pub const KIND: &str = "sys/as3-tenant";
/// The field with the [`Stored`] state of a tenant.
pub const STATE: &str = "state";
/// The field that takes a [`Request`].
pub const REQUEST: &str = "request";

/// The key of a tenant. `None` for a name that is not one of a partition that
/// AS3 can own.
#[must_use]
pub fn key(tenant: &str) -> Option<ObjectRef> {
    let is_name = !tenant.is_empty()
        && tenant != "Common"
        && !tenant.contains('/')
        && !tenant.chars().any(|c| c.is_control() || c.is_whitespace());
    is_name.then(|| ObjectRef::new(KIND, &format!("/{tenant}")))
}

/// The tenant of a key.
#[must_use]
pub fn tenant(of: &ObjectRef) -> Option<&str> {
    let name = of.name.as_deref()?.strip_prefix('/')?;
    (key(name).as_ref() == Some(of)).then_some(name)
}

/// The tenant whose partition an object is in, or that partition itself. `None`
/// for an object in `/Common` or in no partition.
#[must_use]
pub fn partition_of(object: &ObjectRef) -> Option<ObjectRef> {
    let object = crate::root(object);
    let name = object.name.as_deref()?;
    let partition = match object.kind.path().as_str() {
        KIND => return None,
        "auth/partition" => name.trim_start_matches('/'),
        _ => name.strip_prefix('/')?.split('/').next()?,
    };
    // A bare name after `/`, such as a module, is of a folder at most.
    let is_inside = name.trim_start_matches('/').contains('/')
        || matches!(object.kind.path().as_str(), "auth/partition" | "sys/folder");
    is_inside.then(|| key(partition)).flatten()
}

/// What a deployment does with an object.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Create,
    Change,
    Delete,
}

/// One object of a difference, without a value.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct ObjectChange {
    pub effect: Effect,
    /// The kind in tmsh, such as `ltm virtual`.
    pub kind: String,
    /// The full path. A folder has no `/` at its end.
    pub path: String,
    /// The names of the properties that change, in tmsh.
    pub properties: BTreeSet<String>,
}

impl ObjectChange {
    /// Whether the object is in the partition of the tenant, or is that
    /// partition.
    #[must_use]
    pub fn is_in(&self, tenant: &str) -> bool {
        let rest = self.path.strip_prefix('/');
        let rest = rest.and_then(|path| path.strip_prefix(tenant));
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    /// Whether only secrets differ. AS3 encrypts a secret again for each
    /// request, so such a difference does not say that the secret is another.
    #[must_use]
    pub fn is_only_secrets(&self) -> bool {
        self.effect == Effect::Change
            && !self.properties.is_empty()
            && self.properties.iter().all(|name| is_secret_field(name))
    }

    /// A node that pools of more than one tenant can share.
    fn is_shared_node(&self) -> bool {
        self.kind == "ltm node" && self.path.starts_with("/Common/")
    }
}

/// What the device has for a tenant.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct Stored {
    /// Whether the partition is on the device.
    pub partition: bool,
    /// The key of the stored declaration. `None` if AS3 does not know the
    /// tenant.
    pub lock_key: Option<String>,
    /// The stored declaration. `None` if AS3 does not know the tenant, or if
    /// the declaration has a secret.
    pub declaration: Option<Json>,
}

/// The result of the comparisons that a preview made on the device.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Review {
    /// The version and the release of AS3, such as `3.56.0-10`.
    pub version: String,
    /// The key of the stored declaration at the time of the comparison.
    pub lock_key: Option<String>,
    /// What the request does.
    pub changes: Vec<ObjectChange>,
    /// How the device differs from the stored declaration before the request:
    /// what a new deployment of that declaration would do. Empty if AS3 does
    /// not know the tenant.
    pub drift: Vec<ObjectChange>,
}

/// What AS3 does with the tenant.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Deploys this declaration, with a token in place of each secret.
    Deploy(Json),
    /// Deploys a declaration that the device stored earlier.
    Restore(Json),
    /// Removes the tenant with each object in its partition.
    Remove,
}

/// The value of [`REQUEST`].
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Request {
    pub action: Action,
    /// `None` for an undo that the device did not compare yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
}

impl Request {
    /// The edit for the tenant.
    #[must_use]
    pub fn edit(&self, key: ObjectRef) -> Edit {
        Edit::Set {
            key,
            path: FieldPath::new([REQUEST]),
            value: self.value(),
        }
    }

    /// The names of the temporary files that the request makes.
    #[must_use]
    pub fn file_names(&self, key: &ObjectRef) -> files::FileNames {
        match (&self.action, tenant(key)) {
            (Action::Deploy(one) | Action::Restore(one), Some(name)) => {
                files::FileNames::of(name, one)
            }
            _ => files::FileNames::default(),
        }
    }

    fn value(&self) -> Value {
        Value::Text(serde_json::json!(self).to_string().into())
    }

    fn of_value(value: &Value) -> Option<Self> {
        match value {
            Value::Text(text) => serde_json::from_str(text).ok(),
            _ => None,
        }
    }
}

/// The request that one operation has.
#[must_use]
pub fn of_operation(operation: &Operation) -> Option<Request> {
    tenant(&operation.target)?;
    match (operation.field.as_deref(), &operation.change) {
        (Some(REQUEST), Change::Set(value)) => Request::of_value(value),
        _ => None,
    }
}

/// What the request of an operation does with each object, for a preview.
#[must_use]
pub fn effects(operation: &Operation) -> Vec<String> {
    let review = of_operation(operation).and_then(|request| request.review);
    let changes = review.into_iter().flat_map(|review| review.changes);
    let effect = |one: ObjectChange| {
        let what = match one.effect {
            Effect::Create => "create",
            Effect::Change => "change",
            Effect::Delete => "delete",
        };
        let mut text = format!("effect: {what} {} {}", one.kind, one.path);
        if !one.properties.is_empty() {
            let names: Vec<_> = one.properties.into_iter().collect();
            text = format!("{text} ({})", names.join(", "));
        }
        text
    };
    changes.map(effect).collect()
}

/// The request of an edit.
#[must_use]
pub fn of_edit(edit: &Edit) -> Option<Request> {
    tenant(edit.key())?;
    match edit {
        Edit::Set { path, value, .. } if *path == FieldPath::new([REQUEST]) => {
            Request::of_value(value)
        }
        _ => None,
    }
}

/// The state that a read recorded for the tenant.
#[must_use]
pub fn stored(baseline: &Observation) -> Option<Stored> {
    match baseline.presence {
        Presence::Absent => Some(Stored::default()),
        Presence::Present => match baseline.field(STATE).value() {
            Some(Value::Text(text)) => serde_json::from_str(text).ok(),
            _ => None,
        },
        Presence::Unknown(_) => None,
    }
}

fn names<'a>(changes: impl IntoIterator<Item = &'a ObjectChange>) -> String {
    let all: Vec<_> = changes
        .into_iter()
        .map(|change| format!("{} {}", change.kind, change.path))
        .collect();
    all.join(", ")
}

/// The problems of one tenant.
struct Tenant<'a> {
    key: &'a ObjectRef,
    name: &'a str,
}

impl Tenant<'_> {
    fn blocked(&self, class: Class, code: &'static str, message: impl Into<String>) -> Plan {
        Plan {
            blockers: vec![blocker(class, code, message.into(), self.key)],
            ..Plan::default()
        }
    }

    fn irreversible(&self, message: String) -> Problem {
        blocker(
            Class::Unsupported,
            "bigip.preview.irreversible",
            message,
            self.key,
        )
    }

    /// Why the review does not permit the request on this state.
    fn refused(&self, action: &Action, review: &Review, found: &Stored) -> Option<Plan> {
        if review.lock_key != found.lock_key {
            return Some(self.blocked(
                Class::Stale,
                "bigip.preview.changed",
                format!(
                    "the stored declaration of {} changed after the comparison: compare again",
                    self.name
                ),
            ));
        }
        if *action == Action::Remove && found.lock_key.is_none() && found.partition {
            return Some(self.blocked(
                Class::Conflict,
                "bigip.preview.state",
                format!(
                    "AS3 does not know the tenant of the partition /{0}, so a removal leaves the partition: deploy the declaration of {0} again, then remove it",
                    self.name
                ),
            ));
        }
        let mut outside = review.changes.iter();
        let outside = outside.find(|one| !one.is_in(self.name) && !one.is_shared_node());
        outside.map(|one| {
            self.blocked(
                Class::Conflict,
                "bigip.ownership.other",
                format!(
                    "the request changes {} {}, which is not in the partition /{}",
                    one.kind, one.path, self.name
                ),
            )
        })
    }

    /// The request that gives the earlier state back, and what it cannot give
    /// back.
    fn inverse(&self, review: &Review, found: &Stored) -> (Change, Vec<Problem>) {
        let name = self.name;
        let mut lost = Vec::new();
        let is_new = !found.partition && found.lock_key.is_none();
        if is_new {
            let request = Request {
                action: Action::Remove,
                review: None,
            };
            return (Change::Set(request.value()), lost);
        }
        let drift = |one: &&ObjectChange| !one.is_only_secrets();
        let deleted = |one: &&ObjectChange| one.effect == Effect::Delete;
        if found.lock_key.is_none() {
            lost.push(self.irreversible(format!(
                "the partition /{name} is there and AS3 does not know it, so nothing can give its earlier state back"
            )));
            for one in review.changes.iter().filter(deleted) {
                lost.push(self.irreversible(format!("AS3 deletes {} {}", one.kind, one.path)));
            }
        } else if review.drift.iter().any(|one| drift(&one)) {
            lost.push(self.irreversible(format!(
                "the device differs from the stored declaration of {name}, so that declaration does not give the earlier state back: {}",
                names(review.drift.iter().filter(drift))
            )));
        } else if found.declaration.is_none() {
            lost.push(self.irreversible(format!(
                "the stored declaration of {name} has a secret, and this library does not keep it"
            )));
        }
        match &found.declaration {
            Some(declaration) if lost.is_empty() => {
                let request = Request {
                    action: Action::Restore(declaration.clone()),
                    review: None,
                };
                (Change::Set(request.value()), lost)
            }
            _ => (Change::Irreversible, lost),
        }
    }
}

pub(crate) fn plan(baselines: &BTreeMap<ObjectRef, Observation>, edits: &[Edit]) -> Plan {
    let mut plan = Plan::default();
    for edit in edits.iter().filter(|edit| !edit.is_requirement()) {
        let one = plan_tenant(baselines, edits, edit);
        plan.operations.extend(one.operations);
        plan.requirements.extend(one.requirements);
        plan.blockers.extend(one.blockers);
        plan.irreversible.extend(one.irreversible);
    }
    plan
}

fn plan_tenant(baselines: &BTreeMap<ObjectRef, Observation>, edits: &[Edit], edit: &Edit) -> Plan {
    let key = edit.key();
    let request = of_edit(edit);
    let same = edits.iter().filter(|one| one.key() == key).count();
    let (Some(name), Some(request), 1) = (tenant(key), request, same) else {
        return Plan {
            blockers: vec![blocker(
                Class::Invalid,
                "bigip.preview.path",
                "a plan has one AS3 request for each tenant, and no other change with it".into(),
                key,
            )],
            ..Plan::default()
        };
    };
    let tenant = Tenant { key, name };
    let Some(baseline) = baselines.get(key) else {
        return Plan {
            requirements: vec![Requirement::Read(key.clone())],
            ..Plan::default()
        };
    };
    let Some(found) = stored(baseline) else {
        return tenant.blocked(
            Class::Stale,
            "bigip.preview.incomplete-baseline",
            format!("the read did not prove what AS3 has for {name}"),
        );
    };
    let is_removal = request.action == Action::Remove;
    if is_removal && found == Stored::default() {
        return Plan::default();
    }
    let Some(review) = &request.review else {
        return tenant.blocked(
            Class::Stale,
            "bigip.preview.incomplete-baseline",
            format!("the request for {name} needs a comparison on the device first"),
        );
    };
    if let Some(refused) = tenant.refused(&request.action, review, &found) {
        return refused;
    }
    if !is_removal && review.changes.is_empty() {
        return Plan::default();
    }
    let (inverse, irreversible) = tenant.inverse(review, &found);
    Plan {
        operations: vec![Operation {
            target: key.clone(),
            field: Some(REQUEST.into()),
            change: Change::Set(request.value()),
            inverse,
        }],
        irreversible,
        ..Plan::default()
    }
}

#[cfg(test)]
mod tests;
