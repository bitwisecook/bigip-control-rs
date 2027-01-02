// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bridge the existing allocator port to the estate's stable reservation journal.

mod compensation;

pub use compensation::{
    EstateCompensation, EstateCompensationProvider, EstateCompensationReceipt,
    compensate_estate_slot, inspect_estate_compensation,
};

use bigip_call::{Call, Class, Delivery, Error, Problem};
use bigip_execution::allocation::{
    Allocation, AllocationProvider, Family, Proposal, Status as ProviderStatus,
};
use bigip_orchestrator::estate::{
    definitions::Digest,
    history::{ConditionalStore, History, HistoryError, reservation},
};

/// Reserve at most once using the existing allocator port. An existing slot is
/// returned before any free-capacity query or external change.
///
/// # Errors
///
/// Returns an explicit blocker on conflicting scope, stale approval or uncertain
/// history. After a lost provider reply, inspect the recorded operation before
/// any subsequent effect.
pub fn ensure_estate_slot(
    call: &Call,
    history: &mut History<impl ConditionalStore>,
    allocator: &dyn AllocationProvider,
    proposal: &reservation::Proposal,
    approval: Digest,
    now: u64,
) -> Result<reservation::Reservation, Error> {
    if let Some(record) = history
        .reservation(proposal.run, &proposal.slot)
        .map_err(|error| storage(&error))?
    {
        return Ok(record);
    }
    call.check()?;
    check_provider(allocator, &proposal.provider)?;
    let version = history.version().map_err(|error| storage(&error))?;
    let transition = Digest::of(
        "estate.allocation-intent",
        &(proposal.run, &proposal.slot, approval),
    )
    .map_err(|_| invalid_scope())?;
    let acquisition = history
        .begin_reservation(version, transition, proposal, approval, now)
        .map_err(|error| storage(&error))?;
    let operation = match acquisition {
        reservation::Acquisition::Existing(existing) => return Ok(*existing),
        reservation::Acquisition::Started { operation, .. } => operation,
    };
    let wire = Proposal {
        id: Digest::of("estate.allocation-slot", &proposal.slot)
            .map_err(|_| invalid_scope())?
            .to_string(),
        scope: proposal.provider.scope.clone(),
        pool: proposal.provider.pool.clone(),
        purpose: proposal.slot.purpose.clone(),
        family: match proposal.slot.family {
            reservation::Family::V4 => Family::V4,
            reservation::Family::V6 => Family::V6,
        },
        address: Some(proposal.address),
        units: 1,
        until: proposal.hold_until,
    };
    let result = allocator.reserve(
        call,
        &wire,
        &proposal.supply.revision,
        &operation.to_string(),
    );
    let record = history
        .reservation(proposal.run, &proposal.slot)
        .map_err(|error| storage(&error))?
        .ok_or_else(invalid_scope)?;
    apply_result(
        history,
        proposal.run,
        &record,
        now,
        Operation::Ensure,
        result,
    )
}

/// Inspect an existing operation through its original authorised provider.
/// No replacement provider can use the uncertain record.
///
/// # Errors
///
/// Returns an error when the exact inspection route or the journal is unavailable.
pub fn inspect_estate_slot(
    call: &Call,
    history: &mut History<impl ConditionalStore>,
    allocator: &dyn AllocationProvider,
    run: Digest,
    slot: &reservation::Slot,
    now: u64,
) -> Result<reservation::Reservation, Error> {
    let record = history
        .reservation(run, slot)
        .map_err(|error| storage(&error))?
        .ok_or_else(|| {
            Problem::new(
                Class::NotFound,
                "bigip.allocation.absent",
                "the estate slot has no reservation",
            )
        })?;
    call.check()?;
    check_provider(allocator, &record.provider)?;
    if matches!(record.status, reservation::Status::Releasing { .. }) {
        return Err(Problem::new(
            Class::Stale,
            "bigip.allocation.provider",
            "inspect the original release through the estate compensation route",
        )
        .into());
    }
    let inspection = allocator.inspect(call, &record.operation.to_string());
    apply_result(history, run, &record, now, Operation::Inspect, inspection)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Operation {
    Ensure,
    Inspect,
}

fn apply_result(
    history: &mut History<impl ConditionalStore>,
    run: Digest,
    record: &reservation::Reservation,
    now: u64,
    operation: Operation,
    result: Result<Allocation, Problem>,
) -> Result<reservation::Reservation, Error> {
    let (address, outcome, error) = match result {
        Ok(value) => {
            let (address, outcome) = observed(record, &value)?;
            (address, outcome, None)
        }
        Err(error) if operation == Operation::Ensure && error.delivery == Delivery::NotSent => {
            let evidence = Digest::of("estate.allocation-not-sent", &record.operation)
                .map_err(|_| invalid_scope())?;
            (
                record.address,
                reservation::Outcome::Refused { evidence },
                Some(error),
            )
        }
        Err(error) => (record.address, reservation::Outcome::Uncertain, Some(error)),
    };
    let version = history.version().map_err(|error| storage(&error))?;
    history
        .observe_reservation(
            version,
            &reservation::Observation {
                operation: record.operation,
                provider: record.provider.clone(),
                address,
                outcome,
            },
            now,
        )
        .map_err(|error| storage(&error))?;
    if let Some(error) = error {
        return Err(error.into());
    }
    history
        .reservation(run, &record.slot)
        .map_err(|error| storage(&error))?
        .ok_or_else(|| invalid_scope().into())
}

fn observed(
    record: &reservation::Reservation,
    value: &Allocation,
) -> Result<(std::net::IpAddr, reservation::Outcome), Problem> {
    if value.operation != record.operation.to_string()
        || value.scope != record.provider.scope
        || value.pool != record.provider.pool
    {
        return Ok((record.address, reservation::Outcome::Uncertain));
    }
    let evidence = Digest::of(
        "estate.allocation-evidence",
        &(
            &value.operation,
            value.status,
            value.epoch,
            &value.scope,
            &value.pool,
            value.address,
            value.units,
            value.until,
            &value.record,
        ),
    )
    .map_err(|_| invalid_scope())?;
    if value.status == ProviderStatus::Refused {
        return Ok((record.address, reservation::Outcome::Refused { evidence }));
    }
    if matches!(
        value.status,
        ProviderStatus::Released | ProviderStatus::Expired
    ) {
        return Ok((record.address, reservation::Outcome::Lost { evidence }));
    }
    let (Some(provider_record), Some(address)) = (value.record.as_ref(), value.address) else {
        return Ok((record.address, reservation::Outcome::Uncertain));
    };
    let lifetime = match (value.status, value.until) {
        (ProviderStatus::Committed, _) => reservation::Lifetime::Permanent,
        (ProviderStatus::Tentative, Some(expires)) => reservation::Lifetime::Held { expires },
        _ => return Ok((record.address, reservation::Outcome::Uncertain)),
    };
    if value.units != 1 {
        return Ok((record.address, reservation::Outcome::Uncertain));
    }
    Ok((
        address,
        reservation::Outcome::Acquired(reservation::Binding {
            provider_record: provider_record.clone(),
            epoch: value.epoch,
            lifetime,
            evidence,
        }),
    ))
}

fn check_provider(
    allocator: &dyn AllocationProvider,
    expected: &reservation::Provider,
) -> Result<(), Problem> {
    let actual = allocator.identity();
    if actual.name == expected.instance && actual.version == expected.revision {
        return Ok(());
    }
    Err(Problem::new(
        Class::Unsupported,
        "bigip.allocation.provider",
        "use the reservation's original inspection route",
    ))
}

fn invalid_scope() -> Problem {
    Problem::new(
        Class::Invalid,
        "bigip.preview.requirements",
        "the approved estate allocation has no valid scoped representation",
    )
}

fn storage(error: &HistoryError) -> Error {
    Problem::new(
        Class::Unsupported,
        "bigip.journal.allocations",
        error.to_string(),
    )
    .into()
}
