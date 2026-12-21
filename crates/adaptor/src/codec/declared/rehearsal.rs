// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Exercises the Declarative API codec on an in-memory appliance.

use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use bigip_application::declared::{ApplicationPath, Declaration, Member};
use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem};
use bigip_object::{FieldState, Observation, Presence, Provenance, Value};
use bigip_planner::{Change, Operation};
use bigip_transport::{HttpExchange, HttpReply, HttpRequest, lost_reply};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json, json};

use super::{
    APPLICATIONS, Action, Blocker, Check, Comparison, DeclaredCodec, FIELD, KIND, ObjectRef,
    ObservedApplication, Plan, application_path, units,
};
use crate::port::{ChangeSet, Outcome, Receipt, Recorder, Unit};

const NAME: &str = "rehearsal";
const VERSION: &str = "0.0.0";

/// What goes wrong when the rehearsal receives a declaration.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Fault {
    /// The simulated device refuses the change.
    Refuse,
    /// The simulated device makes the change and loses its reply.
    LoseResponse,
}

/// The change the rehearsal acknowledged, or one that needed no request.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Applied {
    pub device: DeviceIdentity,
    pub application: ApplicationPath,
    pub action: Action,
    pub comparison: Option<Comparison>,
}

/// A rehearsal that was blocked, refused or left without an attributable reply.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ApplyError {
    #[error(transparent)]
    Appliance(#[from] Box<Problem>),
    #[error("{application} was not changed: {}", blocker_text(blockers))]
    Blocked {
        application: ApplicationPath,
        blockers: Vec<Blocker>,
    },
    #[error(
        "the device refused the change to {application}{}",
        markup_note(markup)
    )]
    Refused {
        application: ApplicationPath,
        markup: Vec<Member>,
        #[source]
        cause: Box<Problem>,
    },
    #[error("the result of the change to {application} is not known: {reason}")]
    Uncertain {
        application: ApplicationPath,
        reason: String,
        observed: Option<Box<ObservedApplication>>,
    },
}

impl From<Problem> for ApplyError {
    fn from(error: Problem) -> Self {
        Self::Appliance(Box::new(error))
    }
}

impl ApplyError {
    /// Returns how far the change came.
    #[must_use]
    pub const fn delivery(&self) -> Delivery {
        match self {
            Self::Appliance(_) | Self::Blocked { .. } => Delivery::NotSent,
            Self::Refused { .. } => Delivery::Answered,
            Self::Uncertain { .. } => Delivery::MaybeDelivered,
        }
    }
}

fn blocker_text(blockers: &[Blocker]) -> String {
    blockers
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

fn markup_note(markup: &[Member]) -> String {
    if markup.is_empty() {
        return String::new();
    }
    let names = markup.iter().map(ToString::to_string).collect::<Vec<_>>();
    format!(
        " (a possible cause is <, > or & in {}: some versions refuse these characters in a declaration)",
        names.join(", ")
    )
}

fn has_markup(value: &Json) -> bool {
    match value {
        Json::String(text) => text.contains(['<', '>', '&']),
        Json::Array(values) => values.iter().any(has_markup),
        Json::Object(fields) => fields.values().any(has_markup),
        _ => false,
    }
}

/// A device in memory. Requests, unit construction and readback use the
/// Declarative API codec. The simulation makes no connections and grants its
/// own write qualification. A successful rehearsal establishes fixture
/// behavior only.
///
/// ```
/// use bigip_adaptor::codec::declared::{Plan, Rehearsal};
/// use bigip_application::declared::Declaration;
///
/// let desired = Declaration::parse(r#"{
///   "partition": "Common", "name": "shop", "resources": [
///     {"kind": "tm:ltm:pool", "properties": {"name": "web"}}
///   ]
/// }"#)?;
/// let plan = Plan::new(None, Some(desired))?;
/// let appliance = Rehearsal::new(None);
/// let outcome = appliance.apply(&plan)?;
/// assert_eq!(outcome.application.to_string(), "/Common/shop");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Default)]
pub struct Rehearsal {
    run: Mutex<()>,
    applications: Mutex<BTreeMap<ApplicationPath, Held>>,
    fault: Option<Fault>,
}

#[derive(Debug)]
struct Held {
    declaration: Declaration,
    generation: u64,
}

impl Rehearsal {
    /// Starts with the supplied application, or an empty device. Each partition exists.
    #[must_use]
    pub fn new(current: Option<Declaration>) -> Self {
        let applications = current
            .into_iter()
            .map(|declaration| {
                (
                    declaration.application().clone(),
                    Held {
                        declaration,
                        generation: 1,
                    },
                )
            })
            .collect();
        Self {
            applications: Mutex::new(applications),
            ..Self::default()
        }
    }

    /// Injects a fault into the simulated device's write responses.
    #[must_use]
    pub fn with_fault(mut self, fault: Fault) -> Self {
        self.fault = Some(fault);
        self
    }

    /// Checks the plan against the application currently held in memory.
    ///
    /// # Errors
    /// The problem of reading the fixture with the workload codec.
    pub fn check(&self, plan: &Plan) -> Result<Check, Problem> {
        let _run = lock(&self.run);
        let wire = Fixture::new(self, plan);
        let codec = DeclaredCodec::new(&wire);
        let observed = codec.observe_plan(&Call::new(), plan)?;
        Ok(observed.check(plan, true))
    }

    /// Plans and submits one unit and then reads the fixture back.
    ///
    /// # Errors
    /// A blocked or refused rehearsal or an outcome without an attributable reply.
    pub fn apply(&self, plan: &Plan) -> Result<Applied, ApplyError> {
        let _run = lock(&self.run);
        let application = plan.application();
        let call = Call::new();
        let wire = Fixture::new(self, plan);
        let codec = DeclaredCodec::new(&wire);
        let before = codec.observe_plan(&call, plan)?.check(plan, true);
        if !before.is_ready() {
            return Err(ApplyError::Blocked {
                application: application.clone(),
                blockers: before.blockers,
            });
        }
        let applied = |comparison| Applied {
            device: before.device.clone(),
            application: application.clone(),
            action: plan.action(),
            comparison,
        };
        let Some(unit) = self.unit(plan)? else {
            return Ok(applied(before.comparison));
        };
        let uncertain = |reason| ApplyError::Uncertain {
            application: application.clone(),
            reason,
            observed: codec
                .application(&call, application)
                .ok()
                .and_then(|(_, observed)| observed.map(Box::new)),
        };
        match codec.submit(&call, &unit, NAME, &wire) {
            Outcome::Committed { .. } => {
                let (_, after) = codec
                    .application(&call, application)
                    .map_err(|error| uncertain(error.to_string()))?;
                let comparison = after.as_ref().zip(plan.desired()).map(|(after, desired)| {
                    let mut comparison = after.compare(desired);
                    comparison.unconfirmed.extend(after.kept(plan));
                    comparison
                });
                Ok(applied(comparison))
            }
            Outcome::Refused { problem, .. } => Err(ApplyError::Refused {
                application: application.clone(),
                markup: plan
                    .desired()
                    .into_iter()
                    .flat_map(Declaration::resources)
                    .filter(|resource| has_markup(&json!(resource)))
                    .map(bigip_application::declared::Resource::member)
                    .collect(),
                cause: Box::new(problem),
            }),
            Outcome::Satisfied { .. } => Err(uncertain(
                "the declaration was observed after an unacknowledged request".into(),
            )),
            Outcome::InDoubt { cause, .. } => Err(uncertain(cause.to_string())),
            Outcome::NotCommitted { cause, .. } => Err(cause.into()),
            Outcome::LostRace { winner } => {
                Err(uncertain(format!("attempt {winner} made the change")))
            }
        }
    }

    fn unit(&self, plan: &Plan) -> Result<Option<Unit>, Problem> {
        let text = |declaration: &Declaration| Value::Text(json!(declaration).to_string().into());
        let create = |declaration: &Declaration| {
            Change::Create(BTreeMap::from([(FIELD.into(), text(declaration))]))
        };
        let (field, change, inverse) = match (plan.action(), plan.previous(), plan.desired()) {
            (Action::Create, _, Some(desired)) => (None, create(desired), Change::Delete),
            (Action::Replace, Some(previous), Some(desired)) => (
                Some(FIELD.into()),
                Change::Set(text(desired)),
                Change::Set(text(previous)),
            ),
            (Action::Delete, Some(previous), _) => (None, Change::Delete, create(previous)),
            (Action::Unchanged, _, _) => return Ok(None),
            _ => {
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.declared.declaration",
                    "the rehearsal plan is incomplete",
                ));
            }
        };
        let key = ObjectRef::new(KIND, &plan.application().to_string());
        let mut baseline = Observation::present(
            NAME,
            key.clone(),
            Provenance {
                source: "rest".into(),
                revision: None,
                complete: true,
            },
        );
        if let Some(held) = lock(&self.applications).get(plan.application()) {
            baseline.fields.insert(
                FIELD.into(),
                FieldState::explicit(Value::Text(held.response().to_string().into())),
            );
        } else {
            baseline.presence = Presence::Absent;
        }
        Ok(units(&ChangeSet {
            baselines: vec![baseline],
            operations: vec![Operation {
                target: key,
                field,
                change,
                inverse,
            }],
        })?
        .into_iter()
        .next())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The codec's appliance and receipt store for a single fixture run.
struct Fixture<'a> {
    device: &'a Rehearsal,
    partition: &'a str,
    receipt: Mutex<Option<Receipt>>,
}

impl<'a> Fixture<'a> {
    fn new(device: &'a Rehearsal, plan: &'a Plan) -> Self {
        Self {
            device,
            partition: plan.application().partition(),
            receipt: Mutex::new(None),
        }
    }

    fn read(&self, path: &str) -> Option<Json> {
        match path {
            "/mgmt/tm/sys/version" => {
                Some(json!({"entries": {"version": {"nestedStats": {"entries": {
                    "Version": {"description": VERSION}, "Build": {"description": VERSION},
                }}}}}))
            }
            "/mgmt/tm/cm/device" => {
                Some(json!({"items": [{"selfDevice": true, "machineId": NAME}]}))
            }
            "/mgmt/tm/auth/partition" => Some(json!({
                "kind": "tm:auth:partition:partitioncollectionstate",
                "items": [{"name": self.partition}],
            })),
            _ => {
                let applications = lock(&self.device.applications);
                if path == APPLICATIONS {
                    return Some(applications.keys().map(|path| {
                        json!({"name": path.to_string(), "partition": path.partition()})
                    }).collect());
                }
                applications
                    .iter()
                    .find(|(application, _)| path == application_path(&application.to_string()))
                    .map(|(_, held)| held.response())
            }
        }
    }

    fn write(&self, method: &str, path: &str, body: &[u8]) -> Result<(), u16> {
        let mut applications = lock(&self.device.applications);
        let current = applications
            .keys()
            .find(|application| path == application_path(&application.to_string()))
            .cloned();
        if method == "DELETE" {
            applications.remove(&current.ok_or(404u16)?);
            return Ok(());
        }
        let declaration: Declaration = serde_json::from_slice(body).map_err(|_| 400u16)?;
        let application = declaration.application().clone();
        let generation = match (method, current) {
            ("POST", None) if applications.contains_key(&application) => return Err(422),
            ("POST", None) if path == APPLICATIONS => 1,
            ("PUT", Some(current)) if current == application => {
                applications[&current].generation.saturating_add(1)
            }
            ("PUT", None) => return Err(404),
            _ => return Err(400),
        };
        applications.insert(
            application,
            Held {
                declaration,
                generation,
            },
        );
        Ok(())
    }
}

impl Recorder for Fixture<'_> {
    fn receipt(&self, _: &str, receipt: &Receipt) -> Result<(), Problem> {
        *lock(&self.receipt) = Some(receipt.clone());
        Ok(())
    }
}

impl HttpExchange for Fixture<'_> {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        call.check()?;
        let path = request.path.split('?').next().unwrap_or(&request.path);
        if request.method == "GET" {
            return Ok(self
                .read(path)
                .map_or_else(|| refusal(404), |body| response(200, &body)));
        }
        if !matches!(
            lock(&self.receipt).take(),
            Some(
                Receipt::Declaration { sent: true }
                    | Receipt::DeclarationReplacement { device: Some(_) }
                    | Receipt::DeclarationRetirement { .. }
            )
        ) {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.attempt.not-sent",
                "the rehearsal has no declaration receipt",
            ));
        }
        if self.device.fault == Some(Fault::Refuse) {
            return Ok(refusal(400));
        }
        if let Err(status) = self.write(&request.method, path, &request.body) {
            return Ok(refusal(status));
        }
        if self.device.fault == Some(Fault::LoseResponse) {
            return Err(lost_reply("the rehearsal lost the response"));
        }
        let echo = serde_json::from_slice(&request.body).unwrap_or_default();
        Ok(response(200, &echo))
    }
}

impl Held {
    fn response(&self) -> Json {
        let application = self.declaration.application();
        let resource = |kind: &str, path: &str, properties: &Map<String, Json>| {
            let mut properties = properties.clone();
            properties.insert("fullPath".into(), path.into());
            properties.insert("generation".into(), self.generation.into());
            json!({"kind": kind, "name": path, "properties": properties})
        };
        let folder = application.to_string();
        let mut response = json!(self.declaration.settings());
        response["name"] = folder.clone().into();
        response["partition"] = application.partition().into();
        response["resources"] =
            std::iter::once(resource("tm:sys:folder", &folder, &Map::default()))
                .chain(self.declaration.resources().iter().map(|held| {
                    let path = format!("{folder}/{}", held.name());
                    resource(held.kind(), &path, held.properties())
                }))
                .collect();
        response
    }
}

fn response(status: u16, body: &Json) -> HttpReply {
    HttpReply {
        status,
        headers: Vec::new(),
        body: body.to_string().into_bytes(),
    }
}

fn refusal(status: u16) -> HttpReply {
    let message = match status {
        404 => "rehearsal: requested application instance (it) was not found",
        422 => "the application already exists",
        _ => "the rehearsal refused the change",
    };
    response(status, &json!({"code": status, "message": message}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shop(description: &str) -> Declaration {
        serde_json::from_value(json!({
            "partition": "Common", "name": "shop", "resources": [
                {"kind": "tm:ltm:pool", "properties": {"name": "web", "description": description}}
            ]
        }))
        .unwrap()
    }

    #[test]
    fn lost_reply_leaves_an_observed_change_from_one_send() {
        let before = shop("before");
        let after = shop("after");
        let plan = Plan::new(Some(before.clone()), Some(after.clone())).unwrap();
        let rehearsal = Rehearsal::new(Some(before)).with_fault(Fault::LoseResponse);
        let error = rehearsal.apply(&plan).unwrap_err();
        assert_eq!(error.delivery(), Delivery::MaybeDelivered);
        let ApplyError::Uncertain {
            observed: Some(observed),
            ..
        } = error
        else {
            panic!("expected an uncertain result with an observation");
        };
        assert!(observed.compare(&after).is_confirmed());
        assert_eq!(
            lock(&rehearsal.applications)[after.application()].generation,
            2
        );
    }

    #[test]
    fn refusal_keeps_the_baseline_and_an_unchanged_plan_sends_nothing() {
        let before = shop("before");
        let after = shop("after");
        let plan = Plan::new(Some(before.clone()), Some(after)).unwrap();
        let rehearsal = Rehearsal::new(Some(before.clone())).with_fault(Fault::Refuse);
        assert!(matches!(
            rehearsal.apply(&plan),
            Err(ApplyError::Refused { .. })
        ));
        assert_eq!(
            lock(&rehearsal.applications)[before.application()].generation,
            1
        );
        let unchanged = Plan::new(Some(before.clone()), Some(before)).unwrap();
        assert_eq!(
            rehearsal.apply(&unchanged).unwrap().action,
            Action::Unchanged
        );
    }
}
