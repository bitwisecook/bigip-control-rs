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
    // File-object keys prefix their physical path with a file kind.
    let file = (object.kind.path() == crate::baseline::file_objects::KIND)
        .then(|| crate::baseline::file_objects::FileObject::from_key(object))
        .flatten();
    let name = file
        .as_ref()
        .map(|file| file.name.as_str())
        .or(object.name.as_deref())?;
    let partition = match object.kind.path().as_str() {
        KIND => return None,
        "auth/partition" => name.trim_start_matches('/'),
        _ => name.strip_prefix('/')?.split('/').next()?,
    };
    // A scoped configuration save can persist every object in a partition.
    let is_inside = name.trim_start_matches('/').contains('/')
        || matches!(
            object.kind.path().as_str(),
            "auth/partition" | "sys/folder" | "sys/config"
        );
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
    /// The object, to find it in a view.
    #[must_use]
    pub fn object(&self) -> ObjectRef {
        ObjectRef::new(&*self.kind.replace(' ', "/"), &self.path)
    }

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
    /// The stored declaration with only the tenant, because a request for
    /// another tenant changes the rest, also the version of the schema. `None`
    /// if AS3 does not know the tenant, or if the declaration has a secret.
    pub declaration: Option<Json>,
    /// Each application of a stored declaration that has a secret.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub applications: BTreeMap<String, StoredApplication>,
}

/// One application of a stored declaration.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct StoredApplication {
    /// Whether FAST made it.
    pub of_fast: bool,
    /// A declaration with only this application. `None` if it has a secret.
    pub declaration: Option<Json>,
}

impl Stored {
    /// The applications of the tenant, by name.
    #[must_use]
    pub fn applications(&self, tenant: &str) -> BTreeMap<String, StoredApplication> {
        match &self.declaration {
            Some(declaration) => applications(tenant, declaration, |_| false),
            None => self.applications.clone(),
        }
    }
}

/// The applications of a stored declaration. `has_secret` gets a declaration
/// with only one of them.
#[must_use]
pub fn applications(
    tenant: &str,
    declaration: &Json,
    has_secret: impl Fn(&Json) -> bool,
) -> BTreeMap<String, StoredApplication> {
    let all = declaration[tenant].as_object().into_iter().flatten();
    let all = all.filter(|(_, block)| block["class"] == "Application");
    all.map(|(name, block)| {
        let one = serde_json::json!({
            "class": "ADC",
            tenant: {"class": "Tenant", name: block},
        });
        let stored = StoredApplication {
            of_fast: block["constants"]["fast"].is_object(),
            declaration: (!has_secret(&one)).then_some(one),
        };
        (name.clone(), stored)
    })
    .collect()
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
    /// Puts one application of FAST in the tenant, or takes it out. The driver
    /// sends the others as AS3 has them.
    Application {
        name: String,
        /// A declaration with only this application, and a token in place of
        /// each secret. `None` takes the application out.
        declaration: Option<Json>,
    },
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
            (
                Action::Deploy(one)
                | Action::Restore(one)
                | Action::Application {
                    declaration: Some(one),
                    ..
                },
                Some(name),
            ) => files::FileNames::of(name, one),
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
    let request = of_operation(operation);
    let others = request.as_ref().and_then(|request| match &request.action {
        Action::Application { name, .. } => Some(format!(
            "the request also has each other application of the tenant, as AS3 has it. This shows only {name}"
        )),
        _ => None,
    });
    let review = request.and_then(|request| request.review);
    let changes = review.into_iter().flat_map(|review| review.changes);
    let effect = |one: ObjectChange| {
        let is_open = one.is_only_secrets();
        let what = match one.effect {
            _ if is_open => "can't compare the secret of",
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
    others.into_iter().chain(changes.map(effect)).collect()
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
        if let Action::Application { name, declaration } = action
            && let Some(refused) = self.not_ours(name, declaration.is_none(), found)
        {
            return Some(refused);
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

    /// Why FAST does not own an application, or why it cannot go alone.
    fn not_ours(&self, name: &str, is_removal: bool, found: &Stored) -> Option<Plan> {
        let all = found.applications(self.name);
        let refused = |class, code, message| Some(self.blocked(class, code, message));
        if found.partition && found.lock_key.is_none() {
            return refused(
                Class::Conflict,
                "bigip.preview.state",
                format!(
                    "AS3 does not know the tenant of the partition /{}, so its other objects would go",
                    self.name
                ),
            );
        }
        match all.get(name) {
            Some(one) if !one.of_fast => refused(
                Class::Conflict,
                "bigip.ownership.other",
                format!("FAST did not make the application {name} of {}", self.name),
            ),
            Some(_) if is_removal && all.len() == 1 => refused(
                Class::Conflict,
                "bigip.preview.state",
                format!(
                    "{name} is the last application of {}: retire the tenant",
                    self.name
                ),
            ),
            _ => None,
        }
    }

    /// The request that gives the earlier state back, and what it cannot give
    /// back.
    fn inverse(&self, action: &Action, review: &Review, found: &Stored) -> (Change, Vec<Problem>) {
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
        }
        let back = match action {
            Action::Application { name: one, .. } => {
                let earlier = found.applications(name).remove(one);
                let declaration = earlier.map(|earlier| earlier.declaration);
                (declaration != Some(None)).then(|| Action::Application {
                    name: one.clone(),
                    declaration: declaration.flatten(),
                })
            }
            _ => found.declaration.clone().map(Action::Restore),
        };
        if back.is_none() && lost.is_empty() {
            lost.push(self.irreversible(format!(
                "the stored declaration of {name} has a secret, and this library does not keep it"
            )));
        }
        match back {
            Some(action) if lost.is_empty() => {
                let request = Request {
                    action,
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
    let is_absent = match &request.action {
        Action::Remove => found == Stored::default(),
        Action::Application {
            name,
            declaration: None,
        } => {
            let is_known = found.lock_key.is_some() || !found.partition;
            is_known && !found.applications(tenant.name).contains_key(name)
        }
        _ => false,
    };
    if is_absent {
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
    let (inverse, irreversible) = tenant.inverse(&request.action, review, &found);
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
