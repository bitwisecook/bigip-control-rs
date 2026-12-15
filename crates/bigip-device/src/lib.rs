// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Drivers that read BIG-IP over REST, SSH and tmsh, or from an archive.
//!
//! Browser builds keep the parts that need no network: [`archive`], the monitor
//! policy and value types in [`managed`], and route encoding in [`routes`].

#[cfg(not(target_family = "wasm"))]
pub mod api;
#[cfg(not(target_family = "wasm"))]
pub mod appliance;
pub mod archive;
#[cfg(not(target_family = "wasm"))]
pub mod load;
pub mod managed;
#[cfg(not(target_family = "wasm"))]
pub mod objects;
pub mod routes;
#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
pub mod ssh;
#[cfg(not(target_family = "wasm"))]
pub mod transport;

#[cfg(not(target_family = "wasm"))]
mod response;

#[cfg(not(target_family = "wasm"))]
pub use ureq::http;
