// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Declarative Onboarding over the authority's REST session.

use std::collections::{BTreeMap, BTreeSet};

use bigip_call::{Call, Class, Delivery, Native, Problem, secret::SecretToken};
use bigip_driver_rest::routes::encode_object_name;
use bigip_object::{Fit, Input, ObjectRef, Value, ValueRange};
use bigip_planner::{Change, Edit, baseline::onboarding as plan};
use bigip_transport::HttpExchange;
use serde_json::{Value as Json, json};
use sha2::{Digest as _, Sha256};

use super::rest::RestCodec;
use crate::baseline::onboarding::{
    Entry, Extension, Footprint, History, InspectionFailure, OnboardingSource, Preview, Task,
    TaskId, TaskState,
};

use crate::port::{
    ChangeSet, Evidence, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Unit,
    baseline_digest, next_check, read_appliance_identity,
};

/// The one-send route for a device-scoped onboarding declaration.
pub const ROUTE: &str = "route:rest-onboarding:1";
const DEPLOY: &str = "/mgmt/shared/declarative-onboarding";
const INFO: &str = "/mgmt/shared/declarative-onboarding/info";
const LATEST: &str = "/mgmt/shared/declarative-onboarding?statusCodes=experimental";
const INSPECT: &str = "/mgmt/shared/declarative-onboarding/inspect";
const CONFIG: &str = "/mgmt/shared/declarative-onboarding/config";
const PROVISION: &str = "/mgmt/tm/sys/provision";
const TASK: &str = "/mgmt/shared/declarative-onboarding/task";

impl<E: HttpExchange> OnboardingSource for RestCodec<E> {
    fn extension(&self, call: &Call) -> Result<Extension, Problem> {
        let reply = self.onboarding_get(call, INFO).map_err(|mut problem| {
            if problem.class == Class::NotFound {
                problem.message =
                    "Declarative Onboarding is not installed, or it still starts".into();
            }
            problem
        })?;
        let parsed = || {
            let info = singleton(&reply)?;
            Some(Extension {
                version: version(&info["version"])?.into(),
                schema_current: version(&info["schemaCurrent"])?.into(),
                schema_minimum: version(&info["schemaMinimum"])?.into(),
            })
        };
        parsed()
            .ok_or_else(|| bad_reply("DO did not report its installed version and schema range"))
    }

    fn preview(&self, call: &Call, desired: &Json) -> Result<Preview, Problem> {
        let mut requested = named_footprint(desired).ok_or_else(|| {
            Problem::new(
                Class::Invalid,
                "bigip.preview.path",
                "expected a local DO Device declaration with a schema version and an optional Common tenant",
            )
        })?;
        check_types(desired)?;
        let mut previous = match self.onboarding_get(call, LATEST) {
            Ok(reply) => named_history(&reply),
            // An older or uninitialised service may not expose a last task.
            // Absence of the endpoint proves nothing about prior ownership.
            Err(problem) if problem.class == Class::NotFound => History::Unknown,
            Err(problem) => return Err(problem),
        };
        let mut observed = self.inspect_onboarding(call)?;
        let original = self.original_configuration(call, observed.as_ref().ok())?;
        let ranges = self.variable_ranges(call, &requested)?;
        let wrong_variables = wrong_variables(desired, &ranges);
        let unknown_variables = unknown_variables(&ranges);
        let old = match &mut previous {
            History::Applied(old) => Some(old),
            History::Empty | History::Unknown => None,
        };
        plan::hide_communities(
            [&mut requested]
                .into_iter()
                .chain(old)
                .chain(observed.as_mut().ok()),
        );
        Ok(Preview {
            unknown_variables,
            wrong_variables,
            ..Preview::new(requested, previous, observed, &original)
        })
    }

    fn task(&self, call: &Call, id: &TaskId) -> Result<Task, Problem> {
        let path = format!("{TASK}/{}", id.as_str());
        let reply = self
            .driver
            .get_accepting(call, &path, |reply| {
                // DO reports a failed task with the HTTP status of its result.
                // Only a named task with a matching terminal result
                // distinguishes it from an ordinary error.
                reply.status >= 400
                    && serde_json::from_slice::<Json>(&reply.body)
                        .ok()
                        .and_then(|body| matching_task(&body, id).map(result))
                        == Some((TaskState::Failed, Some(reply.status)))
            })
            .map_err(safe_error)?;
        let reply = matching_task(&reply, id)
            .ok_or_else(|| bad_reply("DO returned a different task or no task"))?;
        let (state, result_code) = result(reply);
        Ok(Task {
            id: id.clone(),
            state,
            result_code,
            rolled_back: rolled_back(reply),
            message_id: Native::message_id_in(
                &json!([reply["result"], reply["errors"]]).to_string(),
            ),
        })
    }
}

impl<E: HttpExchange> RestCodec<E> {
    fn onboarding_get(&self, call: &Call, path: &str) -> Result<Json, Problem> {
        self.driver.get(call, path).map_err(safe_error)
    }

    /// Inspects the device through DO. DO refuses to inspect some valid
    /// configurations, with HTTP 200 and the refusal in the body. The caller
    /// hides the communities before the result leaves this module.
    fn inspect_onboarding(
        &self,
        call: &Call,
    ) -> Result<Result<Footprint, InspectionFailure>, Problem> {
        let reply = self.onboarding_get(call, INSPECT)?;
        if let Some(failure) = refused_inspection(&reply) {
            return Ok(Err(failure));
        }
        singleton(&reply)
            .filter(|reply| {
                result(reply).0 == TaskState::Succeeded && reply["declaration"]["class"] == "DO"
            })
            .and_then(|reply| named_footprint(&reply["declaration"]["declaration"]))
            .map(Ok)
            .ok_or_else(|| bad_reply("DO inspection did not return a local Device declaration"))
    }

    /// What the device permits for each database variable of a document.
    fn variable_ranges(&self, call: &Call, requested: &Footprint) -> Result<Ranges, Problem> {
        let mut ranges = Ranges::new();
        for name in plan::variables(requested) {
            let path = format!("/mgmt/tm/sys/db/{}", encode_object_name(name));
            let range = match self.onboarding_get(call, &path) {
                Ok(reply) => {
                    let range = reply["valueRange"].as_str().unwrap_or_default();
                    Some(ValueRange::read(range))
                }
                Err(problem) if problem.class == Class::NotFound => None,
                Err(problem) => return Err(problem),
            };
            ranges.insert(name.to_owned(), range);
        }
        Ok(ranges)
    }

    /// Refuses a reviewed scope with a variable that the device does not have.
    fn check_variables(&self, call: &Call, scope: &Json) -> Result<Ranges, Problem> {
        let ranges = self.variable_ranges(call, &plan::requested(scope))?;
        let unknown = unknown_variables(&ranges);
        if unknown.is_empty() {
            return Ok(ranges);
        }
        let names = unknown.into_iter().collect::<Vec<_>>().join(", ");
        Err(invalid_document(&format!(
            "the device has no database variable {names}, and DO would try the document again for hours"
        )))
    }

    /// The configuration that DO recorded, with the same objects of the device
    /// now. The device is read without DO, which refuses to inspect some
    /// valid configurations.
    fn original_configuration(
        &self,
        call: &Call,
        observed: Option<&Footprint>,
    ) -> Result<plan::Original, Problem> {
        let mut recorded = None;
        let record = match self.onboarding_get(call, CONFIG) {
            Ok(reply) if reply.as_array().is_some_and(Vec::is_empty) => plan::Record::Absent,
            Ok(reply) => match singleton(&reply).and_then(recorded_inventory) {
                Some((inventory, communities)) => {
                    recorded = Some(communities);
                    plan::Record::Known(inventory)
                }
                None => plan::Record::Unknown,
            },
            Err(problem) if problem.class == Class::NotFound => plan::Record::Unknown,
            Err(problem) => return Err(problem),
        };
        let mut current = plan::Inventory::default();
        for (class, path) in plan::COMPARED {
            let names = items(&self.onboarding_get(call, path)?)?
                .iter()
                .filter(|item| item["partition"] == "Common" && item.get("subPath").is_none())
                .map(|item| item["name"].as_str().map(str::to_owned))
                .collect::<Option<_>>()
                .ok_or_else(|| bad_reply("a network object has no name"))?;
            current.objects.insert(class.into(), names);
        }
        current.modules = items(&self.onboarding_get(call, PROVISION)?)?
            .iter()
            .map(|item| {
                Some((
                    item["name"].as_str()?.into(),
                    item["level"].as_str()?.into(),
                ))
            })
            .collect::<Option<_>>()
            .ok_or_else(|| bad_reply("a module has no name or level"))?;
        let communities = observed
            .map(|observed| plan::Communities::new(&communities(observed), recorded.as_ref()));
        Ok(plan::Original {
            record,
            current,
            communities,
        })
    }

    /// The task history, and what DO and the device have now.
    fn onboarding_state(&self, call: &Call) -> Result<Json, Problem> {
        let device = self.driver.appliance_identity(call).map_err(safe_error)?;
        let extension = self.extension(call)?;
        let latest = match self.onboarding_get(call, LATEST) {
            Ok(reply) => reply,
            Err(problem) if problem.class == Class::NotFound => Json::Null,
            Err(problem) => return Err(problem),
        };
        let marker = || {
            let id = singleton(&latest).and_then(task_id)?;
            Some(Json::String(id.as_str().to_owned()))
        };
        let failed = singleton(&latest).filter(|task| result(task).0 == TaskState::Failed);
        let prior = match history(&latest) {
            History::Applied(scope) => marker().map(|id| (id, scope)),
            // The failed document gives the classes that it possibly changed.
            // The state of the device comes from the reads below.
            _ if failed.is_some() => marker().map(|id| {
                let scope = failed.and_then(|task| footprint(&task["declaration"]));
                (id, scope.unwrap_or_default())
            }),
            History::Empty | History::Unknown
                if latest.is_null() || latest.as_array().is_some_and(Vec::is_empty) =>
            {
                self.onboarding_get(call, TASK)?
                    .as_array()
                    .filter(|tasks| tasks.is_empty())
                    .map(|_| (Json::Null, Footprint::new()))
            }
            _ => None,
        };
        let (marker, prior) = prior.ok_or_else(|| {
            Problem::new(
                Class::Stale,
                "bigip.preview.incomplete-baseline",
                if singleton(&latest).is_some_and(|task| result(task).0 == TaskState::Running) {
                    "a DO task is still running; try again when it ends"
                } else {
                    "DO has no attributable previous result or explicit empty task list"
                },
            )
        })?;
        let mut observed = self.inspect_onboarding(call)?;
        let original = self.original_configuration(call, observed.as_ref().ok())?;
        plan::hide_communities(observed.as_mut().ok());
        self.driver
            .verify_appliance(call, &device, DEPLOY)
            .map_err(safe_error)?;
        let mut state = json!({
            "device": device,
            "version": extension.version,
            "schema_minimum": extension.schema_minimum,
            "schema_current": extension.schema_current,
            "previous_task": marker,
            "previous": scope_json(&prior),
            "observed": observed.as_ref().ok().map(scope_json),
            plan::ORIGINAL: original,
        });
        if let Err(failure) = observed {
            state[plan::INSPECTION] = json!(failure);
        }
        if let Some(task) = failed {
            state[plan::FAILED] = json!({
                "code": result(task).1,
                "rolled_back": rolled_back(task),
            });
        }
        Ok(state)
    }

    pub(super) fn onboarding_read(
        &self,
        call: &Call,
        key: &ObjectRef,
        batch: &mut crate::Batch,
    ) -> Result<(), Problem> {
        if *key != plan::key() {
            return Err(invalid_document("DO uses one local device key"));
        }
        let state = self.onboarding_state(call)?;
        let mut input = Input::new(plan::KIND, "/declarative-onboarding");
        input
            .words
            .insert(plan::STATE.into(), state.to_string().into());
        batch.inputs.push(crate::Native {
            input,
            revision: None,
        });
        Ok(())
    }

    pub(super) fn onboarding_submit(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        let not_sent = |cause| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        };
        let Ok((scope, token)) = deployment(unit) else {
            return not_sent(invalid_document(
                "DO unit has no reviewed scope and protected document",
            ));
        };
        if let Some(refused) = crate::port::unguarded(unit) {
            return refused;
        }
        let view = match crate::read_codec(
            call,
            "onboarding",
            self,
            &crate::Read::keys([unit.key.clone()]),
        ) {
            Ok(view) => view,
            Err(cause) => return not_sent(cause),
        };
        let Some(baseline) = view.observation(&unit.key) else {
            return not_sent(invalid_document("DO could not read its current baseline"));
        };
        if baseline_digest(baseline) != unit.baseline_digest {
            return Outcome::NotCommitted {
                proof: Proof::Stale,
                cause: Problem::new(
                    Class::Stale,
                    "bigip.preview.changed",
                    "the DO baseline changed",
                ),
            };
        }
        let Some(state) = baseline.field(plan::STATE).value().and_then(parse_value) else {
            return not_sent(invalid_document("DO has no readable baseline state"));
        };
        let Some(device) = read_appliance_identity(&state["device"]) else {
            return not_sent(invalid_document("DO has no verified appliance identity"));
        };
        if let Err(cause) = check_schema(&state, &scope) {
            return not_sent(cause);
        }
        let ranges = match self.check_variables(call, &scope) {
            Ok(ranges) => ranges,
            Err(cause) => return not_sent(cause),
        };
        let mut receipt = Receipt::Onboarding {
            task: None,
            device: Some(device.clone()),
            before: Some(device_digest(&state)),
            sent: true,
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            return not_sent(cause);
        }
        let mut changed = None;
        let posted = self
            .driver
            .post_secret_document(call, DEPLOY, token, |document| {
                if reviewed_scope(document)? != scope {
                    return Err(invalid_document(
                        "the protected DO document differs from the reviewed scope",
                    ));
                }
                super::exact::onboarding(document)
                    .and_then(|()| check_values(document, &ranges))
                    .inspect_err(|problem| changed = Some(problem.clone()))?;
                self.driver
                    .verify_appliance(call, &device, DEPLOY)
                    .map_err(|error| error.delivered(Delivery::NotSent))
            });
        let reply = match posted {
            Ok(reply) => reply,
            Err(error) if error.delivery == Delivery::NotSent => {
                return not_sent(changed.unwrap_or_else(|| safe_error(error)));
            }
            Err(error) => return in_doubt(Some(receipt), safe_error(error)),
        };
        let Some(task) = singleton(&reply)
            .filter(|reply| matches!(result(reply).0, TaskState::Running | TaskState::Succeeded))
            .and_then(task_id)
            .filter(|task| state["previous_task"] != task.as_str())
        else {
            return in_doubt(
                Some(receipt),
                bad_reply("DO did not identify the submitted task"),
            );
        };
        receipt = Receipt::Onboarding {
            task: Some(task),
            device: Some(device),
            before: Some(device_digest(&state)),
            sent: true,
        };
        if let Err(cause) = recorder.receipt(attempt, &receipt) {
            return in_doubt(None, cause);
        }
        self.onboarding_resolve(call, unit, attempt, Some(&receipt))
    }

    /// Whether DO rolled a failed task back, and the device is as it was before.
    fn unchanged(&self, call: &Call, task: &Task, before: Option<&str>) -> Result<(), Problem> {
        let Some(before) = before.filter(|_| task.rolled_back) else {
            return Err(uncertain(
                "the DO task failed and may have changed the device",
            ));
        };
        if device_digest(&self.onboarding_state(call)?) == before {
            return Ok(());
        }
        Err(uncertain(
            "the DO task failed and DO rolled it back, but the device is not as it was before",
        ))
    }

    /// The task of a later deployment that succeeded. DO then set each class
    /// from the later document or from its record, so nothing of a failed task
    /// is open.
    fn superseded(&self, call: &Call, failed: &TaskId) -> Option<String> {
        let latest = self.onboarding_get(call, LATEST).ok()?;
        let History::Applied(_) = history(&latest) else {
            return None;
        };
        let id = singleton(&latest).and_then(task_id)?;
        (!id.as_str().eq_ignore_ascii_case(failed.as_str())).then(|| id.as_str().to_owned())
    }

    pub(super) fn onboarding_resolve(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Some(Receipt::Onboarding {
            task: Some(id),
            device: Some(device),
            before,
            sent: true,
        }) = receipt
        else {
            return in_doubt(
                receipt.cloned(),
                uncertain("DO submission has no attributable task ID and appliance identity"),
            );
        };
        if let Err(cause) = self.driver.verify_appliance(call, device, DEPLOY) {
            return in_doubt(receipt.cloned(), safe_error(cause));
        }
        let task = crate::task::wait(
            call,
            crate::task::LIMIT,
            |task: &Task| task.state == TaskState::Running,
            || self.task(call, id),
        );
        let task = match task {
            Ok(task) => task,
            Err(cause) => return in_doubt(receipt.cloned(), cause),
        };
        match task.state {
            TaskState::Succeeded => {}
            TaskState::Failed => {
                if let Err(cause) = self.driver.verify_appliance(call, device, DEPLOY) {
                    return in_doubt(receipt.cloned(), safe_error(cause));
                }
                return match self.unchanged(call, &task, before.as_deref()) {
                    Ok(()) => Outcome::Refused {
                        step: None,
                        problem: refusal(&task),
                    },
                    Err(cause) => match self.superseded(call, id) {
                        Some(winner) => Outcome::LostRace { winner },
                        None => in_doubt(receipt.cloned(), cause),
                    },
                };
            }
            TaskState::Running | TaskState::Unknown => {
                return in_doubt(
                    receipt.cloned(),
                    uncertain("the DO task has no confirmed result"),
                );
            }
        }
        let mut observed = match self.inspect_onboarding(call) {
            Ok(observed) => observed,
            Err(cause) => return in_doubt(receipt.cloned(), cause),
        };
        plan::hide_communities(observed.as_mut().ok());
        if let Err(cause) = self.driver.verify_appliance(call, device, DEPLOY) {
            return in_doubt(receipt.cloned(), safe_error(cause));
        }
        let Ok((scope, _)) = deployment(unit) else {
            return in_doubt(
                receipt.cloned(),
                invalid_document("the journal has no reviewed DO scope"),
            );
        };
        // The journal of an older version has the names.
        let mut reviewed = plan::requested(&scope);
        plan::hide_communities([&mut reviewed]);
        let audit = crate::audit::Audit {
            key: unit.key.clone(),
            attempt: attempt.into(),
            verdict: crate::audit::Verdict::Incomplete,
            source: "declarative-onboarding".into(),
            revision: None,
            fence_generation: None,
            fields: vec![crate::audit::FieldAudit {
                path: "scope".into(),
                baseline: "unknown".into(),
                after: scope_json(&reviewed).to_string(),
                current: observed.as_ref().map_or_else(
                    |failure| format!("unknown: {failure}"),
                    |observed| scope_json(observed).to_string(),
                ),
                standing: crate::audit::Standing::Other,
            }],
        };
        Outcome::Committed {
            attempt: attempt.into(),
            readback: Evidence {
                revision: None,
                digest: None,
                drift: vec![format!(
                    "{}: DO readback has incomplete native coverage",
                    unit.key
                )],
                clear: vec![],
                audit: Some(audit),
            },
        }
    }
}

fn safe_error(error: Problem) -> Problem {
    // DO can echo licences and credentials in declaration values and diagnostics.
    let mut problem = Problem::new(
        error.class,
        &error.code,
        "Declarative Onboarding request failed",
    );
    problem.delivery = error.delivery;
    problem.retry = error.retry;
    problem.retry_class = error.retry_class;
    problem.native = Box::new(Native {
        status: error.native.status,
        attempts: error.native.attempts,
        ..Native::default()
    });
    problem.source("codec:onboarding")
}

fn uncertain(message: &str) -> Problem {
    Problem::new(Class::Unavailable, "bigip.commit.unknown", message)
}

/// The refusal of DO, without its text, which can hold values of the document.
fn refusal(task: &Task) -> Problem {
    let id = task.message_id.as_deref();
    let id = id.map_or_else(String::new, |id| format!(" (BIG-IP message {id})"));
    let mut problem = Problem::new(
        Class::Refused,
        "bigip.commit.failed",
        format!(
            "DO refused the document{id} and rolled it back, which can interrupt traffic; the task of DO gives the reason"
        ),
    )
    .delivered(Delivery::Answered)
    .source("codec:onboarding");
    problem.retry = bigip_call::Advice::Never;
    problem.native.status = task.result_code;
    problem.native.message_id.clone_from(&task.message_id);
    problem
}

/// The digest of what DO and the device have, without the history of tasks.
fn device_digest(state: &Json) -> String {
    let parts = [
        "device",
        "version",
        "observed",
        plan::INSPECTION,
        plan::ORIGINAL,
    ];
    let parts: Vec<&Json> = parts.iter().map(|part| &state[part]).collect();
    hex::encode(Sha256::digest(json!(parts).to_string()))
}

fn in_doubt(receipt: Option<Receipt>, cause: Problem) -> Outcome {
    Outcome::InDoubt {
        receipt,
        next_check: next_check(),
        cause,
    }
}

fn task_id(reply: &Json) -> Option<TaskId> {
    TaskId::parse(reply["id"].as_str()?).ok()
}

fn matching_task<'a>(reply: &'a Json, id: &TaskId) -> Option<&'a Json> {
    singleton(reply).filter(|reply| {
        reply["id"]
            .as_str()
            .is_some_and(|value| value.eq_ignore_ascii_case(id.as_str()))
    })
}

fn invalid_document(message: &str) -> Problem {
    Problem::new(Class::Invalid, "bigip.preview.path", message)
}

fn parse_value(value: &Value) -> Option<Json> {
    let Value::Text(text) = value else {
        return None;
    };
    serde_json::from_str(text).ok()
}

fn version_tuple(value: &Json) -> Option<(u32, u32, u32)> {
    let mut parts = version(value)?.split('.');
    Some((
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ))
}

fn check_schema(state: &Json, scope: &Json) -> Result<(), Problem> {
    match (
        version_tuple(&state["schema_minimum"]),
        version_tuple(&scope["schema"]),
        version_tuple(&state["schema_current"]),
    ) {
        (Some(minimum), Some(schema), Some(current)) if (minimum..=current).contains(&schema) => {
            Ok(())
        }
        _ => Err(invalid_document(
            "the installed DO extension does not support the reviewed schema version",
        )),
    }
}

fn scope_json(scope: &Footprint) -> Json {
    Json::Array(
        scope
            .iter()
            .map(|(entry, properties)| match entry {
                Entry::Common => json!({"class": "Tenant", "properties": properties}),
                Entry::Object { name, class } => {
                    json!({"class": class, "name": name, "properties": properties})
                }
            })
            .collect(),
    )
}

fn reviewed_scope(document: &Json) -> Result<Json, Problem> {
    let scope = footprint(document)
        .ok_or_else(|| invalid_document("expected a local DO Device declaration"))?;
    if document.get("webhook").is_some()
        || document["async"] != true
        || document["controls"]
            .get("dryRun")
            .is_some_and(|value| value != false)
    {
        return Err(invalid_document(
            "a journalled DO deployment must be asynchronous and cannot use a webhook or dry run",
        ));
    }
    check_types(document)?;
    Ok(json!({"schema": document["schemaVersion"], "entries": scope_json(&scope)}))
}

pub(crate) fn check_document(document: &Json) -> Result<(), Problem> {
    footprint(document)
        .ok_or_else(|| invalid_document("expected a local DO Device declaration"))?;
    check_types(document)
}

/// Refuses a known property with a value of a wrong type. A property that the
/// types do not know stays for the check of DO.
fn check_types(document: &Json) -> Result<(), Problem> {
    bigip_application::onboarding::check(document)
        .map_err(|invalid| invalid_document(&invalid.to_string()))
}

/// Makes a deployment from a reviewed declaration and a versioned secret
/// reference. Only the shape of the declaration is stored in the edits.
///
/// # Errors
/// The declaration is not local and asynchronous, or the token has no version.
pub(crate) fn deployment_edits(document: &Json, token: SecretToken) -> Result<[Edit; 2], Problem> {
    if token.version().is_none() {
        return Err(invalid_document(
            "a journalled DO deployment requires a versioned document reference",
        ));
    }
    Ok(plan::deployment(
        reviewed_scope(document)?.to_string(),
        token,
    ))
}

fn deployment(unit: &Unit) -> Result<(Json, &SecretToken), Problem> {
    let [scope, document] = unit.operations.as_slice() else {
        return Err(invalid_document(
            "DO needs one reviewed scope and one document",
        ));
    };
    if unit.key != plan::key()
        || unit.key != scope.target
        || unit.key != document.target
        || scope.field.as_deref() != Some(plan::SCOPE)
        || document.field.as_deref() != Some(plan::DOCUMENT)
        || !unit.joined.is_empty()
        || unit.steps != [post_step()]
    {
        return Err(invalid_document("invalid DO deployment unit"));
    }
    match (&scope.change, &document.change) {
        (Change::Set(value), Change::Secret(token)) if token.version().is_some() => {
            let scope =
                parse_value(value).ok_or_else(|| invalid_document("missing reviewed DO scope"))?;
            Ok((scope, token))
        }
        _ => Err(invalid_document(
            "DO needs one reviewed scope and a versioned document",
        )),
    }
}

fn post_step() -> Step {
    Step::Rest {
        method: "POST".into(),
        path: DEPLOY.into(),
        body: Json::Null,
    }
}

pub(super) fn unit(change: &ChangeSet) -> Result<Option<Unit>, Problem> {
    if change.operations.is_empty() {
        return Ok(None);
    }
    let [baseline] = change.baselines.as_slice() else {
        return Err(invalid_document("DO runs with one device baseline"));
    };
    let state = baseline
        .field(plan::STATE)
        .value()
        .and_then(parse_value)
        .ok_or_else(|| invalid_document("DO has no readable baseline state"))?;
    let mut unit = Unit {
        key: plan::key(),
        route: ROUTE.into(),
        driver: None,
        guarantee: Guarantee::PerStep,
        baseline: baseline.provenance.revision,
        baseline_digest: baseline_digest(baseline),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![post_step()],
        footprint: vec![],
        expect: vec![],
        needs: vec![Need {
            route: ROUTE.into(),
            operation: "deploy".into(),
            kind: plan::KIND.into(),
        }],
        operations: change.operations.clone(),
    };
    let (scope, _) = deployment(&unit)?;
    let classes: BTreeSet<_> = [&scope["entries"], &state["previous"]]
        .into_iter()
        .filter_map(Json::as_array)
        .flatten()
        .filter_map(|entry| entry["class"].as_str())
        .map(|class| format!("device.DO.{class}"))
        .collect();
    unit.footprint = classes.into_iter().collect();
    Ok(Some(unit))
}

fn singleton(reply: &Json) -> Option<&Json> {
    match reply {
        Json::Array(items) if items.len() == 1 => items.first().filter(|item| item.is_object()),
        Json::Object(_) => Some(reply),
        _ => None,
    }
}

fn version(value: &Json) -> Option<&str> {
    let value = value.as_str()?;
    let mut components = value.split('.');
    for _ in 0..3 {
        components.next()?.parse::<u32>().ok()?;
    }
    components.next().is_none().then_some(value)
}

fn result(reply: &Json) -> (TaskState, Option<u16>) {
    let status = reply["result"]["status"].as_str();
    let code = reply["result"]["code"]
        .as_u64()
        .and_then(|code| code.try_into().ok());
    let state = match (status, code) {
        // DO has more words than RUNNING, such as for a rollback. Code 202
        // is for each task that did not end.
        (Some(status), Some(202)) if status != "OK" => TaskState::Running,
        (Some("OK"), Some(200)) => TaskState::Succeeded,
        (Some("ERROR" | "FAILED"), Some(400..=599)) => TaskState::Failed,
        _ => TaskState::Unknown,
    };
    (state, code)
}

/// Whether a failed task says that DO put the configuration back. DO has other
/// text for a rollback that failed.
fn rolled_back(task: &Json) -> bool {
    result(task).0 == TaskState::Failed
        && task["result"]["message"]
            .as_str()
            .is_some_and(|message| message.trim_end().ends_with("rolled back"))
}

/// The refusal of DO to inspect the device. A refusal of the account or a busy
/// service says nothing about the configuration.
fn refused_inspection(reply: &Json) -> Option<InspectionFailure> {
    let reply = singleton(reply)?;
    let (TaskState::Failed, Some(code)) = result(reply) else {
        return None;
    };
    if matches!(code, 401 | 403 | 404 | 429 | 503) {
        return None;
    }
    let errors = [&reply["result"]["errors"], &reply["errors"]].into_iter();
    let mut reasons: Vec<_> = errors
        .filter_map(Json::as_array)
        .flatten()
        .filter_map(|error| match error {
            Json::String(text) => {
                Native::message_id_in(text).map(|id| format!("BIG-IP message {id}"))
            }
            error => schema_reason(error),
        })
        .collect();
    reasons.sort_unstable();
    reasons.dedup();
    if reasons.is_empty() {
        // DO reads the device through many requests, and one lost connection is
        // code 500. Code 408 is its own time limit.
        let again = if matches!(code, 408 | 500) {
            "try again, because this can pass; "
        } else {
            ""
        };
        reasons.push(format!(
            "{again}DO gives only a text, which can have a secret and is not shown here; GET {INSPECT} shows it"
        ));
    }
    Some(InspectionFailure { code, reasons })
}

/// The property and the rule of one schema error. The path of the error also
/// has names of objects, and these are left out.
fn schema_reason(error: &Json) -> Option<String> {
    let rule = error["message"].as_str().filter(|_| {
        // `if` only repeats that a rule below it failed.
        error["keyword"].is_string() && error["keyword"] != "if"
    })?;
    let path = error["dataPath"].as_str()?;
    let property = match path.rsplit_once("']") {
        Some((_, property)) => property.strip_prefix('.')?,
        None => {
            path.strip_prefix(".declaration.Common.")?
                .split_once('.')?
                .1
        }
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || "._[]".contains(c);
    (!property.is_empty() && property.chars().all(plain)).then(|| format!("{property} {rule}"))
}

fn history(reply: &Json) -> History {
    let mut history = named_history(reply);
    if let History::Applied(scope) = &mut history {
        plan::hide_communities([scope]);
    }
    history
}

/// As [`history`], with the names of the communities, which are secrets.
fn named_history(reply: &Json) -> History {
    if reply.as_array().is_some_and(Vec::is_empty) {
        return History::Empty;
    }
    singleton(reply)
        .filter(|task| result(task).0 == TaskState::Succeeded)
        .map(|task| &task["declaration"])
        .filter(|declaration| {
            // A successful dry run does not establish what DO owns.
            declaration
                .get("controls")
                .and_then(|controls| controls.get("dryRun"))
                .is_none_or(|dry_run| dry_run == false)
        })
        .and_then(named_footprint)
        .map_or(History::Unknown, History::Applied)
}

fn footprint(declaration: &Json) -> Option<Footprint> {
    let mut footprint = named_footprint(declaration)?;
    plan::hide_communities([&mut footprint]);
    Some(footprint)
}

/// What the device permits for each database variable that a document names.
/// `None` for one that the device does not have.
type Ranges = BTreeMap<String, Option<ValueRange>>;

fn unknown_variables(ranges: &Ranges) -> BTreeSet<String> {
    let unknown = ranges.iter().filter(|(_, range)| range.is_none());
    unknown.map(|(name, _)| name.clone()).collect()
}

/// The variables with a value that the device does not permit, and the reason.
/// The reason does not have the value, which can be a secret.
fn wrong_variables(document: &Json, ranges: &Ranges) -> BTreeMap<String, String> {
    let entries = document["Common"].as_object().into_iter().flatten();
    let entries = entries.filter(|(_, entry)| entry["class"] == "DbVariables");
    let values = entries.filter_map(|(_, entry)| entry.as_object()).flatten();
    let wrong = values.filter_map(|(name, value)| {
        let range = ranges.get(name)?.as_ref()?;
        let text = match value {
            Json::String(text) => text.clone(),
            Json::Bool(_) | Json::Number(_) => value.to_string(),
            _ => return None,
        };
        match range.check(&text) {
            Fit::No(reason) => Some((name.clone(), reason)),
            _ => None,
        }
    });
    wrong.collect()
}

fn check_values(document: &Json, ranges: &Ranges) -> Result<(), Problem> {
    let wrong = wrong_variables(document, ranges);
    if wrong.is_empty() {
        return Ok(());
    }
    let reasons = wrong
        .iter()
        .map(|(name, reason)| format!("{name}: {reason}"));
    Err(invalid_document(&format!(
        "the device does not permit the value of a database variable: {}",
        reasons.collect::<Vec<_>>().join("; ")
    )))
}

/// As [`footprint`], with the names of the communities, which are secrets.
fn named_footprint(declaration: &Json) -> Option<Footprint> {
    let device = declaration.as_object()?;
    if declaration["class"] != "Device"
        || version(&declaration["schemaVersion"]).is_none()
        || device.keys().any(|key| key.starts_with("target"))
    {
        return None;
    }
    let mut footprint = Footprint::new();
    let Some(common) = device.get("Common") else {
        return Some(footprint);
    };
    let tenant = common.as_object().filter(|_| common["class"] == "Tenant")?;
    for (name, value) in tenant {
        if name == "class" {
            continue;
        }
        if let Some(class) = value.get("class") {
            let class = class.as_str().filter(|class| !class.is_empty())?;
            let entry = Entry::Object {
                name: name.clone(),
                class: class.into(),
            };
            let properties = value.as_object()?.keys().filter(|key| *key != "class");
            footprint.insert(entry, properties.cloned().collect());
        } else {
            footprint
                .entry(Entry::Common)
                .or_default()
                .insert(name.clone());
        }
    }
    Some(footprint)
}

/// The items of a native collection. An empty collection has none.
fn items(reply: &Json) -> Result<&[Json], Problem> {
    match reply.get("items") {
        Some(items) => items.as_array().map(Vec::as_slice),
        None => reply["kind"].is_string().then_some(&[][..]),
    }
    .ok_or_else(|| bad_reply("the device returned no collection"))
}

/// The names of the communities.
fn communities(footprint: &Footprint) -> BTreeSet<String> {
    let name = |entry: &Entry| match entry {
        Entry::Object { name, class } if class == plan::COMMUNITIES => Some(in_common(name)),
        _ => None,
    };
    footprint.keys().filter_map(name).collect()
}

fn in_common(name: &str) -> String {
    name.strip_prefix("/Common/").unwrap_or(name).to_owned()
}

/// The names and the modules of a configuration that DO recorded, and apart
/// from them the names of the communities, which are secrets. A class without
/// an object is empty or absent.
fn recorded_inventory(reply: &Json) -> Option<(plan::Inventory, BTreeSet<String>)> {
    let common = reply["Common"].as_object()?;
    let mut inventory = plan::Inventory::default();
    let compared = plan::COMPARED.map(|(class, _)| (class, class));
    let compared = compared
        .into_iter()
        .chain([(plan::COMMUNITIES, plan::COMMUNITIES)]);
    for (class, recorded) in compared.chain(plan::UNTESTED) {
        let names = match common.get(recorded) {
            None => continue,
            Some(Json::Array(none)) if none.is_empty() => continue,
            Some(objects) => objects.as_object()?.keys(),
        };
        let names = names.map(|name| in_common(name)).collect();
        inventory.objects.insert(class.into(), names);
    }
    // Without its modules, the record is not one that this code knows.
    let modules = common.get("Provision")?.as_object()?.iter();
    inventory.modules = modules
        .map(|(module, level)| Some((module.clone(), level.as_str()?.into())))
        .collect::<Option<_>>()?;
    let communities = inventory.objects.remove(plan::COMMUNITIES);
    Some((inventory, communities.unwrap_or_default()))
}

fn bad_reply(message: &str) -> Problem {
    Problem::new(Class::Integrity, "bigip.rest.reply", message)
        .delivered(Delivery::Answered)
        .source("codec:onboarding")
}
