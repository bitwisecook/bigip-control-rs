// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The reads and the links of an object by the name of a field that the program
//! has when it runs. The bindings for other languages use them, so each has the
//! errors of the Rust types.

use bigip_call::{Class, Error, Problem};
use bigip_object::{FieldState, Kind, LinkError, Object, ObjectRef, Presence, Reason, Shared, UnreadReason, Value, View};

use super::link::{broken, can_be, states, users as users_of};
use super::runtime::{is, not_loaded, refused};

/// One link of a field.
#[derive(Debug)]
pub struct Followed {
    /// The full path of the target, also of one that is not there.
    pub name: Option<Box<str>>,
    /// The target, or the reason and the error of a link without one.
    pub target: Result<Shared, (Reason, Error)>,
}

/// The value of a field, or `None` for a field that is not set.
///
/// # Errors
/// The source or the load does not give the field.
pub fn value<'v>(object: Object<'v>, field: &str) -> Result<Option<&'v Value>, Error> {
    let Some(observation) = object.observation() else {
        let kind = object.kind().path();
        return Err(not_loaded(&kind, field, "the load did not read it"));
    };
    Ok(bigip_adaptor::field::value(observation, field)?)
}

/// The state of a field. A field of an object that was not read is unread.
#[must_use]
pub fn state(object: Object<'_>, field: &str) -> FieldState {
    let unread = FieldState::Unread(UnreadReason::NotRequested);
    object.observation().map_or(unread, |found| found.field(field))
}

/// The links of a field. `through` is the link of each part, if the links are
/// parts with settings. `kind` gives only the targets of one kind, and a link
/// that is broken is then there only if its target can have this kind.
///
/// # Errors
/// The source or the load does not give the field.
pub fn links(
    object: Object<'_>,
    field: &str,
    through: Option<&str>,
    kind: Option<&str>,
) -> Result<Vec<Followed>, Error> {
    if through.is_none() && value(object, field)?.is_none() {
        return Ok(vec![]);
    }
    let view = object.view();
    let wanted = |state: &Result<Object<'_>, LinkError>| {
        kind.is_none_or(|kind| match state {
            Ok(target) => is(target.kind(), kind),
            Err(error) => can_be(view, error, kind),
        })
    };
    let found = states(object, field, through).into_iter().filter(wanted);
    Ok(found
        .map(|state| match state {
            Ok(target) => Followed {
                name: target.name().map(Into::into),
                target: Ok(target.shared()),
            },
            Err(error) => {
                let problem = broken(view, &error);
                Followed {
                    name: error.target,
                    target: Err((error.reason, problem)),
                }
            }
        })
        .collect())
}

/// The link of a field that names one object. A field that is not set gives a
/// link with the reason [`Reason::NotConfigured`].
///
/// # Errors
/// The source or the load does not give the field.
pub fn link(object: Object<'_>, field: &str) -> Result<Followed, Error> {
    if let Some(link) = links(object, field, None, None)?.into_iter().next() {
        return Ok(link);
    }
    let error = LinkError {
        object: object.reference().clone(),
        field: field.into(),
        target: None,
        kinds: vec![],
        reason: Reason::NotConfigured,
    };
    Ok(Followed {
        name: None,
        target: Err((error.reason, broken(object.view(), &error))),
    })
}

/// Each user of an object, with the field of its link.
#[must_use]
pub fn users(object: Object<'_>) -> Vec<(Shared, Box<str>)> {
    let users = users_of(object).into_iter();
    users
        .map(|user| (user.object.0.shared(), user.field.into()))
        .collect()
}

/// Each object of a kind. The list is empty only if the load read the kind and
/// the source has no such object.
///
/// # Errors
/// The problem of the source, if it refused the kind, `bigip.view.not-loaded` if
/// the load did not read the kind, and `bigip.view.part` for a kind of parts,
/// whose names are not unique in a view.
pub fn objects<'v>(view: &'v View, kind: &str) -> Result<Vec<Object<'v>>, Error> {
    let wanted = Kind::new(kind);
    if let Some(refusal) = view.refusal(&wanted) {
        return Err(refused(&wanted, refusal).into());
    }
    let found: Vec<_> = view.objects().filter(|o| *o.kind() == wanted).collect();
    if found.iter().any(|object| object.parent().is_some()) {
        let text = format!("{kind} is a part: read it from its object");
        return Err(Problem::new(Class::Invalid, "bigip.view.part", text).into());
    }
    if found.is_empty() && !view.has_read(&wanted) {
        let why = "the load did not read all of them";
        return Err(not_loaded(kind, "objects", why));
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
    let why = "the load did not read it";
    Err(not_loaded(&key.kind.path(), name, why))
}

/// Whether a key belongs to a certificate.
///
/// # Errors
/// The source does not give one of the two public keys, or the key has a
/// passphrase.
pub fn is_pair<'v>(certificate: Object<'v>, key: Object<'v>) -> Result<bool, Error> {
    let read = |object: Object<'v>| {
        object.observation().ok_or_else(|| {
            let text = format!("{object}: the load did not read it");
            Problem::new(Class::Invalid, "bigip.view.not-loaded", text)
        })
    };
    let (certificate, key) = (read(certificate)?, read(key)?);
    Ok(bigip_adaptor::tls::is_pair(certificate, key)?)
}
