// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Durable custody, ACME order correlation and certificate evidence.

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::{definitions::Digest, inventory::Time};
use serde::{Deserialize, Serialize};

use super::{Committed, ConditionalStore, History, HistoryError, ReceiptKind, fingerprint};
use crate::estate::publication::{self, Delta, Key, Kind};

mod acme;

pub use acme::{AcmeEffect, AcmeStep};

/// The exact reviewed issuance request. Handles name material held by the
/// configured custody worker. No private key or challenge bytes are stored.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Request {
    pub owner: Digest,
    pub assignment: Digest,
    pub issuer: Digest,
    pub directory: Digest,
    pub account: Digest,
    pub custody: Digest,
    pub names: BTreeSet<String>,
    pub generation: u64,
    pub key_version: Digest,
    pub public_key: Digest,
    pub csr: Digest,
}

impl Request {
    /// Lookup uses stable scope and generation before any provider request.
    ///
    /// # Errors
    /// Empty or invalid names, invalid generation or encoding.
    pub fn slot(&self) -> Result<Digest, HistoryError> {
        if self.names.is_empty()
            || self.generation == 0
            || self
                .names
                .iter()
                .any(|name| !publication::absolute(name.strip_prefix("*.").unwrap_or(name)))
        {
            return Err(HistoryError::Ineligible);
        }
        fingerprint(
            "estate.certificate-slot",
            &(
                self.owner,
                self.issuer,
                self.directory,
                self.account,
                self.custody,
                &self.names,
                self.generation,
            ),
        )
    }

    /// The full reviewed request, including exact custody and CSR material.
    ///
    /// # Errors
    /// Invalid request scope or unrepresentable material.
    pub fn material(&self) -> Result<Digest, HistoryError> {
        self.slot()?;
        fingerprint("estate.certificate-request", self)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Approval {
    pub run: Digest,
    pub request: Digest,
    pub grant: Digest,
    pub valid_until: Time,
}

/// One effective DNS-01 challenge, independently assigned to its delegated
/// zone/view. The handle can only be used by that bound writer.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Challenge {
    pub name: String,
    pub key: Key,
    pub route: Digest,
    pub token: Digest,
    pub delegation: Digest,
}

/// The immutable issued version and custody correspondence proved by the
/// wrapped certificate validator.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Version {
    pub issuer: Digest,
    pub names: BTreeSet<String>,
    pub order: Digest,
    pub csr: Digest,
    pub public_key: Digest,
    pub key_version: Digest,
    pub chain: Digest,
    pub serial: String,
    pub valid_from: Time,
    pub valid_until: Time,
    pub proof: Digest,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Revocation {
    Good,
    Revoked,
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StatusProof {
    pub issuer: Digest,
    pub serial: String,
    pub status: Revocation,
    pub observed: Time,
    pub valid_until: Time,
    pub evidence: Digest,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum EventKind {
    Pending,
    Ready,
    Challenge(Challenge),
    Issued(Box<Version>),
    Refused,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Event {
    pub slot: Digest,
    pub attempt: Digest,
    pub issuer: Digest,
    pub directory: Digest,
    pub account: Digest,
    pub provider_order: Digest,
    pub outcome: EventKind,
    pub proof: Digest,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Status {
    Outstanding,
    Pending,
    Ready,
    Issued(Box<Version>),
    Refused,
    Quarantined,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Order {
    pub request: Request,
    pub run: Digest,
    pub slot: Digest,
    pub attempt: Digest,
    pub original_approval: Digest,
    #[serde(default)]
    pub original_valid_until: Option<Time>,
    pub provider_order: Option<Digest>,
    pub status: Status,
    pub challenges: BTreeMap<String, Challenge>,
    pub revocation: Option<StatusProof>,
    #[serde(default)]
    acme_attempts: BTreeMap<String, Digest>,
}

impl Order {
    /// The single owned challenge change, or its cleanup after terminal proof.
    ///
    /// # Errors
    /// Unknown challenge, an unsettled cleanup, invalid TTL or stale order.
    pub fn challenge_delta(
        &self,
        name: &str,
        ttl: u32,
        cleanup: bool,
    ) -> Result<(&Challenge, Delta), HistoryError> {
        let challenge = self.challenges.get(name).ok_or(HistoryError::Ineligible)?;
        match (&self.status, cleanup) {
            (Status::Issued(_) | Status::Refused, true) => Ok((
                challenge,
                Delta::RemoveChallenge {
                    value: challenge.token,
                },
            )),
            (Status::Pending, false) if ttl > 0 => Ok((
                challenge,
                Delta::AddChallenge {
                    value: challenge.token,
                    ttl,
                },
            )),
            _ => Err(HistoryError::Ineligible),
        }
    }

    /// Return the immutable usable version with current, affirmative
    /// revocation proof. Absence of status is not a successful refresh.
    #[must_use]
    pub fn usable(&self, now: Time) -> Option<&Version> {
        let Status::Issued(version) = &self.status else {
            return None;
        };
        let revocation = self.revocation.as_ref()?;
        (version.valid_from <= now
            && now < version.valid_until
            && revocation.issuer == version.issuer
            && revocation.serial == version.serial
            && revocation.observed <= now
            && revocation.valid_until > now
            && revocation.status == Revocation::Good)
            .then_some(version)
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct Orders(BTreeMap<Digest, Order>);

impl<S: ConditionalStore> History<S> {
    /// Resolve the exact slot before acquiring another order or key.
    ///
    /// # Errors
    /// Invalid slot or unresolved durable history.
    pub fn certificate_order(&mut self, request: &Request) -> Result<Option<Order>, HistoryError> {
        Ok(self.read_image()?.1.orders.0.remove(&request.slot()?))
    }

    /// Consume the one order-send permit. An applied commit may start the
    /// provider request once. Replay or lack of a reply is inspection only.
    ///
    /// # Errors
    /// Stale head, expired or changed approval, or a previously bound slot.
    pub fn begin_certificate_order(
        &mut self,
        version: u64,
        transition: Digest,
        request: &Request,
        approval: &Approval,
        now: Time,
    ) -> Result<Committed, HistoryError> {
        let slot = request.slot()?;
        let attempt = fingerprint("estate.certificate-attempt", &(slot, request.material()?))?;
        self.commit(
            version,
            transition,
            "estate.begin-certificate",
            &(request, approval),
            |image, _| {
                let run = image.current(&approval.run)?;
                if run.deployment != request.owner
                    || approval.request != request.material()?
                    || approval.valid_until <= now
                {
                    return Err(HistoryError::Ineligible);
                }
                if image.orders.0.contains_key(&slot) {
                    return Err(HistoryError::Conflict);
                }
                image.orders.0.insert(
                    slot,
                    Order {
                        request: request.clone(),
                        run: approval.run,
                        slot,
                        attempt,
                        original_approval: approval.grant,
                        original_valid_until: Some(approval.valid_until),
                        provider_order: None,
                        status: Status::Outstanding,
                        challenges: BTreeMap::new(),
                        revocation: None,
                        acme_attempts: BTreeMap::new(),
                    },
                );
                Ok(ReceiptKind::Updated(attempt))
            },
        )
    }

    /// Record the correlated task, challenge or terminal result even when a
    /// newer desired head requires this run to stop forward work.
    ///
    /// # Errors
    /// Scope mismatch, malformed challenge or a certificate that fails the
    /// exact policy and key/CSR correspondence.
    pub fn observe_certificate_order(
        &mut self,
        version: u64,
        event: &Event,
        now: Time,
    ) -> Result<Committed, HistoryError> {
        let transition = fingerprint("estate.certificate-event", event)?;
        self.commit(
            version,
            transition,
            "estate.observe-certificate",
            event,
            |image, _| {
                let order = image
                    .orders
                    .0
                    .get_mut(&event.slot)
                    .ok_or(HistoryError::Ineligible)?;
                if order.attempt != event.attempt
                    || order.request.issuer != event.issuer
                    || order.request.directory != event.directory
                    || order.request.account != event.account
                {
                    return Err(HistoryError::Ineligible);
                }
                if order
                    .provider_order
                    .is_some_and(|prior| prior != event.provider_order)
                {
                    order.status = Status::Quarantined;
                } else {
                    order.provider_order = Some(event.provider_order);
                    apply(order, &event.outcome, event.provider_order, now)?;
                }
                Ok(ReceiptKind::Updated(event.slot))
            },
        )
    }

    /// Refresh the exact issuer/serial status. A revoked version is retained
    /// for audit and remains unusable even if a later record claims it is good.
    ///
    /// # Errors
    /// Missing issued order, wrong serial/issuer or a stale revocation cut.
    pub fn record_certificate_status(
        &mut self,
        version: u64,
        slot: Digest,
        proof: &StatusProof,
        now: Time,
    ) -> Result<Committed, HistoryError> {
        let transition = fingerprint("estate.certificate-status", &(slot, proof))?;
        self.commit(
            version,
            transition,
            "estate.certificate-status",
            &(slot, proof),
            |image, _| {
                let order = image
                    .orders
                    .0
                    .get_mut(&slot)
                    .ok_or(HistoryError::Ineligible)?;
                let Status::Issued(issued) = &order.status else {
                    return Err(HistoryError::Ineligible);
                };
                if issued.issuer != proof.issuer
                    || issued.serial != proof.serial
                    || proof.observed > now
                    || proof.valid_until <= now
                    || order.revocation.as_ref().is_some_and(|prior| {
                        prior.observed >= proof.observed
                            || (prior.status == Revocation::Revoked
                                && proof.status != Revocation::Revoked)
                    })
                {
                    return Err(HistoryError::Conflict);
                }
                order.revocation = Some(proof.clone());
                Ok(ReceiptKind::Updated(slot))
            },
        )
    }
}

fn apply(
    order: &mut Order,
    event: &EventKind,
    provider_order: Digest,
    now: Time,
) -> Result<(), HistoryError> {
    match (&order.status, event) {
        (Status::Quarantined, _) | (Status::Refused, EventKind::Refused) => return Ok(()),
        (Status::Issued(existing), EventKind::Issued(version)) if existing == version => {
            return Ok(());
        }
        (Status::Issued(_) | Status::Refused, _) => {
            order.status = Status::Quarantined;
            return Ok(());
        }
        _ => {}
    }
    match event {
        EventKind::Pending => order.status = Status::Pending,
        EventKind::Ready => order.status = Status::Ready,
        EventKind::Refused => order.status = Status::Refused,
        EventKind::Challenge(challenge) => {
            if !order.request.names.contains(&challenge.name)
                || challenge.key.kind != Kind::Txt
                || !challenge.key.name.starts_with("_acme-challenge.")
                || !publication::absolute(&challenge.key.name)
                || (challenge.key.name != challenge.key.zone
                    && !challenge
                        .key
                        .name
                        .strip_suffix(&challenge.key.zone)
                        .is_some_and(|prefix| prefix.ends_with('.')))
            {
                return Err(HistoryError::Ineligible);
            }
            if order
                .challenges
                .get(&challenge.name)
                .is_some_and(|previous| previous != challenge)
            {
                order.status = Status::Quarantined;
            } else {
                order
                    .challenges
                    .insert(challenge.name.clone(), challenge.clone());
                order.status = Status::Pending;
            }
        }
        EventKind::Issued(version) => {
            if version.issuer != order.request.issuer
                || version.names != order.request.names
                || version.order != provider_order
                || version.csr != order.request.csr
                || version.public_key != order.request.public_key
                || version.key_version != order.request.key_version
                || version.serial.is_empty()
                || version.valid_from > now
                || version.valid_until <= now
            {
                return Err(HistoryError::Ineligible);
            }
            order.status = Status::Issued(version.clone());
        }
    }
    Ok(())
}
