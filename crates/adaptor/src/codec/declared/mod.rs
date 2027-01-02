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

/// The native steps of this layer, with their retry classes from the
/// error part of the catalogue.
pub mod steps {
    use bigip_call::{RetryClass, Step};

    /// A deploy of a declaration.
    pub const DEPLOY: Step = Step::new("declared:deploy", RetryClass::Once);
    /// The delete of an application.
    pub const DELETE: Step = Step::new("declared:delete", RetryClass::Once);

    /// Every step.
    pub const ALL: &[Step] = &[DEPLOY, DELETE];
}

mod check;
mod compare;
mod plan;
mod protected;
#[cfg(not(target_family = "wasm"))]
mod rehearsal;
mod requests;
#[cfg(test)]
mod tests;
mod view;

pub use check::{Blocker, Check};
pub use compare::{
    ApplicationRead, Applications, Comparison, Doubt, ObservedApplication, ObservedResource,
    Unconfirmed,
};
pub use plan::{Action, Change, Plan, PlanError, ResourceAction};
pub use protected::check as check_protected;
pub(crate) use protected::is_protected;
#[cfg(not(target_family = "wasm"))]
pub use rehearsal::{Applied, ApplyError, Fault, Rehearsal};
pub use requests::application_paths;
pub use view::{DeclaredView, SOURCE, document_view};
pub(crate) use view::{leave_unread, parts};

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use bigip_application::declared::{
    ApplicationPath, Declaration, Member, Resource, is_read_only_property,
};
use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem, RetryClass, Retrying};
use bigip_object::{Input, Kind, ObjectRef, Observation, Value};
use bigip_planner::Operation;
use bigip_transport::HttpExchange;
use requests::{APPLICATIONS, Requests, application_path};
use serde_json::{Map, Value as Json};

use crate::port::{
    ChangeSet, Evidence, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Unit,
    baseline_digest, expect, next_check, operation_name,
};
use crate::{Batch, Native};

fn invalid_reply(message: String) -> Problem {
    Problem::new(Class::Integrity, "bigip.rest.reply", message).delivered(Delivery::Answered)
}

/// The kind of a declared application.
pub const KIND: &str = "sys/app-service";
/// The field that holds the declaration.
pub const FIELD: &str = "declaration";
/// The route of one declaration.
pub const ROUTE: &str = "route:declared-application:1";

/// The codec of the Declarative API over one REST session.
#[derive(Debug)]
pub struct DeclaredCodec<E> {
    requests: Requests<E>,
    expected: Option<DeviceIdentity>,
}

impl<E: HttpExchange> DeclaredCodec<E> {
    /// A codec over the exchange of the REST session.
    pub fn new(exchange: E) -> Self {
        Self {
            requests: Requests::new(exchange),
            expected: None,
        }
    }

    /// Binds inventory reads to the member and software that opened the session.
    #[must_use]
    pub fn pinned_to(mut self, device: DeviceIdentity) -> Self {
        self.expected = Some(device);
        self
    }

    /// Resolves the secret tokens of a declaration just before its one send.
    #[must_use]
    pub fn with_secrets(mut self, resolver: Arc<dyn bigip_secrets::SecretResolver>) -> Self {
        self.requests = self.requests.with_secrets(resolver);
        self
    }

    /// Lists the paths of declared applications and identifies the appliance that reported them.
    ///
    /// # Errors
    /// The problem of the driver, inconsistent device identity or an invalid list.
    pub fn applications(&self, call: &Call) -> Result<(DeviceIdentity, Vec<String>), Problem> {
        self.requests
            .on_same_appliance(call, self.expected.as_ref(), APPLICATIONS, || {
                self.requests.applications(call)
            })
    }

    /// Reads one application and identifies the appliance that reported it. Absence
    /// requires both the item and collection endpoints to agree.
    ///
    /// # Errors
    /// The problem of the driver, inconsistent device identity or conflicting replies.
    pub fn application(
        &self,
        call: &Call,
        application: &ApplicationPath,
    ) -> Result<(DeviceIdentity, Option<ObservedApplication>), Problem> {
        let name = application.to_string();
        self.requests
            .on_same_appliance(call, self.expected.as_ref(), &name, || {
                self.observed_document(call, application)
            })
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
        match self.read_or_absent(call, name)? {
            Some(reply) => batch.inputs.push(native(key, &reply)?),
            None => batch.absent.push(key.clone()),
        }
        Ok(())
    }

    /// Reads the application again and compares it with the unit.
    fn readback(&self, call: &Call, unit: &Unit, receipt: &Receipt) -> Result<Readback, Problem> {
        let name = unit.key.name.as_deref().unwrap_or_default();
        let application = application(&unit.key)?;
        let Some(desired) = desired(unit)? else {
            let Receipt::DeclarationRetirement { device } = receipt else {
                return Err(Problem::new(
                    Class::Unavailable,
                    "bigip.commit.unknown",
                    "the delete receipt has no appliance identity to verify",
                )
                .delivered(Delivery::MaybeDelivered));
            };
            let (_, observed) =
                self.requests
                    .on_same_appliance(call, Some(device), name, || {
                        self.observed_document(call, &application)
                    })?;
            return Ok(Readback {
                shows: observed.is_none(),
                drift: observed.map_or_else(Vec::new, |_| vec![name.to_owned()]),
                clear: vec![],
                revision: None,
            });
        };
        let read = || self.deployment_readback(call, name, &application, &desired);
        if let Receipt::DeclarationReplacement {
            device: Some(device),
        } = receipt
        {
            self.requests
                .on_same_appliance(call, Some(device), name, read)
                .map(|(_, readback)| readback)
                .map_err(safe_readback_error)
        } else {
            read()
        }
    }

    fn deployment_readback(
        &self,
        call: &Call,
        name: &str,
        application: &ApplicationPath,
        desired: &Declaration,
    ) -> Result<Readback, Problem> {
        let reply = self
            .requests
            .read(call, name)
            .map_err(safe_readback_error)?;
        let Some(reply) = reply else {
            return Ok(Readback {
                shows: false,
                drift: vec![name.to_owned()],
                clear: vec![],
                revision: None,
            });
        };
        let observed =
            ObservedApplication::from_response(application, &reply).ok_or_else(|| {
                Problem::new(
                    Class::Integrity,
                    "bigip.declared.reply",
                    format!("the reply for {application} has an unexpected form"),
                )
            })?;
        let comparison = Self::confirm_with(&observed, desired, |member, path| {
            let collection = requests::member_collection(member);
            Ok(self
                .requests
                .object(call, &collection, path)
                .map_err(safe_readback_error)?
                .map(|properties| ObservedResource {
                    kind: member.kind.clone(),
                    path: path.into(),
                    properties: properties.as_object().cloned().unwrap_or_default(),
                }))
        })?;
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
        // No readback names the version of a protected input.
        let protected = protected::pointers(&serde_json::json!(desired));
        let clear = protected::clear(&protected, &observed);
        drift.extend(
            protected
                .iter()
                .filter(|pointer| !pointer.starts_with("/resources/"))
                .map(|pointer| format!("{name}{pointer}")),
        );
        Ok(Readback {
            shows: comparison.missing.is_empty()
                && comparison.unconfirmed.is_empty()
                && protected.is_empty(),
            drift,
            clear,
            revision: revision(&reply),
        })
    }

    /// Reads one application, or `None` when the list does not have it either.
    /// For some seconds after a restart, the service lists an application and
    /// does not find it, so that is not an answer: the read goes again.
    fn read_or_absent(&self, call: &Call, name: &str) -> Result<Option<Json>, Problem> {
        const WAIT: Duration = Duration::from_secs(1);
        let mut tries = Retrying::new(call, RetryClass::Read);
        loop {
            if let Some(reply) = self.requests.read(call, name)? {
                return Ok(Some(reply));
            }
            if !self.requests.applications(call)?.iter().any(|n| n == name) {
                return Ok(None);
            }
            let problem = Problem::new(
                Class::Unavailable,
                "bigip.rest.reply",
                format!("the device lists {name} but does not find it"),
            )
            .delivered(Delivery::Answered);
            if !tries.again_not_acted(&problem, Some(WAIT)) {
                return Err(tries.fail(problem));
            }
        }
    }

    /// Compares a declaration with the application. The Declarative API omits
    /// a property that has its default, so each object in doubt is read by
    /// its own path, which has all its properties.
    fn confirm_with(
        observed: &ObservedApplication,
        declared: &Declaration,
        mut read: impl FnMut(&Member, &str) -> Result<Option<ObservedResource>, Problem>,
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
            if let Some(found) = read(member, &observed.resources[index].path)? {
                complete.resources[index] = found;
            }
        }
        Ok(complete.compare(declared))
    }

    fn outcome(&self, call: &Call, unit: &Unit, receipt: &Receipt, sent: Problem) -> Outcome {
        match self.readback(call, unit, receipt) {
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
                receipt: Some(receipt.clone()),
                cause: sent,
            },
            Err(cause) => Outcome::InDoubt {
                next_check: next_check(),
                receipt: Some(receipt.clone()),
                // The lost connection also explains a readback that fails.
                cause: if sent.message == requests::LOST_MCPD {
                    sent.caused_by(cause)
                } else {
                    cause
                },
            },
        }
    }
}

fn safe_readback_error(error: Problem) -> Problem {
    redact_diagnostic(error, "Declarative API readback failed")
}

fn redact_diagnostic(mut error: Problem, message: &str) -> Problem {
    // Appliance and carrier diagnostics can echo values, including on a
    // reopened connection that has never sent the declaration.
    let mut cause = Some(&mut error);
    while let Some(problem) = cause {
        message.clone_into(&mut problem.message);
        problem.native.text = None;
        cause = problem.cause.as_deref_mut();
    }
    error
}

struct Readback {
    shows: bool,
    drift: Vec<String>,
    /// Protected inputs that the device shows as clear text.
    clear: Vec<String>,
    revision: Option<u64>,
}

/// The native record of one application. The device lists the resources in
/// no fixed order, so the record sorts them by kind and path: two reads of
/// the same application give the same text. The record holds a digest in place
/// of each value that the device encrypted.
fn native(key: &ObjectRef, reply: &Json) -> Result<Native, Problem> {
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
    let sealed = protected::seal(&mut reply);
    check_protected_inputs(key, &reply)?;
    let mut input = Input::new(Kind::new(KIND), key.name.as_deref().unwrap_or_default());
    if !sealed.is_empty() {
        input.lists.insert(
            bigip_planner::DECLARED_PROTECTED.into(),
            sealed.into_iter().map(Into::into).collect(),
        );
    }
    input.words.insert(FIELD.into(), reply.to_string().into());
    Ok(Native {
        input,
        revision: revision(&reply),
    })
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
    check_protected_inputs(key, &serde_json::json!(declaration))?;
    Ok(declaration)
}

fn check_protected_inputs(key: &ObjectRef, document: &Json) -> Result<(), Problem> {
    protected::check(document).map_err(|problem| problem.target(key.to_string()))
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
                .filter(|(key, _)| key.as_str() != "partition" && !is_read_only_property(key))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let name = resource
                .path
                .strip_prefix(&folder)
                .unwrap_or(&resource.path)
                .to_owned();
            properties.insert("name".into(), Json::String(name));
            Resource::new(&resource.kind, Json::Object(properties)).map_err(|e| e.to_string())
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
                    comparison.missing.is_empty()
                        && comparison.unconfirmed.is_empty()
                        && protected::pointers(&serde_json::json!(declaration)).is_empty()
                });
            if shown {
                return Ok(None);
            }
            Ok(Some(Step::Rest {
                method: "PUT".into(),
                path: application_path(name),
                body: serde_json::to_value(&declaration).unwrap_or_default(),
            }))
        }
        (bigip_planner::Change::Delete, None) => Ok(Some(Step::Rest {
            method: "DELETE".into(),
            path: application_path(name),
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
            driver: None,
            guarantee: Guarantee::Atomic,
            baseline: object.provenance.revision,
            baseline_digest: digest,
            additional_baseline: None,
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
        let receipt = if matches!(method.as_str(), "DELETE" | "PUT") {
            let device = match self.requests.identity(call, self.expected.as_ref(), path) {
                Ok(device) => device,
                Err(cause) => {
                    let cause = if method == "PUT" {
                        redact_diagnostic(
                            cause,
                            "Declarative API replacement identity check failed",
                        )
                    } else {
                        cause
                    };
                    return Outcome::NotCommitted {
                        proof: Proof::NotSent,
                        cause: cause.delivered(Delivery::NotSent),
                    };
                }
            };
            if method == "PUT" {
                Receipt::DeclarationReplacement {
                    device: Some(device),
                }
            } else {
                Receipt::DeclarationRetirement { device }
            }
        } else {
            Receipt::Declaration { sent: true }
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            return Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause,
            };
        }
        let sent = self.requests.send(call, method, path, body);
        match sent.map_err(crate::port::commit_error) {
            Ok(_) => match self.readback(call, unit, &receipt) {
                Ok(read) if method != "DELETE" || read.shows => Outcome::Committed {
                    attempt: attempt.into(),
                    readback: Evidence {
                        revision: read.revision,
                        digest: None,
                        drift: read.drift,
                        clear: read.clear,
                        audit: None,
                    },
                },
                result => Outcome::InDoubt {
                    next_check: next_check(),
                    receipt: Some(receipt),
                    cause: result.err().unwrap_or_else(|| {
                        Problem::new(
                            Class::Stale,
                            "bigip.declared.reply",
                            format!(
                                "{} is still present after the acknowledged delete",
                                unit.key
                            ),
                        )
                    }),
                },
            },
            Err(cause) if cause.delivery == Delivery::NotSent => Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause,
            },
            Err(cause) => {
                // A refusal can echo the values that the request held.
                let cause = if is_protected(unit) {
                    let message = if cause.message == requests::LOST_MCPD {
                        requests::LOST_MCPD
                    } else {
                        "the protected declaration was not accepted"
                    };
                    redact_diagnostic(cause, message)
                } else {
                    cause
                };
                if cause.delivery == Delivery::Answered {
                    return Outcome::Refused {
                        step: None,
                        problem: cause,
                    };
                }
                self.outcome(call, unit, &receipt, cause)
            }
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
        if matches!(unit.steps.first(), Some(Step::Rest { method, .. }) if method == "PUT")
            && !matches!(
                receipt,
                Some(Receipt::DeclarationReplacement { device: Some(_) })
            )
        {
            return Outcome::InDoubt {
                next_check: next_check(),
                receipt: receipt.cloned(),
                cause: Problem::new(
                    Class::Unavailable,
                    "bigip.commit.unknown",
                    "the replacement receipt has no appliance identity to verify",
                )
                .delivered(Delivery::MaybeDelivered),
            };
        }
        let Some(
            receipt @ (Receipt::Declaration { sent: true }
            | Receipt::DeclarationReplacement { device: Some(_) }
            | Receipt::DeclarationRetirement { .. }),
        ) = receipt
        else {
            return Outcome::NotCommitted {
                proof: Proof::NotSent,
                cause: Problem::new(
                    Class::Unavailable,
                    "bigip.attempt.not-sent",
                    "the declaration was not sent",
                ),
            };
        };
        let lost = Problem::new(
            Class::Unavailable,
            "bigip.commit.unknown",
            "the declaration was possibly delivered",
        )
        .delivered(Delivery::MaybeDelivered);
        self.outcome(call, unit, receipt, lost)
    }
}
