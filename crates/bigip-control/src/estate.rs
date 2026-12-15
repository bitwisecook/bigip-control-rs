// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Plans and coordinates application changes across BIG-IP authorities.

mod allocation;
mod coordinator;
pub mod fixture;
#[cfg(unix)]
mod journal;
mod plan;
mod preview;
mod retirement;
mod router;

pub use allocation::{Allocation, WeightedTarget};
/// Compatibility name for the estate virtual transaction.
pub use coordinator::VirtualTransaction as Coordinator;
pub use coordinator::{Backend, Error, Journal, JournalStore, Mode, StepState, VirtualTransaction};
pub use plan::{
    Authority, AuthorityKind, Manifest, Object, Plan, PlanError, PlanStep, PreviewAction,
    PreviewStep, ReadSource, Site,
};
pub use preview::{AuthorityReader, ReadDiagnostic, ReaderPreview};
pub use retirement::{
    Retirement, RetirementCandidate, RetirementInventory, RetirementObject, SweepResult,
};

pub use router::Router;

#[cfg(unix)]
pub use journal::{DurableJournal, JournalError};
