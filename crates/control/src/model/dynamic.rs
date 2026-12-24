// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The links by the catalogue name of a field, for the bindings of the other
//! languages, which find the field out when they run.

use bigip_call::Error;
use bigip_object::{Object, View};

use super::link::{self, Any, Links, User, broken, name_of};
use super::runtime::{self, Fields};

/// One link of a field.
#[derive(Clone, Debug)]
pub struct Followed<'v> {
    /// The full path of the target.
    pub name: Option<Box<str>>,
    /// The target, or why the link leads to no object.
    pub target: Result<Object<'v>, Error>,
}

/// The links of a field. `through` is the link field of each part, if the
/// links are parts with settings. With a kind, it gives the links of
/// [`Links::of`].
///
/// # Errors
/// The source does not give the field, or the load did not read it.
pub fn follow<'v>(
    object: Object<'v>,
    field: &'v str,
    through: Option<&'v str>,
    kind: Option<&str>,
) -> Result<Vec<Followed<'v>>, Error> {
    if through.is_none() {
        Fields(object).known(field)?;
    }
    let links = Links::<Any<'_>>::new(object, field, through);
    let states = kind.map_or_else(|| links.states(), |kind| links.states_of(kind));
    let followed = states.into_iter().map(|state| Followed {
        name: name_of(&state),
        target: state.map_err(|error| broken(object.view(), &error)),
    });
    Ok(followed.collect())
}

/// Each object of the view that links to an object.
#[must_use]
pub fn users(object: Object<'_>) -> Vec<User<'_>> {
    link::users(object)
}

/// Refuses a kind if a list of its objects in the view would mislead: the
/// source refused the kind, or the list is empty and the load did not read it.
///
/// # Errors
/// The problem of the source, or `bigip.view.not-loaded`.
pub fn check_kind(view: &View, kind: &str) -> Result<(), Error> {
    runtime::check_kind(view, kind)
}
