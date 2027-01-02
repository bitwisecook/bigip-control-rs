// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Classic iApps over the local iControl REST session.

mod reconfigure;

use bigip_application::iapps::{ReviewedTemplate, Service, Template};
use bigip_call::{
    Call, Class, Delivery, Native as NativeProblem, Problem, RetryClass, secret::SecretToken,
};
use bigip_driver_rest::{is_absent, rest_name};
use bigip_object::{Input, ObjectRef, Value};
use bigip_planner::{Change, iapps as model};
use bigip_transport::{HttpExchange, HttpRequest};
use serde_json::{Value as Json, json};

use super::rest::RestCodec;
use crate::audit::{Audit, FieldAudit, Standing, Verdict};
use crate::port::{
    ChangeSet, Evidence, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Unit,
    baseline_digest, next_check,
};
use crate::{Batch, Native, Read};

/// One classic iApp change, outside a configuration transaction.
pub(crate) const ROUTE: &str = "route:rest-iapp-service:1";

pub(crate) fn is_iapp_kind(kind: &bigip_object::Kind) -> bool {
    matches!(kind.path().as_str(), model::SERVICE | model::TEMPLATE)
}

const SERVICES: &str = "/mgmt/tm/sys/application/service";

enum Action<'a> {
    Create(ReviewedTemplate, &'a SecretToken),
    Reconfigure(ReviewedTemplate, &'a SecretToken),
    Delete,
}

impl Action<'_> {
    fn step(&self, item: &str) -> Step {
        let (method, path) = match self {
            Self::Create(..) => ("POST", SERVICES),
            Self::Reconfigure(..) => ("PATCH", item),
            Self::Delete => ("DELETE", item),
        };
        Step::Rest {
            method: method.into(),
            path: path.into(),
            body: Json::Null,
        }
    }

    fn operation(&self) -> &'static str {
        match self {
            Self::Create(..) => "create",
            Self::Reconfigure(..) => "reconfigure",
            Self::Delete => "delete",
        }
    }
}

impl<E: HttpExchange> RestCodec<E> {
    pub(super) fn iapp_read_into(
        &self,
        call: &Call,
        key: &ObjectRef,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        let path = resource_path(key)?;
        match self.driver.get(call, &path) {
            Ok(reply) => batch.inputs.push(native(key, &reply)?),
            Err(problem) if is_absent(&problem) => batch.absent.push(key.clone()),
            Err(problem) => return Err(safe_error(problem)),
        }
        Ok(())
    }

    pub(super) fn iapp_submit(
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
        let Ok((action, path)) = checked_action(unit) else {
            return not_sent(invalid_service());
        };
        if let Some(refused) = crate::port::unguarded(unit) {
            return refused;
        }
        let live = match crate::read_codec(call, "iapps", self, &Read::key(unit.key.clone())) {
            Ok(view) => view,
            Err(problem) => return not_sent(problem),
        };
        if live.observation(&unit.key).is_none_or(|object| {
            baseline_digest(object) != unit.baseline_digest
                || matches!(&action, Action::Reconfigure(review, _) if object.provenance.revision != unit.baseline || !model::reconfigurable(object, &review.path))
        }) {
            return Outcome::NotCommitted {
                proof: Proof::Stale,
                cause: Problem::new(
                    Class::Stale,
                    "bigip.preview.changed",
                    "the iApp service changed before submission",
                ),
            };
        }
        if let Action::Create(review, _) | Action::Reconfigure(review, _) = &action
            && let Err(problem) = self.check_iapp_template(call, review)
        {
            return not_sent(problem);
        }
        if let Action::Reconfigure(review, token) = &action {
            return self.submit_iapp_reconfiguration(
                call,
                unit,
                attempt,
                (&path, review, token),
                recorder,
            );
        }
        let pending = match &action {
            Action::Create(..) => Receipt::IappCreation {
                sent: true,
                generation: None,
            },
            _ => Receipt::Iapp {
                sent: true,
                acknowledged: false,
            },
        };
        if let Err(problem) = recorder.receipt(attempt, &pending) {
            return not_sent(problem);
        }
        let result = match action {
            Action::Create(review, token) => {
                self.driver
                    .post_secret_document(call, SERVICES, token, |body| {
                        creation_body(body, &unit.key, &review)
                    })
                    .and_then(|reply| {
                        let generation = creation_generation(&reply, unit, &review).ok_or_else(|| {
                        bad_reply("iApp creation did not acknowledge a generation of this service")
                    })?;
                        Ok(Receipt::IappCreation {
                            sent: true,
                            generation: Some(generation),
                        })
                    })
            }
            Action::Reconfigure(..) => unreachable!("reconfiguration uses its generation receipt"),
            Action::Delete => self
                .driver
                .send_raw(call, &HttpRequest::new("DELETE", path), RetryClass::Once)
                .map(|_| Receipt::Iapp {
                    sent: true,
                    acknowledged: true,
                }),
        };
        let acknowledged = match result {
            Ok(acknowledged) => acknowledged,
            Err(problem) if problem.delivery == Delivery::NotSent => {
                return not_sent(safe_error(problem));
            }
            Err(problem) => return not_acknowledged(&pending, problem),
        };
        if let Err(problem) = recorder.receipt(attempt, &acknowledged) {
            return uncertain(Some(&pending), problem);
        }
        self.iapp_resolve(call, unit, attempt, Some(&acknowledged))
    }

    fn check_iapp_template(&self, call: &Call, review: &ReviewedTemplate) -> Result<(), Problem> {
        let key = ObjectRef::new(model::TEMPLATE, &review.path);
        let reply = self
            .driver
            .get(call, &resource_path(&key)?)
            .map_err(safe_error)?;
        let observation = native(&key, &reply)?;
        if observation.revision != Some(review.generation)
            || !clear_prerequisites(&reply["prerequisiteErrors"])
        {
            return Err(Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                "the installed iApp template has changed or has unmet prerequisites",
            ));
        }
        Ok(())
    }

    pub(super) fn iapp_resolve(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Ok((action, path)) = checked_action(unit) else {
            return uncertain(receipt, invalid_service());
        };
        if let Action::Reconfigure(review, _) = &action {
            return self.resolve_iapp_reconfiguration(call, unit, attempt, &path, review, receipt);
        }
        let observed = match self.driver.get(call, &path).map_err(safe_error) {
            Ok(reply) => Some(reply),
            Err(problem) if is_absent(&problem) => None,
            Err(problem) => return uncertain(receipt, problem),
        };
        let present = observed.is_some();
        let (acknowledged, settled, generation) = match (&action, receipt) {
            (
                Action::Create(review, _),
                Some(Receipt::IappCreation {
                    sent: true,
                    generation: Some(generation),
                }),
            ) => (
                true,
                observed.as_ref().is_some_and(|reply| {
                    creation_generation(reply, unit, review) == Some(*generation)
                        && service_ready(reply)
                }),
                Some(*generation),
            ),
            (
                Action::Delete,
                Some(Receipt::Iapp {
                    sent: true,
                    acknowledged: true,
                }),
            ) => (true, !present, None),
            _ => (false, false, None),
        };
        if !acknowledged {
            let message = if present {
                "the iApp service is present and the request was not attributed"
            } else {
                "the iApp service is absent and the request was not attributed"
            };
            return uncertain(receipt, pending(message));
        }
        if !settled {
            return uncertain(
                receipt,
                pending("the service does not show the acknowledged iApp change"),
            );
        }
        if let Action::Create(review, _) = &action
            && let Err(problem) = self.check_iapp_template(call, review)
        {
            return uncertain(receipt, problem);
        }
        let (before, after) = if present {
            ("absent", "present")
        } else {
            ("present", "absent")
        };
        Outcome::Committed {
            attempt: attempt.into(),
            readback: Evidence {
                revision: generation,
                digest: None,
                drift: vec![],
                clear: vec![],
                audit: Some(Audit {
                    key: unit.key.clone(),
                    attempt: attempt.into(),
                    verdict: Verdict::Incomplete,
                    source: "classic-iapps".into(),
                    revision: generation,
                    fence_generation: None,
                    fields: vec![FieldAudit {
                        path: "service".into(),
                        baseline: before.into(),
                        after: after.into(),
                        current: after.into(),
                        standing: Standing::After,
                    }],
                }),
            },
        }
    }
}

pub(super) fn unit(change: &ChangeSet) -> Result<Option<Unit>, Problem> {
    if change.operations.is_empty() {
        return Ok(None);
    }
    let [baseline] = change.baselines.as_slice() else {
        return Err(invalid_service());
    };
    let key = &baseline.key;
    let folder = model::folder(key).ok_or_else(invalid_service)?;
    let action = action(key, &change.operations)?;
    let path = resource_path(key)?;
    Ok(Some(Unit {
        key: key.clone(),
        route: ROUTE.into(),
        driver: None,
        guarantee: Guarantee::PerStep,
        baseline: baseline.provenance.revision,
        baseline_digest: baseline_digest(baseline),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![action.step(&path)],
        footprint: vec![
            folder.into(),
            key.name.as_deref().unwrap_or_default().into(),
        ],
        expect: vec![],
        needs: vec![Need {
            kind: model::SERVICE.into(),
            operation: action.operation().into(),
            route: ROUTE.into(),
        }],
        operations: change.operations.clone(),
    }))
}

pub(super) fn native(key: &ObjectRef, reply: &Json) -> Result<Native, Problem> {
    resource_path(key)?;
    let path = key.name.as_deref().ok_or_else(invalid_service)?;
    if reply["fullPath"] != path {
        return Err(bad_reply("iApps returned a different resource"));
    }
    let generation = reply["generation"].as_u64();
    let json = if key.kind.path() == model::SERVICE {
        let Some(template) = reply["template"]
            .as_str()
            .filter(|name| valid_path(name, 2))
        else {
            return Err(bad_reply("the iApp service has no valid template path"));
        };
        json!(Service {
            path: path.into(),
            folder: model::folder(key).ok_or_else(invalid_service)?.into(),
            template: template.into(),
            generation,
            strict_updates: match reply["strictUpdates"].as_str() {
                Some("enabled") => Some(true),
                Some("disabled") => Some(false),
                _ => None,
            },
            template_modified: match reply["templateModified"].as_str() {
                Some("yes") => Some(true),
                Some("no") => Some(false),
                _ => None,
            },
            prerequisites_failed: reply["templatePrerequisiteErrors"]
                .as_str()
                .map(|s| !s.trim().is_empty()),
        })
    } else {
        json!(Template {
            path: path.into(),
            generation,
            prerequisites_failed: reply["prerequisiteErrors"]
                .as_str()
                .map(|s| !s.trim().is_empty()),
        })
    };
    let mut input = Input::new(key.kind.clone(), path);
    input
        .words
        .insert(model::STATE.into(), json.to_string().into());
    Ok(Native {
        input,
        revision: generation,
    })
}

fn checked_action(unit: &Unit) -> Result<(Action<'_>, String), Problem> {
    let action = action(&unit.key, &unit.operations)?;
    let path = resource_path(&unit.key)?;
    if unit.steps != [action.step(&path)] || !unit.joined.is_empty() {
        return Err(invalid_service());
    }
    Ok((action, path))
}

fn action<'a>(
    key: &ObjectRef,
    operations: &'a [bigip_planner::Operation],
) -> Result<Action<'a>, Problem> {
    if key.kind.path() != model::SERVICE || operations.iter().any(|op| &op.target != key) {
        return Err(invalid_service());
    }
    match operations {
        [delete] if delete.change == Change::Delete && delete.field.is_none() => Ok(Action::Delete),
        [review, parameters]
            if matches!(
                review.field.as_deref(),
                Some(model::REVIEW | model::RECONFIGURE)
            ) && parameters.field.as_deref() == Some(model::PARAMETERS) =>
        {
            let (Change::Set(Value::Text(text)), Change::Secret(token)) =
                (&review.change, &parameters.change)
            else {
                return Err(invalid_service());
            };
            let reconfigure = review.field.as_deref() == Some(model::RECONFIGURE);
            let review: ReviewedTemplate =
                serde_json::from_str(text).map_err(|_| invalid_service())?;
            if !valid_path(&review.path, 2) || token.version().is_none() {
                return Err(invalid_service());
            }
            Ok(if reconfigure {
                Action::Reconfigure(review, token)
            } else {
                Action::Create(review, token)
            })
        }
        _ => Err(invalid_service()),
    }
}

fn service_ready(reply: &Json) -> bool {
    reply["strictUpdates"] == "enabled"
        && reply["templateModified"] == "no"
        && clear_prerequisites(&reply["templatePrerequisiteErrors"])
}

fn clear_prerequisites(value: &Json) -> bool {
    value.is_null()
        || value
            .as_str()
            .is_some_and(|message| message.trim().is_empty())
}

fn creation_generation(reply: &Json, unit: &Unit, review: &ReviewedTemplate) -> Option<u64> {
    let path = reply["fullPath"].as_str()?;
    if Some(path) != unit.key.name.as_deref() || reply["template"] != review.path {
        return None;
    }
    reply["generation"].as_u64()
}

fn creation_body(
    body: &mut Json,
    key: &ObjectRef,
    review: &ReviewedTemplate,
) -> Result<(), Problem> {
    let parameters = parameter_groups(body)?;
    let service = key.name.as_deref().ok_or_else(invalid_service)?;
    let (partition, rest) = service
        .trim_start_matches('/')
        .split_once('/')
        .ok_or_else(invalid_service)?;
    let (_, name) = rest.rsplit_once('/').ok_or_else(invalid_service)?;
    parameters.insert("partition".into(), json!(partition));
    parameters.insert("name".into(), json!(name));
    parameters.insert("template".into(), json!(review.path));
    parameters.insert("strictUpdates".into(), json!("enabled"));
    Ok(())
}

fn parameter_groups(body: &mut Json) -> Result<&mut serde_json::Map<String, Json>, Problem> {
    let parameters = body.as_object_mut().ok_or_else(invalid_parameters)?;
    for (group, entries) in &*parameters {
        if !matches!(group.as_str(), "variables" | "tables" | "lists") {
            return Err(invalid_parameters());
        }
        let entries = entries.as_array().ok_or_else(invalid_parameters)?;
        let mut names = std::collections::BTreeSet::new();
        if !entries.iter().all(|entry| {
            entry["name"]
                .as_str()
                .is_some_and(|name| !name.is_empty() && names.insert(name))
        }) {
            return Err(invalid_parameters());
        }
    }
    Ok(parameters)
}

fn invalid_parameters() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.path",
        "iApp parameters must contain named variables, tables or lists",
    )
}

fn valid_path(path: &str, count: usize) -> bool {
    let Some(path) = path.strip_prefix('/') else {
        return false;
    };
    let mut segments = path.split('/');
    (&mut segments)
        .take(count)
        .filter(|part| {
            !matches!(*part, "" | "." | "..")
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        })
        .count()
        == count
        && segments.next().is_none()
}

fn resource_path(key: &ObjectRef) -> Result<String, Problem> {
    let Some(name) = key.name.as_deref().filter(|_| key.parent.is_none()) else {
        return Err(invalid_service());
    };
    match key.kind.path().as_str() {
        model::SERVICE if valid_path(name, 3) && model::folder(key).is_some() => {}
        model::TEMPLATE if valid_path(name, 2) => {}
        _ => return Err(invalid_service()),
    }
    Ok(format!("/mgmt/tm/{}/{}", key.kind.path(), rest_name(name)))
}

fn uncertain(receipt: Option<&Receipt>, cause: Problem) -> Outcome {
    Outcome::InDoubt {
        receipt: receipt.cloned(),
        next_check: next_check(),
        cause,
    }
}

/// The outcome of a write that the device did not acknowledge. A 400 with a
/// message ID says that the device examined the change and refused it.
fn not_acknowledged(receipt: &Receipt, error: Problem) -> Outcome {
    let native = &error.native;
    let refused = error.delivery == Delivery::Answered
        && native.status == Some(400)
        && native.message_id.is_some();
    if !refused {
        return uncertain(Some(receipt), safe_error(error));
    }
    let message_id = native.message_id.clone();
    // The lines after the first one are of the script of the template.
    let text = native.text.as_deref().and_then(|text| text.lines().next());
    let text = text.map(str::to_owned);
    let mut problem = safe_error(error);
    problem.message = "BIG-IP refused the change of the iApp service".into();
    problem.native.message_id = message_id;
    problem.native.text = text;
    Outcome::Refused {
        step: Some(0),
        problem,
    }
}

fn invalid_service() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.path",
        "invalid classic iApp service or template key",
    )
}

fn pending(message: &str) -> Problem {
    Problem::new(Class::Unavailable, "bigip.commit.unknown", message)
        .delivered(Delivery::MaybeDelivered)
}

fn bad_reply(message: &str) -> Problem {
    Problem::new(Class::Integrity, "bigip.rest.reply", message).delivered(Delivery::Answered)
}

fn safe_error(error: Problem) -> Problem {
    // Service and template replies can echo deployment parameters and scripts.
    let mut problem = Problem::new(error.class, &error.code, "classic iApps request failed");
    problem.delivery = error.delivery;
    problem.retry = error.retry;
    problem.retry_class = error.retry_class;
    problem.native = Box::new(NativeProblem {
        status: error.native.status,
        attempts: error.native.attempts,
        ..NativeProblem::default()
    });
    problem.source("codec:iapps")
}
