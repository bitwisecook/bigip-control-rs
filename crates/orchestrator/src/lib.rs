// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Plans and coordinates application changes across BIG-IP devices.
//!
//! - [`estate`] puts the changes in order, applies them and can restore them.
//! - [`application`] plans blue/green and canary releases on an estate.
//!
//! This package reads devices only through
//! [`ObservationSource`](bigip_model::observe::ObservationSource), so a planner
//! contains no network code.

pub mod application;
pub mod estate;
