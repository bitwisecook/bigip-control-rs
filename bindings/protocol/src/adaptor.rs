// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The adaptor layer: the operations on one device, and the two ways to
//! connect them to it.

#[cfg(not(target_family = "wasm"))]
pub(crate) mod native;
#[cfg(not(target_family = "wasm"))]
pub(crate) mod source;

#[cfg(not(target_family = "wasm"))]
mod observation;
#[cfg(not(target_family = "wasm"))]
#[doc(hidden)]
pub mod session;

#[cfg(not(target_family = "wasm"))]
#[doc(hidden)]
pub mod settings;
