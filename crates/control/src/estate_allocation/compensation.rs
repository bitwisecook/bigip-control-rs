// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Attributed recovery of an address release after an uncertain submission.

use bigip_call::{Call, Class, Error, Problem};
use bigip_execution::allocation::AllocationProvider;
use bigip_orchestrator::estate::{
    definitions::Digest,
    history::{Committed, ConditionalStore, History, reservation},
};

use super::{check_provider, invalid_scope, storage};

/// The original, durably admitted request to release one unused allocation.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct EstateCompensation {
    pub attempt: Digest,
    pub operation: Digest,
    pub provider: reservation::Provider,
    pub binding: reservation::Binding,
    pub address: std::net::IpAddr,
    pub approval: Digest,
    pub observed: u64,
    pub expires: u64,
}

/// Provider evidence for the original conditional release.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct EstateCompensationReceipt {
    pub request: EstateCompensation,
    pub released_epoch: u64,
}

/// A provider able to atomically record the original release attempt with
/// the return of its address. Inspection must never initiate a release.
pub trait EstateCompensationProvider: AllocationProvider {
    /// Release only the exact unused right and retain its attempt receipt.
    ///
    /// # Errors
    /// The right, epoch, proof or provider changed, or delivery is unproved.
    fn release_unused(
        &self,
        call: &Call,
        request: &EstateCompensation,
    ) -> Result<EstateCompensationReceipt, Problem>;

    /// Independently inspect that exact release using the original provider.
    ///
    /// # Errors
    /// The provider cannot read or attribute the original attempt.
    fn inspect_release(
        &self,
        call: &Call,
        operation: Digest,
        attempt: Digest,
    ) -> Result<Option<EstateCompensationReceipt>, Problem>;
}

/// Consume one exact approved compensation permit. A reopened request uses
/// the original provider's receipt without replaying the release.
///
/// # Errors
/// Invalid or expired approval, live consumers, lost journal exclusion or
/// incomplete evidence of release.
pub fn compensate_estate_slot(
    call: &Call,
    history: &mut History<impl ConditionalStore>,
    provider: &dyn EstateCompensationProvider,
    proof: &reservation::Compensation,
    approved: Digest,
    now: u64,
) -> Result<reservation::Reservation, Error> {
    call.check()?;
    if proof.digest().map_err(|error| storage(&error))? != approved {
        return Err(invalid_scope().into());
    }
    let record = reservation_for(history, proof.run, &proof.slot)?;
    check_provider(provider, &record.provider)?;
    let reservation::Status::Bound(binding) = &record.status else {
        return inspect_estate_compensation(call, history, provider, proof.run, &proof.slot);
    };
    let version = history.version().map_err(|error| storage(&error))?;
    let transition = Digest::of(
        "estate.release-unused-slot",
        &(record.operation, proof.run, binding.epoch, approved),
    )
    .map_err(|_| invalid_scope())?;
    let admitted = history
        .begin_compensation(version, transition, proof, approved, now)
        .map_err(|error| storage(&error))?;
    let Committed::Applied {
        subject: attempt, ..
    } = admitted
    else {
        return inspect_estate_compensation(call, history, provider, proof.run, &proof.slot);
    };
    let request = EstateCompensation {
        attempt,
        operation: record.operation,
        provider: record.provider.clone(),
        binding: binding.clone(),
        address: record.address,
        approval: approved,
        observed: proof.observed,
        expires: proof.expires,
    };
    let receipt = provider.release_unused(call, &request)?;
    if receipt.request != request {
        return Err(invalid_scope().into());
    }
    confirm_release(history, proof.run, &record.slot, &record, &receipt)
}

/// Recover a recorded compensation using the original provider's receipt.
///
/// # Errors
/// Missing release, changed provider, journal failure or mismatched receipt.
pub fn inspect_estate_compensation(
    call: &Call,
    history: &mut History<impl ConditionalStore>,
    provider: &dyn EstateCompensationProvider,
    run: Digest,
    slot: &reservation::Slot,
) -> Result<reservation::Reservation, Error> {
    call.check()?;
    let record = reservation_for(history, run, slot)?;
    check_provider(provider, &record.provider)?;
    let attempt = match &record.status {
        reservation::Status::Released { .. } => return Ok(record),
        reservation::Status::Releasing { attempt, .. } => *attempt,
        _ => return Err(invalid_scope().into()),
    };
    let Some(receipt) = provider.inspect_release(call, record.operation, attempt)? else {
        return Ok(record);
    };
    if receipt.request.attempt != attempt {
        return Err(invalid_scope().into());
    }
    confirm_release(history, run, slot, &record, &receipt)
}

fn reservation_for(
    history: &mut History<impl ConditionalStore>,
    run: Digest,
    slot: &reservation::Slot,
) -> Result<reservation::Reservation, Error> {
    history
        .reservation(run, slot)
        .map_err(|error| storage(&error))?
        .ok_or_else(|| {
            Problem::new(
                Class::NotFound,
                "bigip.allocation.absent",
                "the estate slot has no reservation",
            )
            .into()
        })
}

fn confirm_release(
    history: &mut History<impl ConditionalStore>,
    run: Digest,
    slot: &reservation::Slot,
    record: &reservation::Reservation,
    receipt: &EstateCompensationReceipt,
) -> Result<reservation::Reservation, Error> {
    let request = &receipt.request;
    let (reservation::Status::Bound(binding) | reservation::Status::Releasing { binding, .. }) =
        &record.status
    else {
        return Err(invalid_scope().into());
    };
    if request.operation != record.operation
        || request.address != record.address
        || request.provider != record.provider
        || &request.binding != binding
        || reservation::compensation_attempt(record.operation, binding.epoch, request.approval)
            .map_err(|error| storage(&error))?
            != request.attempt
    {
        return Err(invalid_scope().into());
    }
    let evidence =
        Digest::of("estate.allocation-release-receipt", receipt).map_err(|_| invalid_scope())?;
    let version = history.version().map_err(|error| storage(&error))?;
    history
        .confirm_compensation(
            version,
            request.attempt,
            request.operation,
            &request.provider,
            receipt.released_epoch,
            evidence,
        )
        .map_err(|error| storage(&error))?;
    reservation_for(history, run, slot)
}
