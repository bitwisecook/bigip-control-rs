// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! What BIG-IP fields mean, and the order in which to change them.
//!
//! Objects, views and drafts come from [`bigip_object`]. This package adds the
//! rules that need knowledge of BIG-IP and are the same for every driver:
//!
//! - [`ltm`] says which fields are links, and to which kinds.
//! - [`rest`] reads REST replies into the records that a view is built from.
//! - [`order`] turns a draft into steps that are each valid when they run.

#![deny(missing_docs)]
#![forbid(unsafe_code)]

pub mod ltm;
pub mod order;
pub mod rest;

pub use bigip_object as object;
