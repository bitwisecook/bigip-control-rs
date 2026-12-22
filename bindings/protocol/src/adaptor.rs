// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The adaptor layer: the operations on one device, and the two ways to
//! connect them to it.

#[cfg(not(target_family = "wasm"))]
pub(crate) mod native;
#[cfg(not(target_family = "wasm"))]
#[doc(hidden)]
pub use native::preview_estate;
#[cfg(not(target_family = "wasm"))]
pub(crate) mod source;

#[cfg(not(target_family = "wasm"))]
mod observation;
#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
#[doc(hidden)]
pub mod raw;
#[cfg(not(target_family = "wasm"))]
#[doc(hidden)]
pub mod session;

#[cfg(not(target_family = "wasm"))]
#[doc(hidden)]
pub mod settings;
