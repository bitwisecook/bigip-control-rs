// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The meaning of BIG-IP fields, and the order in which to change them.
//!
//! Objects, views and drafts come from [`bigip_object`]. This package adds the
//! rules for BIG-IP that are the same for every driver:
//!
//! - [`ltm`] gives the fields that are links, and the kinds that they link to.
//! - [`rest`] reads REST replies into the records that make a view.
//! - [`order`] makes a list of steps from a draft. Each step is valid when it
//!   runs.
//! - [`lifecycle`] compares one change with the observation before it.
//! - [`observe`] lets a planner read objects through any driver.
//! - [`secret`] lets a plan name a secret without its value.
//! - [`Report`] gives the text of an error and its causes.

#![deny(missing_docs)]
#![forbid(unsafe_code)]

pub mod lifecycle;
pub mod ltm;
pub mod observe;
pub mod order;
mod report;
/// Secret references, which now live in `bigip-call`.
pub use bigip_call::secret;

pub use report::Report;

#[doc(inline)]
pub use bigip_object as object;
