// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The links by the catalogue name of a field, for the bindings of the other
//! languages, which find the field out when they run.

use bigip_call::{Class, Error, Problem};
use bigip_object::{
    FieldState, Kind, LinkError, Object, ObjectRef, Observation, Presence, Reason, Value, View,
};

use super::link::{self, Any, Links, User, broken, name_of};
use super::runtime::{self, Fields, not_loaded, refused};

/// One link of a field.
#[derive(Clone, Debug)]
pub struct Followed<'v> {
    /// The full path of the target.
    pub name: Option<Box<str>>,
    /// The target, or why the link leads to no object.
    pub target: Result<Object<'v>, Error>,
    /// The reason of a link that leads to no object.
    pub reason: Option<Reason>,
}

impl<'v> Followed<'v> {
    fn new(view: &View, state: Result<Object<'v>, LinkError>) -> Self {
        Self {
            name: name_of(&state),
            reason: state.as_ref().err().map(|error| error.reason),
            target: state.map_err(|error| broken(view, &error)),
        }
    }
}

/// The name of a reason, the same in every binding.
#[must_use]
pub const fn reason_name(reason: Reason) -> &'static str {
    match reason {
        Reason::NotConfigured => "not-configured",
        Reason::NotFound => "not-found",
        Reason::NotLoaded => "not-loaded",
    }
}

/// The value of a field, or `None` for a field that is not set.
///
/// # Errors
/// The source does not give the field, or the load did not read it.
pub fn value<'v>(object: Object<'v>, field: &str) -> Result<Option<&'v Value>, Error> {
    Fields(object).known(field)
}

/// The state of a field. A field of an object that was not read is unread.
#[must_use]
pub fn state(object: Object<'_>, field: &str) -> FieldState {
    Fields(object).state(field)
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
    let states = states.into_iter();
    Ok(states
        .map(|state| Followed::new(object.view(), state))
        .collect())
}

/// The link of a field that names one object. A field that is not set gives a
/// link with the reason [`Reason::NotConfigured`].
///
/// # Errors
/// The source does not give the field, or the load did not read it.
pub fn link<'v>(object: Object<'v>, field: &'v str) -> Result<Followed<'v>, Error> {
    if let Some(link) = follow(object, field, None, None)?.into_iter().next() {
        return Ok(link);
    }
    let error = LinkError {
        object: object.reference().clone(),
        field: field.into(),
        target: None,
        kinds: vec![],
        reason: Reason::NotConfigured,
    };
    Ok(Followed::new(object.view(), Err(error)))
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

/// Each object of a kind, after [`check_kind`].
///
/// # Errors
/// The errors of [`check_kind`], and `bigip.view.part` for a kind of parts, whose
/// names are not unique in a view.
pub fn objects<'v>(view: &'v View, kind: &str) -> Result<Vec<Object<'v>>, Error> {
    check_kind(view, kind)?;
    let wanted = Kind::new(kind);
    let found: Vec<_> = view.objects().filter(|o| *o.kind() == wanted).collect();
    if found.iter().any(|object| object.parent().is_some()) {
        let text = format!("{kind} is a part: read it from its object");
        return Err(Problem::new(Class::Invalid, "bigip.view.part", text).into());
    }
    Ok(found)
}

/// The object of a key, or `None` if the source does not have it.
///
/// # Errors
/// The problem of the source, if it refused the kind, or `bigip.view.not-loaded`
/// if the load did not read the object.
pub fn find<'v>(view: &'v View, key: &ObjectRef) -> Result<Option<Object<'v>>, Error> {
    if let Some(object) = view.get(key) {
        return Ok(Some(object));
    }
    let known = view.observation(key).map(|found| &found.presence);
    if matches!(known, Some(Presence::Absent)) || view.is_complete(&key.kind) {
        return Ok(None);
    }
    if let Some(refusal) = view.refusal(&key.kind) {
        return Err(refused(&key.kind, refusal).into());
    }
    let name = key.name.as_deref().unwrap_or_default();
    Err(not_loaded(
        &key.kind.path(),
        name,
        "the load did not read it",
    ))
}

/// Whether a key belongs to a certificate.
///
/// # Errors
/// The source does not give one of the two public keys, or the key has a
/// passphrase.
pub fn is_pair(certificate: Object<'_>, key: Object<'_>) -> Result<bool, Error> {
    let certificate = read(certificate)?;
    Ok(bigip_adaptor::tls::is_pair(certificate, read(key)?)?)
}

fn read(object: Object<'_>) -> Result<&Observation, Error> {
    object.observation().ok_or_else(|| {
        let text = format!("{object}: the load did not read it");
        Problem::new(Class::Invalid, "bigip.view.not-loaded", text).into()
    })
}
