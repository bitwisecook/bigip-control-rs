// SPDX-License-Identifier: MIT

//! Protected inputs and generation evidence for an iApps LX block.

use bigip_application::iapps_lx::{Block, BlockId, State};
use bigip_call::{Call, Class, Delivery, Problem, secret::SecretToken};
use bigip_object::Value;
use bigip_planner::iapps_lx::{STATE, can_update, update_inputs};
use bigip_transport::HttpExchange;
use serde_json::{Value as Json, json};

use super::{
    BLOCKS, RestCodec, bad_reply, block_id, decode, invalid, pending, safe_error, stale, uncertain,
};
use crate::Read;
use crate::audit::{Audit, Verdict};
use crate::port::{Evidence, Outcome, Proof, Receipt, Recorder, Step, Unit, baseline_digest};

pub(super) fn schema(reply: &Json) -> Result<Vec<(String, String)>, Problem> {
    let properties = match reply.get("inputProperties") {
        None => &[][..],
        Some(fields) => fields
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(invalid_inputs)?,
    };
    properties
        .iter()
        .map(|entry| {
            // Decode has already checked the input IDs and their uniqueness.
            let id = entry["id"].as_str().ok_or_else(invalid_inputs)?;
            let kind = entry["type"]
                .as_str()
                .filter(|kind| !kind.is_empty() && !kind.chars().any(char::is_control))
                .ok_or_else(invalid_inputs)?;
            Ok((id.to_owned(), kind.to_owned()))
        })
        .collect()
}

pub(super) fn take_values(
    document: &mut Json,
    fields: &[(String, String)],
) -> Result<Vec<Json>, Problem> {
    let values = document.as_object_mut().ok_or_else(invalid_inputs)?;
    if values.len() != fields.len() || !fields.iter().all(|(id, _)| values.contains_key(id)) {
        return Err(invalid_inputs());
    }
    Ok(fields
        .iter()
        .map(|(id, kind)| {
            let value = values.remove(id).unwrap_or(Json::Null);
            Json::Object(serde_json::Map::from_iter([
                ("id".into(), Json::String(id.clone())),
                ("type".into(), Json::String(kind.clone())),
                ("value".into(), value),
            ]))
        })
        .collect())
}

pub(super) fn step(id: &BlockId) -> Step {
    Step::Rest {
        method: "PATCH".into(),
        path: format!("{BLOCKS}/{id}"),
        body: Json::Null,
    }
}

fn checked(unit: &Unit) -> Result<(BlockId, &SecretToken), Problem> {
    let [op] = unit.operations.as_slice() else {
        return Err(invalid());
    };
    let id = block_id(&unit.key)?;
    let token = update_inputs(op).ok_or_else(invalid)?;
    if op.target != unit.key
        || unit.steps != [step(&id)]
        || !unit.joined.is_empty()
        || unit.baseline.is_none()
    {
        return Err(invalid());
    }
    Ok((id, token))
}

impl<E: HttpExchange> RestCodec<E> {
    pub(super) fn submit_lx_input_update(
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
        let Ok((id, token)) = checked(unit) else {
            return not_sent(invalid());
        };

        let view = match crate::read_codec(call, "iapps-lx", self, &Read::key(unit.key.clone())) {
            Ok(found) => found,
            Err(problem) => return not_sent(problem),
        };
        let observed = view
            .observation(&unit.key)
            .filter(|object| baseline_digest(object) == unit.baseline_digest)
            .and_then(|object| match object.field(STATE).value() {
                Some(Value::Text(text)) => serde_json::from_str::<Block>(text).ok(),
                _ => None,
            });
        let Some(observed) =
            observed.filter(|block| can_update(block.state) && block.generation == unit.baseline)
        else {
            return stale();
        };
        let raw = match self.read_lx_document(call, &id) {
            Ok(Some((current, raw))) if current == observed => raw,
            Ok(_) => return stale(),
            Err(problem) => return not_sent(problem),
        };
        let fields = match schema(&raw) {
            Ok(fields) if !fields.is_empty() => fields,
            Ok(_) => return not_sent(invalid_inputs()),
            Err(problem) => return not_sent(problem),
        };
        drop(raw);
        let receipt = Receipt::LxInputUpdate {
            generation: None,
            state: observed.state,
            sent: true,
        };
        if let Err(problem) = recorder.receipt(attempt, &receipt) {
            return not_sent(problem);
        }
        let accepted = match self.driver.patch_secret_document(
            call,
            &format!("{BLOCKS}/{id}"),
            token,
            |body| {
                let values = take_values(body, &fields)?;
                *body = json!({});
                // A bound block takes new inputs only when it binds again.
                if observed.state == State::Bound {
                    body["state"] = json!("BINDING");
                }
                body["inputProperties"] = Json::Array(values);
                Ok(())
            },
        ) {
            Ok(reply) => reply,
            Err(problem) if problem.delivery == Delivery::NotSent => {
                return not_sent(safe_error(problem));
            }
            Err(problem) => return self.lx_failure(call, unit, &receipt, problem),
        };
        let Ok(acknowledged) = decode(&accepted) else {
            return uncertain(
                Some(&receipt),
                bad_reply("iApps LX did not acknowledge the input update"),
            );
        };
        if acknowledged.id != id
            || acknowledged.name != observed.name
            || acknowledged.base != observed.base
            || acknowledged.generation <= unit.baseline
        {
            return uncertain(
                Some(&receipt),
                bad_reply("iApps LX did not acknowledge this block at a newer generation"),
            );
        }
        let confirmed = Receipt::LxInputUpdate {
            generation: acknowledged.generation,
            state: observed.state,
            sent: true,
        };
        if let Err(problem) = recorder.receipt(attempt, &confirmed) {
            return uncertain(Some(&receipt), problem);
        }
        self.await_steady_block(call, &id, unit.baseline);
        self.resolve_lx_input_update(call, unit, attempt, Some(&confirmed))
    }

    pub(super) fn resolve_lx_input_update(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Ok((id, _)) = checked(unit) else {
            return uncertain(receipt, invalid());
        };
        let Some(Receipt::LxInputUpdate {
            generation: Some(generation),
            state,
            sent: true,
        }) = receipt
        else {
            return pending(
                receipt,
                "the iApps LX input update has no acknowledged generation",
            );
        };
        if Some(*generation) <= unit.baseline || !can_update(*state) {
            return uncertain(
                receipt,
                bad_reply("the input update receipt does not match the preview"),
            );
        }
        let block = match self.read_lx_block(call, &id) {
            // The processor of a bound block writes it again when the bind ends,
            // so its generation can be later than the acknowledged one.
            Ok(Some(block))
                if block.state == *state
                    && (block.generation == Some(*generation)
                        || *state == State::Bound && block.generation > Some(*generation)) =>
            {
                block
            }
            Ok(Some(block)) if super::failed(&block, unit.baseline) => {
                return super::processor_failed(unit);
            }
            Ok(_) => {
                return pending(
                    receipt,
                    "the block does not show the acknowledged input generation in its steady state",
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
                    key: unit.key.clone(),
                    attempt: attempt.into(),
                    verdict: Verdict::Incomplete,
                    source: "iapps-lx".into(),
                    revision: block.generation,
                    fence_generation: None,
                    fields: vec![],
                }),
            },
        }
    }
}

fn invalid_inputs() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.path",
        "iApps LX inputs must match the reviewed input IDs and types",
    )
    .delivered(Delivery::NotSent)
}
