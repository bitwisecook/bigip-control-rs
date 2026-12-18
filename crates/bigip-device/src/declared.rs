// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Applications of the BIG-IP 21.1 Declarative API.
//!
//! The declarations and the requests are in `bigip-driver-declared`, and the
//! plan and the comparison in the codec of the adaptor. This module keeps the
//! names of both, and the typed writes of the appliance until a transaction
//! replaces them. See `Appliance::apply_declared` for the rules of a write.

#[cfg(not(target_family = "wasm"))]
mod rehearsal;
#[cfg(not(target_family = "wasm"))]
mod session;

pub use bigip_adaptor::declared::{
    Action, Change, Comparison, Doubt, ObservedApplication, ObservedResource, Plan, PlanError,
    ResourceAction, Unconfirmed,
};
pub use bigip_driver_declared::{ApplicationPath, Declaration, DeclarationError, Member, Resource};
#[cfg(not(target_family = "wasm"))]
pub use rehearsal::{Fault, Rehearsal};
#[cfg(not(target_family = "wasm"))]
pub use session::{ApplicationRead, Applications, Applied, ApplyError, Blocker, Check};
