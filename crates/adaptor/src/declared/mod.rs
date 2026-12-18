// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The codec of the Declarative API.
//!
//! A declared application is one object of the kind `sys/app-service`. Its
//! field `declaration` holds the JSON text of the application: the reply of
//! the device in a baseline, and a declaration in an edit. A create of the
//! object posts the declaration, a set of the field replaces the application,
//! and a delete deletes it with its objects.
//!
//! The device gives no revision for an application and has no transaction,
//! so a unit is one request without a fence, with the guarantee `Atomic`. A
//! lost reply is resolved by a readback alone: the declaration on the device
//! gives `Satisfied`, because nothing tells which attempt made it.
//!
//! [`Plan`] and [`ObservedApplication::compare`] compare declarations with no
//! connection.

mod compare;
mod plan;
#[cfg(test)]
mod tests;

pub use compare::{Comparison, Doubt, ObservedApplication, ObservedResource, Unconfirmed};
pub use plan::{Action, Change, Plan, PlanError, ResourceAction};

use std::collections::BTreeSet;

use bigip_call::{Call, Class, Delivery, Problem};
use bigip_driver_declared::{APPLICATIONS, ApplicationPath, Declaration, DeclaredDriver};
use bigip_object::{Input, Kind, ObjectRef, Observation, Value};
use bigip_planner::Operation;
use bigip_transport::HttpExchange;
use serde_json::{Map, Value as Json};

use crate::port::{
    ChangeSet, Evidence, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Unit,
    baseline_digest, expect, next_check, operation_name,
};
use crate::{Batch, Native};

/// The kind of a declared application.
pub const KIND: &str = "sys/app-service";
/// The field that holds the declaration.
pub const FIELD: &str = "declaration";
/// The route of one declaration.
pub const ROUTE: &str = "route:declared-application:1";

/// The fields of a reply that a declaration cannot contain. A field that ends
/// with `Reference` is also one of them.
const READ_ONLY: &[&str] = &[
    "appService",
    "fullPath",
    "generation",
    "kind",
    "selfLink",
    "subPath",
    "partition",
];

/// The codec of the Declarative API over one REST session.
#[derive(Debug)]
pub struct DeclaredCodec<E> {
    driver: DeclaredDriver<E>,
}

impl<E: HttpExchange> DeclaredCodec<E> {
    /// A codec over the exchange of the REST session.
    pub fn new(exchange: E) -> Self {
        Self {
            driver: DeclaredDriver::new(exchange),
        }
    }

    /// Reads one application into the batch: present with its reply as the
    /// declaration, or absent.
    ///
    /// # Errors
    /// The problem of the driver.
    pub fn read_into(
        &self,
        call: &Call,
        key: &ObjectRef,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        let name = key.name.as_deref().unwrap_or_default();
        match self.driver.read(call, name)? {
            Some(reply) => batch.inputs.push(native(key, &reply)),
            None => batch.absent.push(key.clone()),
        }
        Ok(())
    }

    /// Reads the application again and compares it with the unit.
    fn readback(&self, call: &Call, unit: &Unit) -> Result<Readback, Problem> {
        let name = unit.key.name.as_deref().unwrap_or_default();
        let application = application(&unit.key)?;
        let reply = self.driver.read(call, name)?;
        let Some(desired) = desired(unit)? else {
            return Ok(Readback {
                shows: reply.is_none(),
                drift: reply.map_or_else(Vec::new, |_| vec![name.to_owned()]),
                revision: None,
            });
        };
        let Some(reply) = reply else {
            return Ok(Readback {
                shows: false,
                drift: vec![name.to_owned()],
                revision: None,
            });
        };
        let observed =
            ObservedApplication::from_response(&application, &reply).ok_or_else(|| {
                Problem::new(
                    Class::Integrity,
                    "bigip.declared.reply",
                    format!("the reply for {application} has an unexpected form"),
                )
            })?;
        let comparison = self.confirm(call, &observed, &desired)?;
        let mut drift: Vec<String> = comparison
            .missing
            .iter()
            .map(|m| format!("{name}.{m}"))
            .collect();
        drift.extend(
            comparison
                .unconfirmed
                .iter()
                .map(|u| format!("{name}.{}.{}", u.resource, u.property)),
        );
        Ok(Readback {
            shows: comparison.missing.is_empty(),
            drift,
            revision: revision(&reply),
        })
    }

    /// Compares a declaration with the application. The Declarative API omits
    /// a property that has its default, so each object in doubt is read by
    /// its own path, which has all its properties.
    fn confirm(
        &self,
        call: &Call,
        observed: &ObservedApplication,
        declared: &Declaration,
    ) -> Result<Comparison, Problem> {
        let comparison = observed.compare(declared);
        let doubts: BTreeSet<_> = comparison.unconfirmed.iter().map(|u| &u.resource).collect();
        if doubts.is_empty() {
            return Ok(comparison);
        }
        let mut complete = observed.clone();
        for member in doubts {
            let Some(index) = observed.position(member) else {
                continue;
            };
            let collection = member
                .kind
                .replacen("tm:", "/mgmt/tm/", 1)
                .replace(':', "/");
            let path = observed.resources[index].path.clone();
            if let Some(found) = self.driver.object(call, &collection, &path)? {
                complete.resources[index].properties =
                    found.as_object().cloned().unwrap_or_default();
            }
        }
        Ok(complete.compare(declared))
    }

    fn outcome(&self, call: &Call, unit: &Unit, sent: Problem) -> Outcome {
        match self.readback(call, unit) {
            Ok(read) if read.shows => Outcome::Satisfied {
                readback: Evidence {
                    revision: read.revision,
                    digest: None,
                    drift: read.drift,
                    clear: vec![],
                    audit: None,
                },
            },
            Ok(_) => Outcome::InDoubt {
                next_check: next_check(),
                receipt: Some(Receipt::Declaration { sent: true }),
                cause: sent,
            },
            Err(cause) => Outcome::InDoubt {
                next_check: next_check(),
                receipt: Some(Receipt::Declaration { sent: true }),
                cause,
            },
        }
    }
}

struct Readback {
    shows: bool,
    drift: Vec<String>,
    revision: Option<u64>,
}

/// The native record of one application. The device lists the resources in
/// no fixed order, so the record sorts them by kind and path: two reads of
/// the same application give the same text.
fn native(key: &ObjectRef, reply: &Json) -> Native {
    let mut reply = reply.clone();
    if let Some(resources) = reply["resources"].as_array_mut() {
        resources.sort_by_cached_key(|r| {
            (
                r["kind"].as_str().unwrap_or_default().to_owned(),
                r["properties"]["fullPath"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            )
        });
    }
    let mut input = Input::new(Kind::new(KIND), key.name.as_deref().unwrap_or_default());
    input.words.insert(FIELD.into(), reply.to_string().into());
    Native {
        input,
        revision: revision(&reply),
    }
}

/// The highest generation of the objects of an application. The device gives
/// none for the application itself.
fn revision(reply: &Json) -> Option<u64> {
    reply["resources"]
        .as_array()?
        .iter()
        .filter_map(|r| r["properties"]["generation"].as_u64())
        .max()
}

fn application(key: &ObjectRef) -> Result<ApplicationPath, Problem> {
    key.name
        .as_deref()
        .unwrap_or_default()
        .parse()
        .map_err(|e| {
            Problem::new(Class::Invalid, "bigip.declared.application", format!("{e}"))
                .target(key.to_string())
        })
}

/// A declaration from the text of the field: a declaration as a program
/// wrote it, or the reply of a baseline, which an inverse restores.
fn declaration_of(key: &ObjectRef, text: &str) -> Result<Declaration, Problem> {
    let invalid = |message: String| {
        Problem::new(Class::Invalid, "bigip.declared.declaration", message).target(key.to_string())
    };
    let json: Json = serde_json::from_str(text)
        .map_err(|e| invalid(format!("the declaration is not JSON: {e}")))?;
    let declaration = match serde_json::from_value::<Declaration>(json.clone()) {
        Ok(declaration) => declaration,
        Err(first) => {
            let application = application(key)?;
            let observed = ObservedApplication::from_response(&application, &json)
                .ok_or_else(|| invalid(format!("the declaration is not valid: {first}")))?;
            restorable(&observed)
                .map_err(|e| invalid(format!("the baseline cannot be declared again: {e}")))?
        }
    };
    if declaration.application().to_string() != key.name.as_deref().unwrap_or_default() {
        return Err(invalid(format!(
            "the declaration is for {}, not {key}",
            declaration.application()
        )));
    }
    if bigip_call::secret::tokens(&serde_json::to_value(&declaration).unwrap_or_default())
        .is_ok_and(|found| !found.is_empty())
    {
        return Err(Problem::new(
            Class::Unsupported,
            "bigip.units.secret",
            "a declaration with a secret token needs a secret field of the transaction, which the codec does not resolve yet",
        )
        .target(key.to_string()));
    }
    Ok(declaration)
}

/// The declaration that makes an observed application again: each resource
/// with its properties, without those that only a read has, and with its name
/// in the folder of the application.
fn restorable(observed: &ObservedApplication) -> Result<Declaration, String> {
    let folder = format!("{}/", observed.application);
    let application = observed.application.to_string();
    let resources = observed
        .resources
        .iter()
        // The device lists the folder of the application as a resource.
        .filter(|resource| !(resource.kind == "tm:sys:folder" && resource.path == application))
        .map(|resource| {
            let mut properties: Map<String, Json> = resource
                .properties
                .iter()
                .filter(|(k, _)| !READ_ONLY.contains(&k.as_str()) && !k.ends_with("Reference"))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let name = resource
                .path
                .strip_prefix(&folder)
                .unwrap_or(&resource.path)
                .to_owned();
            properties.insert("name".into(), Json::String(name));
            bigip_driver_declared::Resource::new(&resource.kind, Json::Object(properties))
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    Declaration::new(observed.application.clone(), resources).map_err(|e| e.to_string())
}

/// The declaration that the unit makes, or `None` for a delete.
fn desired(unit: &Unit) -> Result<Option<Declaration>, Problem> {
    let Some(op) = unit.operations.last() else {
        return Ok(None);
    };
    match &op.change {
        bigip_planner::Change::Create(fields) => {
            let text = fields
                .get(FIELD)
                .map_or_else(String::new, ToString::to_string);
            declaration_of(&unit.key, &text).map(Some)
        }
        bigip_planner::Change::Set(value) => {
            declaration_of(&unit.key, &value.to_string()).map(Some)
        }
        _ => Ok(None),
    }
}

/// The step of one operation on an application.
fn step(key: &ObjectRef, op: &Operation, baseline: &Observation) -> Result<Option<Step>, Problem> {
    let name = key.name.as_deref().unwrap_or_default();
    let unsupported = |message: &str| {
        Problem::new(
            Class::Unsupported,
            "bigip.units.declared",
            message.to_owned(),
        )
        .target(key.to_string())
    };
    if op.target != *key {
        return Err(unsupported(
            "an application has no parts to change one by one",
        ));
    }
    match (&op.change, op.field.as_deref()) {
        (bigip_planner::Change::Create(fields), None) => {
            let text = fields
                .get(FIELD)
                .map(ToString::to_string)
                .ok_or_else(|| unsupported("a create of an application needs its declaration"))?;
            let declaration = declaration_of(key, &text)?;
            Ok(Some(Step::Rest {
                method: "POST".into(),
                path: APPLICATIONS.into(),
                body: serde_json::to_value(&declaration).unwrap_or_default(),
            }))
        }
        (bigip_planner::Change::Set(Value::Text(text)), Some(FIELD)) => {
            let declaration = declaration_of(key, text)?;
            // A replacement that changes nothing can be refused, so an
            // application that already shows the declaration needs no step.
            let shown = baseline
                .field(FIELD)
                .value()
                .and_then(|v| serde_json::from_str::<Json>(&v.to_string()).ok())
                .and_then(|reply| {
                    ObservedApplication::from_response(declaration.application(), &reply)
                })
                .is_some_and(|observed| {
                    let comparison = observed.compare(&declaration);
                    comparison.missing.is_empty() && comparison.unconfirmed.is_empty()
                });
            if shown {
                return Ok(None);
            }
            Ok(Some(Step::Rest {
                method: "PUT".into(),
                path: bigip_driver_declared::application_path(name),
                body: serde_json::to_value(&declaration).unwrap_or_default(),
            }))
        }
        (bigip_planner::Change::Delete, None) => Ok(Some(Step::Rest {
            method: "DELETE".into(),
            path: bigip_driver_declared::application_path(name),
            body: Json::Null,
        })),
        _ => Err(unsupported(
            "an application takes only a create, a delete and a set of its declaration",
        )),
    }
}

/// The units of the operations on declared applications: one request for
/// each application.
///
/// # Errors
/// `invalid` for a declaration that is not valid, and `unsupported` for an
/// operation that the Declarative API does not carry.
pub fn units(change: &ChangeSet) -> Result<Vec<Unit>, Problem> {
    let mut out = Vec::new();
    for object in &change.baselines {
        let key = &object.key;
        let ops: Vec<&Operation> = change
            .operations
            .iter()
            .filter(|op| op.owner() == key)
            .collect();
        if ops.is_empty() {
            continue;
        }
        if ops.len() > 1 {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.units.declared",
                format!("{key} has more than one change in one draft: give one declaration"),
            ));
        }
        let Some(step) = step(key, ops[0], object)? else {
            continue;
        };
        let digest = baseline_digest(object);
        out.push(Unit {
            key: key.clone(),
            route: ROUTE.into(),
            guarantee: Guarantee::Atomic,
            baseline: object.provenance.revision,
            baseline_digest: digest,
            fence: String::new(),
            guard: vec![],
            joined: vec![],
            steps: vec![step],
            footprint: vec![key.name.as_deref().unwrap_or_default().to_owned()],
            expect: ops.iter().map(|op| expect(op)).collect(),
            needs: vec![Need {
                kind: KIND.into(),
                operation: operation_name(ops[0]).into(),
                route: ROUTE.into(),
            }],
            operations: ops.into_iter().cloned().collect(),
        });
    }
    Ok(out)
}

impl<E: HttpExchange> DeclaredCodec<E> {
    /// Sends the step of a unit once and reads the application back.
    pub(crate) fn submit(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let Some(Step::Rest { method, path, body }) = unit.steps.first() else {
            return Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause: Problem::new(
                    Class::Invalid,
                    "bigip.units.step",
                    "a declared unit has one REST step",
                ),
            };
        };
        if let Err(cause) = recorder.receipt(attempt, &Receipt::Declaration { sent: true }) {
            return Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause,
            };
        }
        match self.driver.send(call, method, path, body) {
            Ok(_) => match self.readback(call, unit) {
                Ok(read) => Outcome::Committed {
                    attempt: attempt.into(),
                    readback: Evidence {
                        revision: read.revision,
                        digest: None,
                        drift: read.drift,
                        clear: vec![],
                        audit: None,
                    },
                },
                Err(cause) => Outcome::InDoubt {
                    next_check: next_check(),
                    receipt: Some(Receipt::Declaration { sent: true }),
                    cause,
                },
            },
            Err(cause) if cause.delivery == Delivery::NotSent => Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause,
            },
            // After a gateway error the change can still complete.
            Err(cause)
                if cause.delivery == Delivery::Answered
                    && !matches!(cause.native.status, Some(502 | 504)) =>
            {
                Outcome::Refused {
                    step: None,
                    problem: cause,
                }
            }
            Err(cause) => self.outcome(call, unit, cause),
        }
    }

    /// Resolves an attempt whose reply was lost, by a readback.
    pub(crate) fn resolve(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let _ = attempt;
        if !matches!(receipt, Some(Receipt::Declaration { sent: true })) {
            return Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause: Problem::new(
                    Class::Unavailable,
                    "bigip.attempt.not-sent",
                    "the declaration was not sent",
                ),
            };
        }
        let lost = Problem::new(
            Class::Unavailable,
            "bigip.commit.unknown",
            "the declaration was possibly delivered",
        )
        .delivered(Delivery::MaybeDelivered);
        self.outcome(call, unit, lost)
    }
}
