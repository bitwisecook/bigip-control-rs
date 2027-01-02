// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Defines an estate, and plans and coordinates application changes on it.
//!
//! - An [`Estate`] says which devices there are and how traffic goes through
//!   them. [`Snapshot::place`] selects the units for an application.
//! - A [`Plan`] puts the changes for the application in order.
//!   [`Plan::for_placement`] compares them with the rules of the estate first.
//! - A [`VirtualTransaction`] makes the changes, and can restore them.

pub(crate) mod allocation;
pub mod consistency;
mod coordinator;
pub mod decision;
#[cfg(unix)]
mod durable;
pub mod egress;
pub mod engine;
mod fence;
pub mod fixture;
pub mod frontend;
pub mod graph;
pub mod history;
pub mod impact;
pub mod onboarding;
mod placed;
mod plan;
mod preview;
pub mod private_path;
pub mod publication;
pub mod recovery;
mod retirement;
mod router;
pub mod session;
pub mod topology;

pub use bigip_adaptor::projection::ObservationSource;
#[doc(inline)]
pub use bigip_estate::{
    Action, Advertise, Amounts, Answer, Architecture, Authority, AuthorityKind, Call, Carries,
    Change, Configures, Correction, Custom, Demand, Device, DnsAnswer, DnsZone, Edge, Endpoint,
    Error, Estate, Field, Flow, Folder, Functions, Group, Hop, Interface, Item, Labels, Limit,
    Link, LinkBy, Listener, Lookup, Management, Member, Nat, Network, Over, Part, Placement,
    Prefix, Question, Role, RoleBy, Route, Rule, Site, Snapshot, Snat, Space, Step, SyncMode, Tls,
    Unit, Use, Violation, Zone,
};
pub use bigip_estate::{
    composition, contracts, definitions, endpoints, inventory, placement::qualification, vendor,
};

pub use allocation::{Allocation, WeightedTarget};
#[cfg(unix)]
pub use bigip_journal::JournalError;
pub use bigip_planner::lifecycle;
pub use coordinator::{
    Backend, BackendError, DeployError, Journal, JournalStore, Mode, Pending, StepState,
    VirtualTransaction,
};
#[cfg(unix)]
pub use durable::DurableJournal;
pub use fence::{CooperativeFence, FenceError};
pub use placed::PlacementError;
pub use plan::{
    BlockReason, Manifest, Object, Plan, PlanError, PlanStep, PreviewAction, PreviewStep,
    ServingPath,
};
pub use preview::{ReadDiagnostic, ReaderPreview};
pub use retirement::{RetirementCandidate, RetirementInventory, RetirementObject, SweepResult};
pub use router::{AlreadyBound, Router};
