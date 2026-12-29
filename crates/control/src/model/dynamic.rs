// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The links by the catalogue name of a field, for the bindings of the other
//! languages, which find the field out when they run.

use bigip_adaptor::{codec::rest::is_subcollection, field::NOT_PROVIDED, variable};
use bigip_call::{Class, Error, Problem};
use bigip_object::{
    FieldState, Kind, LinkError, Object, ObjectRef, Observation, Presence, Reason, Value,
    ValueRange, VariableValue, View,
};

use super::link::{self, Any, Links, User, broken, name_of};
use super::runtime::{self, Fields, NOT_RECOGNISED, not_loaded, refused};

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

/// The parts of a kind, which a field has. An empty list is a proof that the
/// object has none.
///
/// # Errors
/// The source did not give every part.
pub fn parts<'v>(object: Object<'v>, field: &str, kind: &str) -> Result<Vec<Object<'v>>, Error> {
    if is_block(object.kind(), field) {
        return blocks(object, field);
    }
    let kind = Kind::new(kind);
    let parts: Vec<_> = object.parts().filter(|p| *p.kind() == kind).collect();
    let state = object.observation().and_then(|o| o.fields.get(field));
    // The catalogue does not declare each list of parts. A source can give the
    // parts of such a list and no field for them.
    let declared = bigip_adaptor::schema()
        .get(object.kind())
        .is_some_and(|known| known.get(field).is_some());
    if parts.is_empty() || declared {
        Fields(object).known(field)?;
    }
    if parts.is_empty() && matches!(state, Some(FieldState::Unset)) && omits(object, &kind) {
        let text = format!("{object} {field}: the reply of rest does not have the list");
        return Err(Problem::new(Class::Unsupported, NOT_PROVIDED, text).into());
    }
    Ok(parts)
}

/// The nested blocks of a field, in the order of the source. A field with one
/// block gives at most one, and a field that is not set gives none.
///
/// # Errors
/// The source does not give the field, or the load did not read it.
pub fn blocks<'v>(object: Object<'v>, field: &str) -> Result<Vec<Object<'v>>, Error> {
    let known = |found: &Observation| found.blocks.contains_key(field);
    if object.observation().is_some_and(known) {
        return Ok(object.blocks(field).collect());
    }
    if let FieldState::Opaque(_) = state(object, field) {
        let text = format!("{object} {field}: the value is not a block of the catalogue");
        return Err(Problem::new(Class::Invalid, NOT_RECOGNISED, text).into());
    }
    Fields(object).known(field)?;
    Ok(vec![])
}

/// Whether a field of a kind holds nested blocks.
fn is_block(kind: &Kind, field: &str) -> bool {
    let known = bigip_adaptor::schema().get(kind);
    known
        .and_then(|known| known.get(field))
        .is_some_and(|field| field.form.block().is_some())
}

/// Whether a reply without the list of the parts is not a proof that there is none.
fn omits(object: Object<'_>, part: &Kind) -> bool {
    let rest = |found: &Observation| &*found.provenance.source == "rest";
    object.observation().is_some_and(rest) && is_subcollection(part)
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
/// The problem of the source, `bigip.view.not-loaded`, or `bigip.view.part` for a
/// kind of parts, whose names are not unique in a view.
pub fn check_kind(view: &View, kind: &str) -> Result<(), Error> {
    runtime::check_kind(view, kind)
}

/// Each object of a kind, after [`check_kind`].
///
/// # Errors
/// The errors of [`check_kind`].
pub fn objects<'v>(view: &'v View, kind: &str) -> Result<Vec<Object<'v>>, Error> {
    check_kind(view, kind)?;
    let wanted = Kind::new(kind);
    Ok(view.objects().filter(|o| *o.kind() == wanted).collect())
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

/// The object with a full path and one of some kinds, such as the target of a
/// link in a document. `ltm/monitor/*` is each kind of monitor, and an empty
/// list is each kind.
///
/// # Errors
/// `bigip.view.not-loaded` if the load did not read a kind that the object can
/// have, or `bigip.view.not-found` if the source does not have the object.
pub fn named<'v>(view: &'v View, kinds: &[&str], path: &str) -> Result<Object<'v>, Error> {
    let is_wanted = |kind: &str| {
        let mut own = kinds.iter();
        kinds.is_empty()
            || own.any(|one| match one.strip_suffix('*') {
                Some(family) => kind.starts_with(family),
                None => kind == *one,
            })
    };
    let mut objects = view.objects();
    let found =
        objects.find(|object| object.name() == Some(path) && is_wanted(&object.kind().path()));
    if let Some(object) = found {
        return Ok(object);
    }
    let (open, single): (Vec<&str>, Vec<&str>) = kinds.iter().partition(|one| one.ends_with('*'));
    for kind in &single {
        find(view, &ObjectRef::new(*kind, path))?;
    }
    let one = kinds.first().copied().unwrap_or("object");
    if single.is_empty() || !open.is_empty() {
        return Err(not_loaded(one, path, "the load did not read it"));
    }
    let text = format!("{} {path}: the source does not have it", kinds.join(" or "));
    Err(Problem::new(Class::NotFound, "bigip.view.not-found", text).into())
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

/// The value of a database variable in its own type.
///
/// # Errors
/// The source does not give the value or its range, or the value is a secret.
pub fn typed_value(variable: Object<'_>) -> Result<VariableValue, Error> {
    Ok(variable::value(read(variable)?)?)
}

/// The default of a database variable in its own type.
///
/// # Errors
/// As for [`typed_value`].
pub fn typed_default(variable: Object<'_>) -> Result<VariableValue, Error> {
    Ok(variable::default_value(read(variable)?)?)
}

/// The values that the device permits for a database variable, also for a secret.
///
/// # Errors
/// The source does not give the range.
pub fn permits(variable: Object<'_>) -> Result<ValueRange, Error> {
    Ok(variable::range(read(variable)?)?)
}

pub(super) fn read(object: Object<'_>) -> Result<&Observation, Error> {
    object.observation().ok_or_else(|| {
        let text = format!("{object}: the load did not read it");
        Problem::new(Class::Invalid, "bigip.view.not-loaded", text).into()
    })
}
