// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The value of a field, or the reason that there is none.
//!
//! A field that is not set gives `None`. A field that the source cannot give is
//! an error that names the object, the field and the source, so no program takes
//! it for a field that is not set. Every binding gives the same errors.

use bigip_call::{Class, Problem};
use bigip_object::{FieldState, Observation, UnreadReason, Value};

/// The code of a field that the load did not read.
pub const NOT_LOADED: &str = "bigip.view.not-loaded";
/// The code of a field that this source never gives.
pub const NOT_PROVIDED: &str = "bigip.view.not-provided";
/// The code of a field that the source has and could not read, such as the
/// public key of a key that has a passphrase.
pub const NOT_READABLE: &str = "bigip.view.not-readable";
/// The code of a field that the account cannot see.
pub const NOT_VISIBLE: &str = "bigip.view.not-visible";

/// The value of a field. `None` is a field that is not set.
///
/// # Errors
/// [`NOT_PROVIDED`], [`NOT_READABLE`], [`NOT_VISIBLE`] or [`NOT_LOADED`], with
/// the object as the target and the source of the object.
pub fn value<'v>(object: &'v Observation, field: &str) -> Result<Option<&'v Value>, Problem> {
    let source = &object.provenance.source;
    let load = "load it with device.load or device.extend";
    let (class, code, why) = match object.fields.get(field) {
        Some(FieldState::Known { value, .. }) => return Ok(Some(value)),
        Some(FieldState::ExplicitNull | FieldState::Unset) => return Ok(None),
        Some(FieldState::Opaque(_)) => (
            Class::Invalid,
            NOT_LOADED,
            format!("its value is opaque; {load}"),
        ),
        Some(FieldState::Unread(UnreadReason::Unsupported)) => (
            Class::Unsupported,
            NOT_PROVIDED,
            format!("the {source} driver does not give it"),
        ),
        Some(FieldState::Unread(UnreadReason::Failed(reason))) => {
            (Class::Unsupported, NOT_READABLE, reason.to_string())
        }
        Some(FieldState::Unread(UnreadReason::NotVisible)) => (
            Class::Denied,
            NOT_VISIBLE,
            "the account cannot see it".to_owned(),
        ),
        Some(FieldState::Unread(UnreadReason::NotRequested | UnreadReason::Truncated)) | None => (
            Class::Invalid,
            NOT_LOADED,
            format!("the load did not read it; {load}"),
        ),
    };
    let mut problem = Problem::new(class, code, format!("{} {field}: {why}", object.key));
    problem.native.source = Some((&**source).into());
    Err(problem.target(object.key.to_string()))
}
