// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Drivers that read BIG-IP over REST, SSH and tmsh, or from an archive.
//!
//! Browser builds contain only the parts that use no network: [`archive`], the
//! archive functions of [`tls`], the plans in [`declared`], the monitor policy
//! and value types in [`managed`], and the route encoding in [`routes`].

#[cfg(not(target_family = "wasm"))]
pub mod api;
#[cfg(not(target_family = "wasm"))]
pub mod appliance;
pub mod archive;
#[cfg(not(target_family = "wasm"))]
pub mod backup;
pub mod declared;
#[cfg(not(target_family = "wasm"))]
pub mod load;
pub mod managed;
#[cfg(not(target_family = "wasm"))]
pub mod objects;
pub mod routes;
#[cfg(not(target_family = "wasm"))]
pub mod secrets;
#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
pub mod ssh;
pub mod tls;
#[cfg(not(target_family = "wasm"))]
pub mod transport;

#[cfg(not(target_family = "wasm"))]
mod response;

#[cfg(not(target_family = "wasm"))]
pub use ureq::http;
