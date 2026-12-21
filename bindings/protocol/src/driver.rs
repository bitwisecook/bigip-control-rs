// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Messages of the driver layer: the Declarative API, REST routes and tmsh.

pub mod declared;
#[cfg(not(target_family = "wasm"))]
pub(crate) mod pinned_rest;
pub mod rest;
#[cfg(not(target_family = "wasm"))]
pub mod tmsh;
