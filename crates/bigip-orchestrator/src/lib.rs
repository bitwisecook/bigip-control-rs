// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Plan and coordinate application changes across BIG-IP devices.
//!
//! - [`estate`] orders the changes and runs them with a way back.
//! - [`application`] plans blue/green and canary releases on top of it.
//!
//! This package reads devices only through
//! [`ObservationSource`](bigip_model::observe::ObservationSource), so a planner
//! needs no network code.

pub mod application;
pub mod estate;
