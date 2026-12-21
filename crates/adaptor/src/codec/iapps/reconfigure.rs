// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A single protected update followed by generation-bound service readback.

use super::{
    Audit, Call, Delivery, Evidence, FieldAudit, HttpExchange, Json, Outcome, Proof, Receipt,
    Recorder, RestCodec, ReviewedTemplate, SecretToken, Standing, Unit, Verdict, bad_reply, json,
    parameter_groups, pending, safe_error, uncertain,
};

impl<E: HttpExchange> RestCodec<E> {
    pub(super) fn submit_iapp_reconfiguration(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        (path, review, token): (&str, &ReviewedTemplate, &SecretToken),
        recorder: &dyn Recorder,
    ) -> Outcome {
        let not_sent = |cause| Outcome::NotCommitted {
            proof: Proof::NotSent,
            cause,
        };
        let possibly_sent = Receipt::IappReconfiguration {
            sent: true,
            generation: None,
        };
        if let Err(problem) = recorder.receipt(attempt, &possibly_sent) {
            return not_sent(problem);
        }
        let reply = match self
            .driver
            .patch_secret_document(call, path, token, |body| {
                parameter_groups(body)?.insert("executeAction".into(), json!("definition"));
                Ok(())
            }) {
            Ok(reply) => reply,
            Err(problem) if problem.delivery == Delivery::NotSent => {
                return not_sent(safe_error(problem));
            }
            Err(problem) => return uncertain(Some(&possibly_sent), safe_error(problem)),
        };
        let generation = identified_generation(&reply, unit, review);
        let Some(generation) = generation else {
            return uncertain(
                Some(&possibly_sent),
                bad_reply(
                    "iApp reconfiguration did not acknowledge a newer generation of this service",
                ),
            );
        };
        let receipt = Receipt::IappReconfiguration {
            sent: true,
            generation: Some(generation),
        };
        if let Err(problem) = recorder.receipt(attempt, &receipt) {
            return uncertain(Some(&possibly_sent), problem);
        }
        self.resolve_iapp_reconfiguration(call, unit, attempt, path, review, Some(&receipt))
    }

    pub(super) fn resolve_iapp_reconfiguration(
        &self,
        call: &Call,
        unit: &Unit,
        attempt: &str,
        path: &str,
        review: &ReviewedTemplate,
        receipt: Option<&Receipt>,
    ) -> Outcome {
        let Some(Receipt::IappReconfiguration {
            sent: true,
            generation: Some(generation),
        }) = receipt
        else {
            return uncertain(
                receipt,
                pending("the iApp reconfiguration has no attributable generation"),
            );
        };
        let reply = match self.driver.get(call, path) {
            Ok(reply) => reply,
            Err(problem) => return uncertain(receipt, safe_error(problem)),
        };
        if identified_generation(&reply, unit, review) != Some(*generation)
            || reply["strictUpdates"] != "enabled"
            || reply["templateModified"] != "no"
            || reply["templatePrerequisiteErrors"]
                .as_str()
                .is_some_and(|text| !text.trim().is_empty())
        {
            return uncertain(
                receipt,
                pending("the service does not show the acknowledged iApp reconfiguration"),
            );
        }
        Outcome::Committed {
            attempt: attempt.into(),
            readback: Evidence {
                revision: Some(*generation),
                digest: None,
                drift: vec![],
                clear: vec![],
                audit: Some(Audit {
                    key: unit.key.clone(),
                    attempt: attempt.into(),
                    verdict: Verdict::Incomplete,
                    source: "classic-iapps".into(),
                    revision: Some(*generation),
                    fence_generation: None,
                    fields: vec![FieldAudit {
                        path: "generation".into(),
                        baseline: unit
                            .baseline
                            .map_or_else(String::new, |value| value.to_string()),
                        after: generation.to_string(),
                        current: generation.to_string(),
                        standing: Standing::After,
                    }],
                }),
            },
        }
    }
}

fn identified_generation(reply: &Json, unit: &Unit, review: &ReviewedTemplate) -> Option<u64> {
    let generation = reply["generation"].as_u64()?;
    (reply["fullPath"].as_str() == unit.key.name.as_deref()
        && reply["template"] == review.path
        && generation > unit.baseline?)
        .then_some(generation)
}
