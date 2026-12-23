// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Who last wrote an instance of a workload engine, from the journal. The
//! device names no writer, so only a run that acknowledged the generation that
//! the device shows is proof.

use bigip_adaptor::port::{Unit, json_key};
use bigip_call::{Problem, secret::SecretToken};
use bigip_object::ObjectRef;
use bigip_planner::Change;

use crate::{RunRecord, RunState, Store};

/// The last writer of a classic iApp service or an iApps LX block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LastWriter {
    /// A run of this journal acknowledged the generation of the instance.
    Run {
        /// The run.
        run: String,
        /// Its owner.
        owner: Option<String>,
        /// The input values that it sent, or that an earlier run sent when no
        /// generation is missing between them. None when that is not known.
        inputs: Option<SecretToken>,
    },
    /// The generation is later than that of the last run, so no run of this
    /// journal made it. The writer is not known: another client, or the engine.
    /// A restart of `restnoded`, `restjavad` or `mcpd` keeps the generations
    /// (LAB-78, on 21.1). No test has restarted the whole device.
    Outside {
        /// The last run of this journal that changed the instance.
        after: String,
    },
    /// The journal does not show who wrote the instance.
    Unknown(Unproven),
}

/// Why the last writer is not known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unproven {
    /// The device gave no generation.
    NoGeneration,
    /// No run of this journal committed a change of the instance.
    NoRun,
    /// This run can still have an effect on the instance.
    Unfinished(String),
    /// This run sent a change after the last committed one, and did not commit.
    /// A processor that failed has changed the instance.
    NotCommitted(String),
    /// The generation is earlier than that of this run, as after a restore.
    Earlier(String),
}

/// A committed change of the instance.
struct Written<'a> {
    record: &'a RunRecord,
    revision: Option<u64>,
    unit: Unit,
}

/// The last writer of an instance that shows this generation. Reads the store
/// only.
///
/// # Errors
/// The problem of the store, or a run that it cannot read.
pub fn last_writer(
    store: &dyn Store,
    authority: &str,
    key: &ObjectRef,
    generation: Option<u64>,
) -> Result<LastWriter, Problem> {
    let runs = store.all()?;
    let runs = runs.iter().filter(|run| run.authority == authority);
    let mut written = Vec::new();
    let mut failed = Vec::new();
    for record in runs {
        let edits = || {
            record
                .edits
                .iter()
                .filter_map(|edit| json_key(&edit["key"]))
        };
        if !record.state.is_final() && edits().any(|edited| edited == *key) {
            return Ok(LastWriter::Unknown(Unproven::Unfinished(record.id.clone())));
        }
        if record.state != RunState::Committed && edits().any(|edited| edited == *key) {
            let sent = record.attempts.iter().rfind(|one| one.receipt.is_some());
            if let Some(attempt) = sent {
                failed.push((Unit::from_json(&attempt.unit)?.baseline, &record.id));
            }
        }
        let Some(audit) = record
            .audit
            .as_ref()
            .filter(|_| record.state == RunState::Committed)
        else {
            continue;
        };
        if json_key(&audit["key"]).as_ref() != Some(key) {
            continue;
        }
        if let Some(attempt) = record.attempts.last() {
            written.push(Written {
                record,
                revision: audit["revision"].as_u64(),
                unit: Unit::from_json(&attempt.unit)?,
            });
        }
    }
    let Some(generation) = generation else {
        return Ok(LastWriter::Unknown(Unproven::NoGeneration));
    };
    if let Some(run) = written.iter().find(|one| one.revision == Some(generation)) {
        return Ok(LastWriter::Run {
            run: run.record.id.clone(),
            owner: run.record.owner.clone(),
            inputs: inputs(&written, run),
        });
    }
    let last = written.iter().max_by_key(|one| {
        let removed = one.revision.is_none();
        (one.record.committed_at, removed, one.revision)
    });
    let since = last.and_then(|last| last.revision);
    if let Some((_, run)) = failed.iter().rfind(|(baseline, _)| *baseline >= since) {
        return Ok(LastWriter::Unknown(Unproven::NotCommitted((*run).clone())));
    }
    Ok(match last {
        None => LastWriter::Unknown(Unproven::NoRun),
        Some(last) if last.revision > Some(generation) => {
            LastWriter::Unknown(Unproven::Earlier(last.record.id.clone()))
        }
        Some(last) => LastWriter::Outside {
            after: last.record.id.clone(),
        },
    })
}

/// The inputs of the last run that sent some, when each later run started at
/// the generation that the one before it left.
fn inputs(written: &[Written<'_>], last: &Written<'_>) -> Option<SecretToken> {
    let mut run = last;
    loop {
        let sent = run.unit.operations.iter().find_map(|op| match &op.change {
            Change::Secret(token) => Some(token.clone()),
            _ => None,
        });
        if sent.is_some() {
            return sent;
        }
        let before = run.unit.baseline.filter(|&at| Some(at) < run.revision)?;
        run = written.iter().find(|one| one.revision == Some(before))?;
    }
}
