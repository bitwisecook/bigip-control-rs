// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Workload documents independent of how they are deployed.

#[cfg(feature = "document-types")]
pub mod as3;
pub mod association;
pub mod declared;
pub mod document;
#[cfg(feature = "document-types")]
pub mod fast;
pub mod iapps;
pub mod iapps_lx;
pub mod native;
pub mod onboarding;
