// SPDX-License-Identifier: MIT

//! Unbound instances allocated by the iApps LX block service.

use bigip_application::iapps_lx::{BlockId, ReviewedTemplate, State};
use bigip_call::secret::SecretToken;
use bigip_call::{Call, Class, Delivery, Problem};
use bigip_object::{ObjectRef, Presence, Value};
use bigip_planner::{Change, Operation, iapps_lx as model};

use bigip_transport::HttpExchange;
use serde_json::{Value as Json, json};

use super::{
    BLOCKS, ROUTE, RestCodec, bad_reply, decode, invalid, pending, safe_error, stale, uncertain,
};
use crate::Read;
use crate::audit::{Audit, FieldAudit, Standing, Verdict};
use crate::port::{
    ChangeSet, Evidence, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Unit,
    baseline_digest,
};
use bigip_application::iapps_lx::Block;

struct Creation<'a> {
    name: &'a str,
    template: ReviewedTemplate,
    inputs: &'a SecretToken,
}

struct TemplateInputs {
    processor: String,
    fields: Vec<(String, String)>,
}

impl Creation<'_> {
    fn step(&self) -> Step {
        Step::Rest {
            method: "POST".into(),
            path: BLOCKS.into(),
            body: json!({
                "name": self.name,
                "baseReference": {"link": local_block(&self.template.id)},
                "state": "UNBOUND",
            }),
        }
    }

    fn matches(&self, block: &Block) -> bool {
        block.id != self.template.id
            && block.name == self.name
            && block.base.as_ref() == Some(&self.template.id)
    }

    fn check_unit(unit: &Unit) -> Result<Creation<'_>, Problem> {
        let create = command(&unit.key, &unit.operations)?;
        if unit.steps != [create.step()] || !unit.joined.is_empty() || unit.baseline.is_some() {
            return Err(invalid());
        }
        Ok(create)
    }
}

pub(super) fn unit(change: &ChangeSet) -> Result<Unit, Problem> {
    let [baseline] = change.baselines.as_slice() else {
        return Err(invalid());
    };
    if baseline.presence != Presence::Absent {
        return Err(invalid());
    }
    let create = command(&baseline.key, &change.operations)?;
    Ok(Unit {
        key: baseline.key.clone(),
        route: ROUTE.into(),
        driver: None,
        guarantee: Guarantee::PerStep,
        baseline: None,
        baseline_digest: baseline_digest(baseline),
        additional_baseline: None,
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![create.step()],
        footprint: vec![BLOCKS.into()],
        expect: vec![],
        needs: vec![Need {
            kind: model::KIND.into(),
            operation: "create".into(),
            route: ROUTE.into(),
        }],
        operations: change.operations.clone(),
    })
}

/// The name and the template of the block that this unit creates.
pub(crate) fn new_block(unit: &Unit) -> Option<(String, BlockId)> {
    let create = command(&unit.key, &unit.operations).ok()?;
    Some((create.name.to_owned(), create.template.id))
}

fn command<'a>(key: &'a ObjectRef, operations: &'a [Operation]) -> Result<Creation<'a>, Problem> {
    let name = model::creation_name(key).ok_or_else(invalid)?;
    let [review, input] = operations else {
        return Err(invalid());
    };
    let (Change::Set(Value::Text(review_text)), Change::Secret(token)) =
        (&review.change, &input.change)
    else {
        return Err(invalid());
    };
    if &review.target != key
        || &input.target != key
        || review.field.as_deref() != Some(model::REVIEW)
        || input.field.as_deref() != Some(model::INPUTS)
        || token.version().is_none()
    {
        return Err(invalid());
    }
    let template = serde_json::from_str(review_text).map_err(|_| invalid())?;
    Ok(Creation {
        name,
        template,
        inputs: token,
    })
}

impl<E: HttpExchange> RestCodec<E> {
    pub(super) fn submit_lx_creation(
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
        let create = match Creation::check_unit(unit) {
            Ok(create) => create,
            Err(problem) => return not_sent(problem),
        };
        let template = match self.reviewed_lx_template(call, &create.template) {
            Ok(template) => template,
            Err(problem) => return not_sent(problem),
        };
        let live = match crate::read_codec(call, "iapps-lx", self, &Read::key(unit.key.clone())) {
            Ok(view) => view,
            Err(problem) => return not_sent(problem),
        };
        if live.observation(&unit.key).is_none_or(|observation| {
            observation.presence != Presence::Absent
                || baseline_digest(observation) != unit.baseline_digest
        }) {
            return stale();
        }

        let pending = Receipt::LxCreation {
            block: None,
            sent: true,
        };
        if let Err(problem) = recorder.receipt(attempt, &pending) {
            return not_sent(problem);
        }
        let reply = self
            .driver
            .post_secret_document(call, BLOCKS, create.inputs, |document| {
                prepare(document, &create, &template)
            });
        let reply = match reply {
            Ok(reply) => reply,
            Err(problem) if problem.delivery == Delivery::NotSent => {
                return not_sent(safe_error(problem));
            }
            Err(problem) => return self.lx_failure(call, unit, &pending, problem),
        };
        let acknowledged = match decode(&reply) {
            Ok(block) if create.matches(&block) => block.id,
            _ => {
                return uncertain(
                    Some(&pending),
                    bad_reply(
                        "iApps LX did not acknowledge a new block with the reviewed name and template",
                    ),
                );
            }
        };
        let receipt = Receipt::LxCreation {
            block: Some(acknowledged),
            sent: true,
        };
        if let Err(problem) = recorder.receipt(attempt, &receipt) {
            return uncertain(Some(&pending), problem);
        }
        self.resolve_lx_creation(call, unit, attempt, Some(&receipt))
    }

    pub(super) fn resolve_lx_creation(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Ok(create) = Creation::check_unit(unit) else {
            return uncertain(receipt, invalid());
        };
        let Some(Receipt::LxCreation {
            block: Some(id),
            sent: true,
        }) = receipt
        else {
            return pending(
                receipt,
                "the iApps LX creation has no acknowledged block UUID",
            );
        };
        let block = match self.read_lx_block(call, id) {
            Ok(Some(block))
                if create.matches(&block)
                    && block.state == State::Unbound
                    && block.generation.is_some() =>
            {
                block
            }
            Ok(_) => {
                return pending(
                    receipt,
                    "the acknowledged iApps LX block does not yet show the expected unbound instance",
                );
            }
            Err(problem) => return uncertain(receipt, problem),
        };
        Outcome::Committed {
            attempt: attempt.into(),
            readback: Evidence {
                revision: block.generation,
                digest: None,
                drift: vec![],
                clear: vec![],
                audit: Some(Audit {
                    key: ObjectRef::new(model::KIND, &format!("/{id}")),
                    attempt: attempt.into(),
                    verdict: Verdict::Incomplete,
                    source: "iapps-lx".into(),
                    revision: block.generation,
                    fence_generation: None,
                    fields: vec![FieldAudit {
                        path: "lifecycle".into(),
                        baseline: "absent".into(),
                        after: "unbound".into(),
                        current: "unbound".into(),
                        standing: Standing::After,
                    }],
                }),
            },
        }
    }

    fn reviewed_lx_template(
        &self,
        call: &Call,
        review: &ReviewedTemplate,
    ) -> Result<TemplateInputs, Problem> {
        let reply = self
            .driver
            .get(call, &format!("{BLOCKS}/{}", review.id))
            .map_err(safe_error)?;
        let actual = decode(&reply)?;
        if actual.id != review.id
            || actual.state != State::Template
            || actual.generation != Some(review.generation)
        {
            return Err(Problem::new(
                Class::Stale,
                "bigip.preview.changed",
                "the reviewed iApps LX template changed",
            ));
        }
        let processor = reply["configurationProcessorReference"]["link"]
            .as_str()
            .and_then(local_processor)
            .ok_or_else(invalid_inputs)?;
        let fields = super::inputs::schema(&reply)?;
        Ok(TemplateInputs { processor, fields })
    }
}

fn prepare(
    document: &mut Json,
    create: &Creation<'_>,
    template: &TemplateInputs,
) -> Result<(), Problem> {
    let input_properties = super::inputs::take_values(document, &template.fields)?;
    *document = json!({
        "name": create.name,
        "baseReference": {"link": local_block(&create.template.id)},
        "configurationProcessorReference": {"link": template.processor},
        "state": "UNBOUND",
    });
    document["inputProperties"] = Json::Array(input_properties);
    Ok(())
}

fn local_block(id: &BlockId) -> String {
    format!("https://localhost{BLOCKS}/{id}")
}

fn local_processor(link: &str) -> Option<String> {
    const PREFIX: &str = "/mgmt/shared/iapp/processors/";
    let path = link.strip_prefix("https://localhost").unwrap_or(link);
    let name = path.strip_prefix(PREFIX)?;
    (!matches!(name, "" | "." | "..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
    .then(|| format!("https://localhost{PREFIX}{name}"))
}

fn invalid_inputs() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.path",
        "iApps LX inputs must match the reviewed template and its local processor",
    )
    .delivered(Delivery::NotSent)
}
