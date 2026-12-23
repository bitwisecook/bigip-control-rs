// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Workload block lifecycle and readback through the fixed local LX block service.

mod creation;
mod inputs;

use std::collections::BTreeSet;

use bigip_application::iapps_lx::{self as model, Block, BlockId, Lifecycle, State};
use bigip_call::{Call, Class, Delivery, Native as NativeProblem, Problem, RetryClass};
use bigip_object::{Input, ObjectRef};
use bigip_planner::iapps_lx::{creation_name, observed_state, of_operation, update_inputs};
use bigip_transport::{HttpExchange, HttpRequest};
use serde_json::{Value as Json, json};

use super::rest::RestCodec;
use crate::audit::{Audit, FieldAudit, Standing, Verdict};
use crate::port::{
    ChangeSet, Evidence, Guarantee, Need, Outcome, Proof, Receipt, Recorder, Step, Unit,
    baseline_digest, next_check,
};
use crate::{Batch, Native, Read};

pub(crate) const ROUTE: &str = "route:rest-iapps-lx-block:1";

const BLOCKS: &str = "/mgmt/shared/iapp/blocks";

#[cfg(not(target_family = "wasm"))]
const CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(200);
#[cfg(not(target_family = "wasm"))]
const CHECKS_WITHOUT_DEADLINE: u32 = 50;

impl<E: HttpExchange> RestCodec<E> {
    pub(super) fn lx_block_into(
        &self,
        call: &Call,
        key: &ObjectRef,
        batch: &mut Batch,
    ) -> Result<(), Problem> {
        if let Some(name) = creation_name(key) {
            let blocks = self.read_lx_catalogue(call)?;
            if let Some(block) = blocks.iter().find(|block| block.name == name) {
                let mut observed = native(block);
                observed.input.name.clone_from(&key.name);
                batch.inputs.push(observed);
            } else {
                batch.absent.push(key.clone());
            }
            return Ok(());
        }
        let id = block_id(key)?;
        match self.read_lx_block(call, &id)? {
            Some(block) => batch.inputs.push(native(&block)),
            None => batch.absent.push(key.clone()),
        }
        Ok(())
    }

    pub(super) fn lx_blocks_into(&self, call: &Call, batch: &mut Batch) -> Result<(), Problem> {
        batch
            .inputs
            .extend(self.read_lx_catalogue(call)?.iter().map(native));
        Ok(())
    }

    pub(super) fn read_lx_catalogue(&self, call: &Call) -> Result<Vec<Block>, Problem> {
        let reply = self.driver.get(call, BLOCKS).map_err(safe_error)?;
        let items = reply["items"]
            .as_array()
            .ok_or_else(|| bad_reply("the block catalogue has no item list"))?;
        if !reply["nextLink"].is_null()
            || reply
                .get("totalItems")
                .is_some_and(|count| count.as_u64() != Some(items.len() as u64))
        {
            return Err(bad_reply("the block catalogue is incomplete"));
        }
        let mut distinct = BTreeSet::new();
        let mut blocks = Vec::with_capacity(items.len());
        for item in items {
            let block = decode(item)?;
            if !distinct.insert(block.id.clone()) {
                return Err(bad_reply("the block catalogue returned the same ID twice"));
            }
            blocks.push(block);
        }
        Ok(blocks)
    }

    fn read_lx_block(&self, call: &Call, id: &BlockId) -> Result<Option<Block>, Problem> {
        Ok(self.read_lx_document(call, id)?.map(|(block, _)| block))
    }

    fn read_lx_document(
        &self,
        call: &Call,
        id: &BlockId,
    ) -> Result<Option<(Block, Json)>, Problem> {
        match self.driver.get(call, &format!("{BLOCKS}/{id}")) {
            Ok(reply) => {
                let block = decode(&reply)?;
                if &block.id != id {
                    return Err(bad_reply("the block service replied with a different ID"));
                }
                Ok(Some((block, reply)))
            }
            Err(problem) if problem.class == Class::NotFound => Ok(None),
            Err(problem) => Err(safe_error(problem)),
        }
    }

    pub(super) fn lx_submit(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        recorder: &dyn Recorder,
    ) -> Outcome {
        if creation_name(&unit.key).is_some() {
            return self.submit_lx_creation(call, unit, attempt, recorder);
        }
        if unit.operations.iter().any(|op| update_inputs(op).is_some()) {
            return self.submit_lx_input_update(call, unit, attempt, recorder);
        }
        let not_sent = |cause| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        };
        let Ok((id, action)) = checked(unit) else {
            return not_sent(invalid());
        };
        let observed = match crate::read_codec(call, "iapps-lx", self, &Read::key(unit.key.clone()))
        {
            Ok(view) => view,
            Err(problem) => return not_sent(problem),
        };
        if observed.observation(&unit.key).is_none_or(|object| {
            !observed_state(object).is_some_and(|state| action.accepts(state))
                || object.provenance.revision != unit.baseline
                || baseline_digest(object) != unit.baseline_digest
        }) {
            return stale();
        }
        let pending = Receipt::LxBlock {
            sent: true,
            acknowledged: false,
        };
        if let Err(problem) = recorder.receipt(attempt, &pending) {
            return not_sent(problem);
        }
        let Step::Rest { method, path, body } = step(&id, action) else {
            return uncertain(Some(&pending), invalid());
        };
        let mut request = HttpRequest::new(&method, path);
        if !body.is_null() {
            request = request.json(&body.to_string());
        }
        match self.driver.send_raw(call, &request, RetryClass::Once) {
            Ok(reply) => {
                // 202: the device accepted the change and its processor still
                // runs. The readback shows when the block is steady.
                let identified = matches!(reply.status, 200 | 202)
                    && serde_json::from_slice::<Json>(&reply.body)
                        .ok()
                        .and_then(|value| {
                            value["id"].as_str().and_then(|id| BlockId::parse(id).ok())
                        })
                        .as_ref()
                        == Some(&id);
                if !identified {
                    return uncertain(
                        Some(&pending),
                        bad_reply("the response did not acknowledge this iApps LX block"),
                    );
                }
            }
            Err(problem) if problem.delivery == Delivery::NotSent => {
                return not_sent(safe_error(problem));
            }
            Err(problem) => return self.lx_failure(call, unit, &pending, problem),
        }
        let receipt = Receipt::LxBlock {
            sent: true,
            acknowledged: true,
        };
        if let Err(problem) = recorder.receipt(attempt, &receipt) {
            return uncertain(Some(&pending), problem);
        }
        self.await_steady_block(call, &id, unit.baseline);
        self.lx_resolve(call, unit, attempt, Some(&receipt))
    }

    /// Waits while the processor of a block works on an accepted change, up to
    /// the deadline of the call. The readback that follows decides the outcome.
    fn await_steady_block(&self, call: &Call, id: &BlockId, baseline: Option<u64>) {
        #[cfg(not(target_family = "wasm"))]
        for check in 0_u32.. {
            let working = matches!(self.read_lx_block(call, id), Ok(Some(block))
                if matches!(block.state, State::Binding | State::Unbinding)
                    || block.generation <= baseline);
            if !working || call.remaining().is_none() && check == CHECKS_WITHOUT_DEADLINE {
                return;
            }
            call.sleep(CHECK_INTERVAL);
        }
        #[cfg(target_family = "wasm")]
        let _ = (call, id, baseline);
    }

    /// The outcome of a request that the block service answered with an error,
    /// or did not answer. A 4xx reply is a refusal, unless the readback shows
    /// that the block changed.
    fn lx_failure(&self, call: &Call, unit: &Unit, sent: &Receipt, cause: Problem) -> Outcome {
        let refused =
            cause.delivery == Delivery::Answered && matches!(cause.native.status, Some(400..=499));
        let changed = || {
            crate::read_codec(call, "iapps-lx", self, &Read::key(unit.key.clone())).is_ok_and(
                |view| {
                    view.observation(&unit.key)
                        .is_none_or(|object| baseline_digest(object) != unit.baseline_digest)
                },
            )
        };
        if !refused || changed() {
            return uncertain(Some(sent), safe_error(cause));
        }
        Outcome::Refused {
            step: None,
            problem: safe_error(cause),
        }
    }

    pub(super) fn lx_resolve(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        if creation_name(&unit.key).is_some() {
            return self.resolve_lx_creation(call, unit, attempt, receipt);
        }
        if unit.operations.iter().any(|op| update_inputs(op).is_some()) {
            return self.resolve_lx_input_update(call, unit, attempt, receipt);
        }
        let Ok((id, action)) = checked(unit) else {
            return uncertain(receipt, invalid());
        };
        if !matches!(
            receipt,
            Some(Receipt::LxBlock {
                sent: true,
                acknowledged: true
            })
        ) {
            return pending(
                receipt,
                "the iApps LX request could not be attributed to this attempt",
            );
        }
        let block = match self.read_lx_block(call, &id) {
            Ok(block) => block,
            Err(problem) => return uncertain(receipt, problem),
        };
        let revision = match block {
            None if action == Lifecycle::Delete => None,
            Some(block)
                if Some(block.state) == action.after() && block.generation > unit.baseline =>
            {
                block.generation
            }
            Some(block) if failed(&block, unit.baseline) => return processor_failed(unit),
            _ => {
                return pending(
                    receipt,
                    "the block does not yet show the acknowledged iApps LX change",
                );
            }
        };
        // A block after a failed bind takes the same steps, so the state before
        // is the usual one only.
        let (before, after) = match action {
            Lifecycle::Activate => ("unbound or error", "bound"),
            Lifecycle::Deactivate => ("bound or error", "unbound"),
            Lifecycle::Delete => ("unbound or error", "absent"),
        };
        Outcome::Committed {
            attempt: attempt.into(),
            readback: Evidence {
                revision,
                digest: None,
                drift: vec![],
                clear: vec![],
                audit: Some(Audit {
                    key: unit.key.clone(),
                    attempt: attempt.into(),
                    verdict: Verdict::Incomplete,
                    source: "iapps-lx".into(),
                    revision,
                    fence_generation: None,
                    fields: vec![FieldAudit {
                        path: "lifecycle".into(),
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
    if change
        .operations
        .first()
        .is_some_and(|op| creation_name(&op.target).is_some())
    {
        return creation::unit(change).map(Some);
    }
    let ([baseline], [operation]) = (change.baselines.as_slice(), change.operations.as_slice())
    else {
        return Err(invalid());
    };
    let key = &baseline.key;
    let id = block_id(key)?;
    if &operation.target != key {
        return Err(invalid());
    }
    let (step, needed) = if update_inputs(operation).is_some() {
        (inputs::step(&id), "update-inputs")
    } else {
        let action = of_operation(operation).ok_or_else(invalid)?;
        (step(&id, action), action.operation())
    };
    Ok(Some(Unit {
        key: key.clone(),
        route: ROUTE.into(),
        guarantee: Guarantee::PerStep,
        baseline: baseline.provenance.revision,
        baseline_digest: baseline_digest(baseline),
        fence: String::new(),
        guard: vec![],
        joined: vec![],
        steps: vec![step],
        footprint: vec![format!("{BLOCKS}/{id}")],
        expect: vec![],
        needs: vec![Need {
            kind: model::KIND.into(),
            operation: needed.into(),
            route: ROUTE.into(),
        }],
        operations: change.operations.clone(),
    }))
}

fn checked(unit: &Unit) -> Result<(BlockId, Lifecycle), Problem> {
    let [operation] = unit.operations.as_slice() else {
        return Err(invalid());
    };
    let id = block_id(&unit.key)?;
    let action = of_operation(operation).ok_or_else(invalid)?;
    if operation.target != unit.key
        || unit.steps != [step(&id, action)]
        || !unit.joined.is_empty()
        || unit.baseline.is_none()
    {
        return Err(invalid());
    }
    Ok((id, action))
}

fn block_id(key: &ObjectRef) -> Result<BlockId, Problem> {
    key.name
        .as_deref()
        .filter(|_| key.kind.path() == model::KIND && key.parent.is_none())
        .and_then(|name| name.strip_prefix('/'))
        .ok_or_else(invalid)
        .and_then(BlockId::parse)
}

fn step(id: &BlockId, action: Lifecycle) -> Step {
    let (method, body) = match action {
        Lifecycle::Activate => ("PATCH", json!({"state": "BINDING"})),
        Lifecycle::Deactivate => ("PATCH", json!({"state": "UNBINDING"})),
        Lifecycle::Delete => ("DELETE", Json::Null),
    };
    Step::Rest {
        method: method.into(),
        path: format!("{BLOCKS}/{id}"),
        body,
    }
}

fn invalid() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.path",
        "invalid iApps LX block lifecycle operation",
    )
}

/// Whether the processor failed after the change of this unit.
fn failed(block: &Block, baseline: Option<u64>) -> bool {
    block.state == State::Error && block.generation > baseline
}

/// The device took the change, and its processor could not finish it. The
/// block is steady, so the run ends and a later change can repair it.
fn processor_failed(unit: &Unit) -> Outcome {
    Outcome::Refused {
        step: None,
        problem: Problem::new(
            Class::Refused,
            "bigip.commit.failed",
            "the iApps LX processor failed, and the block is in the state ERROR",
        )
        .delivered(Delivery::Answered)
        .target(unit.key.to_string())
        .source("codec:iapps-lx"),
    }
}

fn stale() -> Outcome {
    Outcome::NotCommitted {
        proof: Proof::Stale,
        cause: Problem::new(
            Class::Stale,
            "bigip.preview.changed",
            "the iApps LX block changed before submission",
        ),
    }
}

fn pending(receipt: Option<&Receipt>, message: &str) -> Outcome {
    uncertain(
        receipt,
        Problem::new(Class::Unavailable, "bigip.commit.unknown", message)
            .delivered(Delivery::MaybeDelivered),
    )
}

fn uncertain(receipt: Option<&Receipt>, cause: Problem) -> Outcome {
    Outcome::InDoubt {
        next_check: next_check(),
        receipt: receipt.cloned(),
        cause,
    }
}

fn decode(reply: &Json) -> Result<Block, Problem> {
    let id = reply["id"]
        .as_str()
        .and_then(|id| BlockId::parse(id).ok())
        .ok_or_else(|| bad_reply("iApps LX did not identify its block"))?;
    let name = reply["name"]
        .as_str()
        .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
        .ok_or_else(|| bad_reply("the iApps LX block has no valid name"))?;
    let state = match reply["state"].as_str() {
        Some("TEMPLATE") => State::Template,
        Some("UNBOUND") => State::Unbound,
        Some("BINDING") => State::Binding,
        Some("BOUND") => State::Bound,
        Some("UNBINDING") => State::Unbinding,
        // The block then has an error text that can repeat the input values,
        // so nothing reads it.
        Some("ERROR") => State::Error,
        _ => State::Unknown,
    };
    // Keep a local base ID for lineage. Never follow a reference in a reply.
    let base = reply["baseReference"]["link"].as_str().and_then(|link| {
        let path = link.strip_prefix("https://localhost").unwrap_or(link);
        let id = path
            .split('?')
            .next()?
            .strip_prefix(BLOCKS)?
            .strip_prefix('/')?;
        BlockId::parse(id).ok()
    });
    let mut inputs = BTreeSet::new();
    if let Some(properties) = reply.get("inputProperties") {
        let properties = properties
            .as_array()
            .ok_or_else(|| bad_reply("iApps LX input properties are incomplete"))?;
        for property in properties {
            let id = property["id"]
                .as_str()
                .filter(|id| !id.is_empty() && !id.chars().any(char::is_control))
                .ok_or_else(|| bad_reply("an iApps LX input has no valid ID"))?;
            if !inputs.insert(id.to_owned()) {
                return Err(bad_reply("an iApps LX input ID appeared twice"));
            }
        }
    }
    Ok(Block {
        id,
        name: name.into(),
        generation: reply["generation"].as_u64(),
        state,
        base,
        inputs: inputs.into_iter().collect(),
    })
}

fn native(block: &Block) -> Native {
    let mut input = Input::new(model::KIND, &format!("/{}", block.id));
    input.words.insert(
        model::STATE.into(),
        serde_json::json!(block).to_string().into(),
    );
    Native {
        input,
        revision: block.generation,
    }
}

fn bad_reply(message: &str) -> Problem {
    Problem::new(Class::Integrity, "bigip.rest.reply", message).delivered(Delivery::Answered)
}

fn safe_error(error: Problem) -> Problem {
    let mut problem = Problem::new(error.class, &error.code, "iApps LX block request failed");
    problem.delivery = error.delivery;
    problem.retry = error.retry;
    problem.retry_class = error.retry_class;
    problem.native = Box::new(NativeProblem {
        status: error.native.status,
        attempts: error.native.attempts,
        ..NativeProblem::default()
    });
    problem.source("codec:iapps-lx")
}
