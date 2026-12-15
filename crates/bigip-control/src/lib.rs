// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Read, plan and change BIG-IP configuration.
//!
//! This is the one package to import. Each module comes from a smaller package
//! that can also be used alone:
//!
//! | Modules | Package |
//! |---|---|
//! | [`object`], [`ltm`], [`order`], [`lifecycle`], [`observe`] | `bigip-model` |
//! | `api`, `appliance`, [`archive`], `load`, [`managed`], `objects`, [`routes`], `ssh`, `transport` | `bigip-device` |
//! | [`profile`] | `bigip-profiler` |
//! | [`application`], [`estate`] | `bigip-orchestrator` |
//! | `journal` | `bigip-journal` |
//!
//! A browser build has the modules that are links in this table. The `ssh`
//! module needs the feature of the same name, and `journal` needs Unix.

#[cfg(not(target_family = "wasm"))]
pub use bigip_device::http;
#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
#[doc(inline)]
pub use bigip_device::ssh;
#[cfg(not(target_family = "wasm"))]
#[doc(inline)]
pub use bigip_device::{api, appliance, load, objects, transport};
#[doc(inline)]
pub use bigip_device::{archive, managed, routes};
#[cfg(unix)]
#[doc(inline)]
pub use bigip_journal as journal;
#[doc(inline)]
pub use bigip_model::{lifecycle, ltm, object, observe, order};
#[doc(inline)]
pub use bigip_orchestrator::{application, estate};
#[doc(inline)]
pub use bigip_profiler as profile;
