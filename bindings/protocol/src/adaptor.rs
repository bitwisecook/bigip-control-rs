// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The adaptor layer: the raw operations on one device, and the
//! preview of an estate.

#[cfg(not(target_family = "wasm"))]
pub(crate) mod native;
#[cfg(not(target_family = "wasm"))]
#[doc(hidden)]
pub use native::preview_estate;
#[cfg(not(target_family = "wasm"))]
pub(crate) mod operations;
#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
#[doc(hidden)]
pub mod raw;
#[cfg(not(target_family = "wasm"))]
#[doc(hidden)]
pub mod session;

#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
pub(crate) mod tcp;
