// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One durable permit for each ACME notification and finalization.

use super::{Approval, Order, Request, Status};
use crate::estate::{
    history::{Committed, ConditionalStore, History, HistoryError, ReceiptKind, fingerprint},
    publication::{self, Readback, Record},
};
use bigip_estate::{definitions::Digest, inventory::Time};

/// The exact ACME action requiring an external send.
#[derive(Clone, Copy, Debug)]
pub enum AcmeStep<'a> {
    /// Notify the CA about the existing challenge only after authoritative
    /// readback of its bound value at the effective delegated name.
    Validate {
        name: &'a str,
        authoritative: &'a Readback,
    },
    /// Submit the unchanged CSR to the finalization endpoint of a ready order.
    Finalize,
}

/// Scope of a single submission. Endpoint and order identities are digests of
/// pinned provider locations. The worker keeps the locations and CSR bytes.
#[derive(Debug)]
pub struct AcmeEffect<'a> {
    pub request: &'a Request,
    pub approval: &'a Approval,
    pub provider_order: Digest,
    pub endpoint: Digest,
    pub step: AcmeStep<'a>,
}

impl Order {
    /// Read the existing ACME submission permit. `None` for `challenge`
    /// selects finalization. A retained permit is usable only for inspection.
    #[must_use]
    pub fn acme_attempt(&self, challenge: Option<&str>) -> Option<Digest> {
        self.acme_attempts.get(&step_key(challenge)).copied()
    }
}

impl<S: ConditionalStore> History<S> {
    /// Admit one irreversible submission for the current ordered request. A
    /// successful read of an existing permit or a replay confers no send.
    ///
    /// # Errors
    /// The order, original approval, authoritative observation, endpoint or
    /// current history checkpoint fails the exact scope or state checks.
    pub fn begin_acme_effect(
        &mut self,
        version: u64,
        effect: &AcmeEffect<'_>,
        now: Time,
    ) -> Result<Committed, HistoryError> {
        let slot = effect.request.slot()?;
        let (challenge, proof) = match effect.step {
            AcmeStep::Validate {
                name,
                authoritative,
            } => (
                Some(name),
                Some(
                    publication::check_read(authoritative, now)
                        .map_err(|_| HistoryError::Ineligible)?,
                ),
            ),
            AcmeStep::Finalize => (None, None),
        };
        let step = step_key(challenge);
        let transition = fingerprint("estate.acme-step", &(slot, &step))?;
        let material = (
            effect.request.material()?,
            effect.approval,
            effect.provider_order,
            effect.endpoint,
            proof,
        );
        let permit = fingerprint("estate.acme-send", &(transition, &material))?;
        self.commit(
            version,
            transition,
            "estate.begin-acme-effect",
            &material,
            |image, _| {
                image.current(&effect.approval.run)?;
                let order = image
                    .orders
                    .0
                    .get_mut(&slot)
                    .ok_or(HistoryError::Ineligible)?;
                if order.request != *effect.request
                    || order.run != effect.approval.run
                    || order.original_approval != effect.approval.grant
                    || order.original_valid_until != Some(effect.approval.valid_until)
                    || effect.approval.request != material.0
                    || effect.approval.valid_until <= now
                    || order.provider_order != Some(effect.provider_order)
                {
                    return Err(HistoryError::Ineligible);
                }
                verify_step(order, &effect.step)?;
                if order.acme_attempts.insert(step, permit).is_some() {
                    return Err(HistoryError::Conflict);
                }
                Ok(ReceiptKind::Updated(permit))
            },
        )
    }
}

fn step_key(challenge: Option<&str>) -> String {
    challenge.map_or_else(|| "finalize".into(), |name| format!("validate:{name}"))
}

fn verify_step(order: &Order, step: &AcmeStep<'_>) -> Result<(), HistoryError> {
    match (&order.status, step) {
        (
            Status::Pending,
            AcmeStep::Validate {
                name,
                authoritative,
            },
        ) => {
            let recorded = order
                .challenges
                .get(*name)
                .ok_or(HistoryError::Ineligible)?;
            if authoritative.key == recorded.key
                && authoritative.route == recorded.route
                && authoritative.delegation == recorded.delegation
                && authoritative.values.get(&Record::Txt(recorded.token))
                    == Some(&order.request.owner)
            {
                Ok(())
            } else {
                Err(HistoryError::Ineligible)
            }
        }
        (Status::Ready, AcmeStep::Finalize) => Ok(()),
        _ => Err(HistoryError::Ineligible),
    }
}
