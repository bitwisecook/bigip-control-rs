// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The links between the generated types: an object of any kind, a list of
//! links, and the users of an object. Nothing here reads from a device.

// Without every module of the model, some links have no user.
#![cfg_attr(not(feature = "model"), allow(dead_code))]

use std::borrow::Cow;
use std::fmt;
use std::marker::PhantomData;

use bigip_call::{Class, Error, Problem};
use bigip_object::{Kind, LinkError, Object, ObjectRef, Presence, Reason, Value, Via, View};

use super::Network;
use super::runtime::{ReadKind, is, refused, to_kind};

/// An object of a kind that the program finds out when it runs, such as the
/// target of a link that can have more than one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Any<'v>(pub(crate) Object<'v>);

impl<'v> Any<'v> {
    /// The kind, such as `ltm/profile/tcp`.
    #[must_use]
    pub fn kind(&self) -> Box<str> {
        self.0.kind().path().into()
    }

    /// The full path, such as `/Common/tcp`.
    #[must_use]
    pub fn name(&self) -> Option<&'v str> {
        self.0.name()
    }

    /// The name of the object with its kind, for a call that takes one.
    #[must_use]
    pub fn object_ref(&self) -> &'v ObjectRef {
        self.0.reference()
    }

    /// The object in the graph of the view.
    #[must_use]
    pub fn object(&self) -> Object<'v> {
        self.0
    }

    /// Each object of the view that links to this one.
    #[must_use]
    pub fn used_by(&self) -> Vec<User<'v>> {
        users(self.0)
    }

    /// The object as a type, or `None` if it has another kind.
    #[must_use]
    pub fn get<T: ReadKind<'v>>(&self) -> Option<T> {
        is(self.0.kind(), T::KIND).then(|| T::of(self.0))
    }
}

impl<'v> From<Object<'v>> for Any<'v> {
    fn from(object: Object<'v>) -> Self {
        Self(object)
    }
}

/// What a link can give: a type of one kind, or [`Any`].
pub trait Target<'v>: Sized {
    #[doc(hidden)]
    fn target(object: Object<'v>) -> Result<Self, Error>;
}

impl<'v> Target<'v> for Any<'v> {
    fn target(object: Object<'v>) -> Result<Self, Error> {
        Ok(Self(object))
    }
}

impl<'v, T: ReadKind<'v>> Target<'v> for T {
    fn target(object: Object<'v>) -> Result<Self, Error> {
        to_kind(object)
    }
}

/// A value, or a word that BIG-IP takes in its place, such as `automap`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OrKeyword<'v, T> {
    /// The value.
    Value(T),
    /// The word.
    Keyword(Cow<'v, str>),
}

impl<T> OrKeyword<'_, T> {
    /// The value, or `None` for a word.
    pub fn value(self) -> Option<T> {
        match self {
            Self::Value(value) => Some(value),
            Self::Keyword(_) => None,
        }
    }
}

impl From<i64> for OrKeyword<'_, i64> {
    fn from(value: i64) -> Self {
        Self::Value(value)
    }
}

impl<'v> From<&'v str> for OrKeyword<'v, i64> {
    fn from(word: &'v str) -> Self {
        Self::Keyword(word.into())
    }
}

impl From<Network> for OrKeyword<'_, Network> {
    fn from(value: Network) -> Self {
        Self::Value(value)
    }
}

impl<'v> From<&'v str> for OrKeyword<'v, Network> {
    fn from(word: &'v str) -> Self {
        Self::Keyword(word.into())
    }
}

/// The error of a link that does not lead to an object.
pub(crate) fn broken(view: &View, error: &LinkError) -> Error {
    let owner = &error.object;
    let mut kinds = error.kinds.iter();
    if error.reason == Reason::NotLoaded
        && let Some((kind, refusal)) = kinds.find_map(|k| Some((k, view.refusal(k)?)))
    {
        let mut problem = refused(kind, refusal).target(owner.to_string());
        problem.message = format!("{owner} {}: {}", error.field, problem.message);
        return problem.into();
    }
    let (class, code, why) = match error.reason {
        Reason::NotConfigured => (Class::Invalid, "bigip.view.not-loaded", "it is not set"),
        Reason::NotFound => (
            Class::NotFound,
            "bigip.view.not-found",
            "no object has this name",
        ),
        Reason::NotLoaded => (
            Class::Invalid,
            "bigip.view.not-loaded",
            "the load did not read it; follow the field in the load",
        ),
    };
    let target = error.target.as_deref().unwrap_or("the target");
    let text = format!("{owner} {} links to {target}: {why}", error.field);
    Problem::new(class, code, text)
        .target(owner.to_string())
        .into()
}

/// The links of one field, in the order of the device.
///
/// Each link has its own result, so one object that is not there hides no
/// other. `collect::<Result<Vec<_>, _>>()` gives all of them or the first error.
#[derive(Clone, Copy)]
pub struct Links<'v, T> {
    object: Object<'v>,
    field: &'v str,
    /// The link of each part, if the links are parts with settings.
    through: Option<&'v str>,
    kind: Option<&'static str>,
    target: PhantomData<T>,
}

impl<T> fmt::Debug for Links<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<links of {} {}>", self.object, self.field)
    }
}

impl<'v, T: Target<'v>> Links<'v, T> {
    pub(crate) fn new(object: Object<'v>, field: &'v str, through: Option<&'v str>) -> Self {
        Self {
            object,
            field,
            through,
            kind: None,
            target: PhantomData,
        }
    }

    pub(super) fn with_kind(mut self, kind: &'static str) -> Self {
        self.kind = Some(kind);
        self
    }

    pub(super) fn states(&self) -> Vec<Result<Object<'v>, LinkError>> {
        self.states_filtered(self.kind)
    }

    fn states_filtered(&self, filter: Option<&str>) -> Vec<Result<Object<'v>, LinkError>> {
        let mut states: Vec<_> = if let Some(link) = self.through {
            let kind = Kind::new(&format!("{}/{}", self.object.kind().path(), self.field));
            let parts = self.object.parts().filter(|part| *part.kind() == kind);
            parts.map(|part| part.link(link)).collect()
        } else {
            self.object.link_states(self.field).collect()
        };
        if let Some(kind) = filter {
            let view = self.object.view();
            states.retain(|state| match state {
                Ok(object) => is(object.kind(), kind),
                Err(error) => can_be(view, error, kind),
            });
        }
        states
    }

    /// Each target.
    pub fn iter(&self) -> impl Iterator<Item = Result<T, Error>> + use<'v, T> {
        let view = self.object.view();
        let states = self.states().into_iter();
        states.map(|state| T::target(state.map_err(|error| broken(view, &error))?))
    }

    /// Each target of one kind. A target that the load did not read is an
    /// error here only if it can have this kind.
    pub fn of<K: ReadKind<'v>>(&self) -> impl Iterator<Item = Result<K, Error>> + use<'v, K, T> {
        let view = self.object.view();
        let states = self.states_of(K::KIND).into_iter();
        states.map(|state| state.map(K::of).map_err(|error| broken(view, &error)))
    }

    pub(super) fn states_of(&self, kind: &str) -> Vec<Result<Object<'v>, LinkError>> {
        if self.kind.is_some_and(|selected| selected != kind) {
            return Vec::new();
        }
        self.states_filtered(Some(kind))
    }

    /// The full path of each target, also of one that the load did not read.
    pub fn names(&self) -> impl Iterator<Item = Box<str>> + use<'v, T> {
        self.states()
            .into_iter()
            .filter_map(|state| name_of(&state))
    }

    /// The number of links.
    #[must_use]
    pub fn len(&self) -> usize {
        self.states().len()
    }

    /// True if the field has no links.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The full path that a link gives, also if it leads to no object.
pub(super) fn name_of(state: &Result<Object<'_>, LinkError>) -> Option<Box<str>> {
    match state {
        Ok(object) => object.name().map(Into::into),
        Err(error) => error.target.clone(),
    }
}

/// Whether the target of a broken link can have a kind. It cannot if the load
/// read that kind, or the object of that kind and name, and did not find it.
pub(crate) fn can_be(view: &View, error: &LinkError, kind: &str) -> bool {
    let kind = Kind::new(kind);
    let absent = error.target.as_deref().is_some_and(|name| {
        let found = view.observation(&ObjectRef::new(kind.as_str(), name));
        found.is_some_and(|found| found.presence == Presence::Absent)
    });
    error.kinds.iter().any(|family| kind.is(family)) && !absent && !view.is_complete(&kind)
}

impl<'v, T: Target<'v> + 'v> IntoIterator for Links<'v, T> {
    type Item = Result<T, Error>;
    type IntoIter = Box<dyn Iterator<Item = Self::Item> + 'v>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

/// The rule of a pool or a member that tells which monitors must succeed.
#[derive(Clone, Copy, Debug)]
pub struct MonitorRule<'v> {
    text: &'v Value,
    links: Links<'v, Any<'v>>,
}

impl<'v> MonitorRule<'v> {
    pub(crate) fn new(object: Object<'v>, field: &'static str, text: &'v Value) -> Self {
        let links = Links::new(object, field, None);
        Self { text, links }
    }

    /// Each monitor of the rule.
    #[must_use]
    pub fn monitors(&self) -> Links<'v, Any<'v>> {
        self.links
    }
}

/// The text of the rule, such as `/Common/http and /Common/tcp`.
impl fmt::Display for MonitorRule<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.text.fmt(f)
    }
}

/// An object that uses another one, and the field of its link.
#[derive(Clone, Copy, Debug)]
pub struct User<'v> {
    /// The object. The user of a certificate is an entry of a profile, and
    /// [`User::owner`] gives that profile.
    pub object: Any<'v>,
    /// The field of the link.
    pub field: &'v str,
}

impl<'v> User<'v> {
    /// The object that has the user as a part, or the user itself.
    #[must_use]
    pub fn owner(&self) -> Any<'v> {
        let mut owner = self.object.0;
        while let Some(parent) = owner.parent() {
            owner = parent;
        }
        Any(owner)
    }
}

/// The users of an object. The text of a list can name an object that an entry
/// of the list links to, at any depth, and then only the entry is a user.
pub(crate) fn users(object: Object<'_>) -> Vec<User<'_>> {
    let found: Vec<_> = object.used_by().collect();
    let parents = found.iter().map(|user| user.object.parent());
    let entries: Vec<_> = parents
        .flat_map(|parent| std::iter::successors(parent, |object| object.parent()))
        .collect();
    let users = found
        .iter()
        .filter(|user| user.via != Via::Text || !entries.contains(&user.object));
    users
        .map(|user| User {
            object: Any(user.object),
            field: user.field,
        })
        .collect()
}
