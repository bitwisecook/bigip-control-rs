// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Conditional consistency settlement for the admitted graph and current head.

use std::collections::{BTreeMap, BTreeSet};

use bigip_estate::{definitions::Digest, inventory::Time};
use serde::{Deserialize, Serialize};

use super::{
    Committed, ConditionalStore, History, HistoryError, Image, Progress, ReceiptKind, fingerprint,
};
use crate::estate::{
    consistency::{Contract, Cut, ObligationKey, Reading},
    decision,
};

/// The accepted configuration report. Evidence values live in their scoped
/// source; the journal keeps the exact obligation and source evidence handle.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Settlement {
    pub accepted: u64,
    pub desired: Digest,
    pub contract: Digest,
    pub cut: Cut,
    pub report: Digest,
    pub evidence: Vec<(ObligationKey, String)>,
    pub relations: BTreeSet<String>,
}

/// Readbacks for one final comparison under the admitted rules. The caller
/// must collect them through the current scoped observation routes.
#[derive(Clone, Debug)]
pub struct SettlementRequest<'a> {
    pub run: Digest,
    pub contract: &'a Contract,
    pub cut: Cut,
    pub readings: &'a [Reading],
    pub facts: &'a BTreeSet<Digest>,
    pub now: Time,
}

impl<S: ConditionalStore> History<S> {
    /// Compare the complete configuration cut and commit the exact accepted
    /// report under the current desired head. This releases the successful
    /// run's execution exclusions in the same transaction.
    ///
    /// # Errors
    /// The head, checkpoint, rules or required evidence changed, or work still
    /// has unresolved effects or dependencies.
    pub fn settle(
        &mut self,
        version: u64,
        transition: Digest,
        request: &SettlementRequest<'_>,
    ) -> Result<Committed, HistoryError> {
        let contract = request.contract.digest();
        let material = (
            request.run,
            contract,
            &request.cut,
            request.readings,
            request.facts,
        );
        self.commit(
            version,
            transition,
            "estate.settle",
            &material,
            |image, _| {
                let run = image.current(&request.run)?;
                let head = image
                    .heads
                    .get(&run.deployment)
                    .ok_or(HistoryError::Image)?;
                if run.graph != Some(request.cut.graph)
                    || run.contract != Some(contract)
                    || run.settlement.is_some()
                    || head.desired != request.cut.accepted
                {
                    return Err(HistoryError::Ineligible);
                }
                if !image.shared.protected(
                    request.run,
                    &run.shared_projections,
                    request.now.0,
                    true,
                ) {
                    return Err(HistoryError::Ineligible);
                }
                check_work(image, &run.operations, request)?;
                let comparison =
                    request
                        .contract
                        .compare(request.cut.clone(), request.now, request.readings);
                if !comparison.all_matched() {
                    return Err(HistoryError::Ineligible);
                }
                let evidence = comparison
                    .obligations()
                    .iter()
                    .map(|(key, assessment)| {
                        let evidence = assessment.evidence.clone().ok_or(HistoryError::Image)?;
                        Ok((key.clone(), evidence))
                    })
                    .collect::<Result<Vec<_>, HistoryError>>()?;
                let relations = comparison
                    .relations()
                    .keys()
                    .cloned()
                    .collect::<BTreeSet<_>>();
                let report = fingerprint(
                    "estate.accepted-report",
                    &(head, contract, &request.cut, &evidence, &relations),
                )?;
                let settlement = Settlement {
                    accepted: head.version,
                    desired: head.desired,
                    contract,
                    cut: request.cut.clone(),
                    report,
                    evidence,
                    relations,
                };
                image
                    .runs
                    .get_mut(&request.run)
                    .ok_or(HistoryError::UnknownRun)?
                    .settlement = Some(settlement);
                image.claims.retain(|_, owner| *owner != request.run);
                Ok(ReceiptKind::Updated(report))
            },
        )
    }

    /// Release a superseded run's execution exclusions after its original
    /// attempts are accounted for. Identity, allocations, uses and other
    /// retained rights stay with the original deployment records.
    ///
    /// # Errors
    /// The run is current or still has an unresolved or contradictory effect.
    pub fn settle_superseded(
        &mut self,
        version: u64,
        transition: Digest,
        identity: Digest,
    ) -> Result<Committed, HistoryError> {
        self.commit(
            version,
            transition,
            "estate.settle-superseded",
            &identity,
            |image, _| {
                let run = image.runs.get(&identity).ok_or(HistoryError::UnknownRun)?;
                if image
                    .heads
                    .get(&run.deployment)
                    .is_none_or(|head| head.run == identity)
                {
                    return Err(HistoryError::Ineligible);
                }
                for operation in &run.operations {
                    let record = image.work.get(operation).ok_or(HistoryError::Image)?;
                    if matches!(
                        record.progress,
                        Progress::Outstanding { .. } | Progress::Quarantined { .. }
                    ) {
                        return Err(HistoryError::Ineligible);
                    }
                }
                image.claims.retain(|_, owner| *owner != identity);
                Ok(ReceiptKind::Updated(identity))
            },
        )
    }
}

fn check_work(
    image: &Image,
    operations: &BTreeSet<Digest>,
    request: &SettlementRequest<'_>,
) -> Result<(), HistoryError> {
    let records = operations
        .iter()
        .map(|operation| {
            let record = image.work.get(operation).ok_or(HistoryError::Image)?;
            let Progress::Succeeded { outputs, .. } = &record.progress else {
                return Err(HistoryError::Ineligible);
            };
            if record.run != request.run
                || record
                    .verified_at
                    .is_none_or(|time| time > request.cut.opened.0)
                || record
                    .work
                    .required_outputs
                    .iter()
                    .any(|field| !outputs.contains_key(field))
            {
                return Err(HistoryError::Ineligible);
            }
            Ok((*operation, record.clone()))
        })
        .collect::<Result<BTreeMap<_, _>, HistoryError>>()?;
    if records.is_empty()
        || decision::unpaired_stage(&records).is_some()
        || records
            .values()
            .any(|record| decision::dependencies(&record.work, &records, request.facts).is_err())
    {
        return Err(HistoryError::Ineligible);
    }
    Ok(())
}
