// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The base of the generated types: the conversion of each form, the error of
//! a field that the load did not read, and the edit of one object.
// Without a module of the model, the public base types remain and the rest
// has no user.
#![cfg_attr(
    not(feature = "model-runtime"),
    allow(dead_code, unused_macros, unused_imports)
)]

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::marker::PhantomData;

use bigip_call::{Advice, Class, Error, Problem};
use bigip_object::{Address, Endpoint, FieldState, Kind, ObjectRef, Observation, Value, View};

use crate::blocking::Transaction;

/// What a program can do with the objects of a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Access {
    /// A reviewed kind: read, then change through a transaction.
    Manage,
    /// A kind with captured fields: read only.
    Read,
    /// A kind with no fields: a link can name it.
    Refer,
}

impl Access {
    /// The name in the generated reference: `manage`, `read` or `refer`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manage => "manage",
            Self::Read => "read",
            Self::Refer => "refer",
        }
    }
}

/// The type that reads one kind from an observation.
pub trait ReadKind<'v>: Sized {
    /// The kind, such as `ltm/pool`.
    const KIND: &'static str;
    /// What a program can do with the objects of the kind.
    const ACCESS: Access;

    /// The object of an observation, without a check of its kind.
    #[doc(hidden)]
    fn of(observation: &'v Observation) -> Self;
}

/// The type that edits one kind, or one part of an object, in a transaction.
pub trait EditKind<'t>: Sized {
    /// The kind, such as `ltm/pool`.
    const KIND: &'static str;

    /// The edit at a place in an object.
    #[doc(hidden)]
    fn at(base: EditBase<'t>) -> Self;
}

/// True if a kind, held as `ltm pool`, is the catalogue kind `ltm/pool`.
fn is(kind: &Kind, id: &str) -> bool {
    let held = kind.as_str();
    held.len() == id.len()
        && held
            .bytes()
            .zip(id.bytes())
            .all(|(a, b)| a == b || (a == b' ' && b == b'/'))
}

/// Each object of a kind in a view, by its full path.
#[must_use]
pub fn all<'v, T: ReadKind<'v>>(view: &'v View) -> BTreeMap<&'v str, T> {
    view.observations()
        .iter()
        .filter(|(key, _)| is(&key.kind, T::KIND))
        .filter_map(|(key, observation)| Some((key.name.as_deref()?, T::of(observation))))
        .collect()
}

/// The object of a key in a view, read as its kind.
///
/// # Errors
/// `bigip.view.not-loaded` when the view does not hold the key, and
/// `bigip.view.kind` when the key is of another kind.
pub fn get<'v, T: ReadKind<'v>>(view: &'v View, key: &ObjectRef) -> Result<T, Error> {
    let observation = view.observation(key).ok_or_else(|| {
        not_loaded(
            T::KIND,
            key.name.as_deref().unwrap_or_default(),
            "the view does not hold it",
        )
    })?;
    of_kind(observation)
}

/// The observation read as a kind, after a check of its kind.
pub(crate) fn of_kind<'v, T: ReadKind<'v>>(observation: &'v Observation) -> Result<T, Error> {
    if !is(&observation.key.kind, T::KIND) {
        let kind = observation.key.kind.path();
        return Err(Problem::new(
            Class::Invalid,
            "bigip.view.kind",
            format!("the type of {} cannot read {kind}", T::KIND),
        )
        .into());
    }
    Ok(T::of(observation))
}

fn not_loaded(kind: &str, field: &str, why: &str) -> Error {
    let mut problem = Problem::new(
        Class::Invalid,
        "bigip.view.not-loaded",
        format!("{kind} {field}: {why}; load it with device.load or device.extend"),
    );
    problem.retry = Advice::Refresh;
    problem.into()
}

fn not_recognised(kind: &str, field: &str, value: &Value) -> Error {
    Problem::new(
        Class::Invalid,
        "bigip.view.not-recognised",
        format!("{kind} {field}: {value} does not fit the field"),
    )
    .into()
}

/// The words that mean true.
const TRUE: [&str; 4] = ["true", "yes", "enabled", "enable"];

/// The fields of one observation, read by the generated types.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct Fields<'v>(pub(crate) &'v Observation);

impl<'v> Fields<'v> {
    pub fn observation(self) -> &'v Observation {
        self.0
    }

    fn known(self, field: &str) -> Result<Option<&'v Value>, Error> {
        let kind = || self.0.key.kind.path();
        match self.0.fields.get(field) {
            Some(FieldState::Known { value, .. }) => Ok(Some(value)),
            Some(FieldState::ExplicitNull | FieldState::Unset) => Ok(None),
            Some(FieldState::Opaque(_)) => Err(not_loaded(&kind(), field, "its value is opaque")),
            Some(FieldState::Unread(_)) | None => {
                Err(not_loaded(&kind(), field, "the load did not read it"))
            }
        }
    }

    fn convert<T>(
        self,
        field: &str,
        convert: impl FnOnce(&'v Value) -> Option<T>,
    ) -> Result<Option<T>, Error> {
        match self.known(field)? {
            None => Ok(None),
            Some(value) => convert(value)
                .map(Some)
                .ok_or_else(|| not_recognised(&self.0.key.kind.path(), field, value)),
        }
    }

    pub fn text(self, field: &str) -> Result<Option<Cow<'v, str>>, Error> {
        self.convert(field, |value| {
            Some(match value {
                Value::Text(text) => Cow::Borrowed(&**text),
                other => Cow::Owned(other.to_string()),
            })
        })
    }

    pub fn integer(self, field: &str) -> Result<Option<i64>, Error> {
        self.convert(field, |value| match value {
            Value::Integer(number) => Some(*number),
            Value::Flag(flag) => Some(i64::from(*flag)),
            Value::Text(text) => text.trim().parse().ok(),
            _ => None,
        })
    }

    pub fn flag(self, field: &str) -> Result<Option<bool>, Error> {
        self.convert(field, |value| match value {
            Value::Flag(flag) => Some(*flag),
            Value::Integer(number) => Some(*number != 0),
            Value::Text(text) => Some(TRUE.contains(&text.to_lowercase().as_str())),
            _ => None,
        })
    }

    pub fn address(self, field: &str) -> Result<Option<Address>, Error> {
        self.convert(field, |value| match value {
            Value::Address(address) => Some(*address),
            Value::Text(text) => text.parse().ok(),
            _ => None,
        })
    }

    pub fn endpoint(self, field: &str) -> Result<Option<Endpoint>, Error> {
        self.convert(field, |value| match value {
            Value::Endpoint(endpoint) => Some(*endpoint),
            Value::Text(text) => text.parse().ok(),
            _ => None,
        })
    }

    pub fn names(self, field: &str) -> Result<Option<Vec<Cow<'v, str>>>, Error> {
        self.convert(field, |value| {
            Some(match value {
                Value::List(items) => items
                    .iter()
                    .map(|item| match item {
                        Value::Text(text) => Cow::Borrowed(&**text),
                        other => Cow::Owned(other.to_string()),
                    })
                    .collect(),
                Value::Text(text) if matches!(&**text, "" | "none") => Vec::new(),
                Value::Text(text) => vec![Cow::Borrowed(&**text)],
                other => vec![Cow::Owned(other.to_string())],
            })
        })
    }

    pub fn parts<T: ReadKind<'v>>(self) -> BTreeMap<&'v str, T> {
        self.0
            .parts
            .iter()
            .filter(|(_, part)| is(&part.key.kind, T::KIND))
            .map(|(name, part)| (&**name, T::of(part)))
            .collect()
    }
}

/// The place of one edit: the transaction, the object and the path of parts
/// in it.
#[derive(Debug)]
pub struct EditBase<'t> {
    tx: &'t mut Transaction,
    key: ObjectRef,
    path: Vec<Box<str>>,
}

impl<'t> EditBase<'t> {
    pub(crate) fn new(tx: &'t mut Transaction, key: &ObjectRef, kind: &str) -> Result<Self, Error> {
        if !is(&key.kind, kind) {
            let found = key.kind.path();
            return Err(Problem::new(
                Class::Invalid,
                "bigip.view.kind",
                format!("the edit of {kind} cannot edit {found}"),
            )
            .into());
        }
        Ok(Self {
            tx,
            key: key.clone(),
            path: Vec::new(),
        })
    }

    #[doc(hidden)]
    #[must_use]
    pub fn key(&self) -> &ObjectRef {
        &self.key
    }

    #[doc(hidden)]
    pub fn set(&mut self, field: &str, value: Value) {
        let path = at(&self.path, field);
        self.tx.set(&self.key, &path, value);
    }

    #[doc(hidden)]
    pub fn clear(&mut self, field: &str) {
        let path = at(&self.path, field);
        self.tx.clear(&self.key, &path);
    }

    #[doc(hidden)]
    pub fn parts<'s, E: EditKind<'s>>(&'s mut self, field: &str) -> PartsEdit<'s, E> {
        let mut path = self.path.clone();
        path.push(field.into());
        PartsEdit {
            base: EditBase {
                tx: &mut *self.tx,
                key: self.key.clone(),
                path,
            },
            part: PhantomData,
        }
    }
}

/// The path of a field at a place of parts.
fn at<'p>(path: &'p [Box<str>], field: &'p str) -> Vec<&'p str> {
    path.iter()
        .map(|p| &**p)
        .chain(std::iter::once(field))
        .collect()
}

/// The parts of an edited object, such as the members of a pool, by name.
#[derive(Debug)]
pub struct PartsEdit<'t, E> {
    base: EditBase<'t>,
    part: PhantomData<E>,
}

impl<'t, E: EditKind<'t>> PartsEdit<'t, E> {
    /// The edit of one part, by its full name.
    #[must_use]
    pub fn at(mut self, name: &str) -> E {
        self.base.path.push(name.into());
        E::at(self.base)
    }

    /// Removes one part, and leaves the others.
    pub fn remove(self, name: &str) {
        let part = self.base.key.clone().part(E::KIND, name);
        self.base.tx.delete(&part);
    }
}

/// The value of an edit of a link: the full path of the object.
pub(crate) fn link(path: &str) -> Value {
    Value::Text(path.into())
}

/// The value of an edit of a list of links.
pub(crate) fn links<I>(paths: I) -> Value
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    Value::List(paths.into_iter().map(|p| link(p.as_ref())).collect())
}

/// Defines the read type of a kind, with the members of every read type.
macro_rules! read_kind {
    ($(#[$doc:meta])* $name:ident, $kind:literal, $access:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug)]
        pub struct $name<'v>($crate::model::runtime::Fields<'v>);

        impl<'v> $crate::model::runtime::ReadKind<'v> for $name<'v> {
            const KIND: &'static str = $kind;
            const ACCESS: $crate::model::Access = $crate::model::Access::$access;

            fn of(observation: &'v ::bigip_object::Observation) -> Self {
                Self($crate::model::runtime::Fields(observation))
            }
        }

        impl<'v> TryFrom<&'v ::bigip_object::Observation> for $name<'v> {
            type Error = ::bigip_call::Error;

            fn try_from(observation: &'v ::bigip_object::Observation) -> Result<Self, Self::Error> {
                $crate::model::runtime::of_kind(observation)
            }
        }

        impl PartialEq for $name<'_> {
            fn eq(&self, other: &Self) -> bool {
                self.0.observation().key == other.0.observation().key
            }
        }

        impl Eq for $name<'_> {}

        impl ::std::hash::Hash for $name<'_> {
            fn hash<H: ::std::hash::Hasher>(&self, state: &mut H) {
                ::std::hash::Hash::hash(&self.0.observation().key, state);
            }
        }

        impl<'v> $name<'v> {
            /// The kind.
            pub const KIND: &'static str = $kind;
            /// What a program can do with the objects of the kind.
            pub const ACCESS: $crate::model::Access = $crate::model::Access::$access;

            /// The key.
            #[must_use]
            pub fn key(&self) -> &'v ::bigip_object::ObjectRef {
                &self.0.observation().key
            }

            /// The full path, such as `/Common/web`.
            #[must_use]
            pub fn name(&self) -> Option<&'v str> {
                self.0.observation().key.name.as_deref()
            }

            /// The observation.
            #[must_use]
            pub fn observation(&self) -> &'v ::bigip_object::Observation {
                self.0.observation()
            }

            /// The state of a field by its catalogue name, such as
            /// `default-pool`.
            #[must_use]
            pub fn field_state(&self, field: &str) -> ::bigip_object::FieldState {
                self.0.observation().field(field)
            }
        }
    };
}

/// Defines the edit type of a kind.
macro_rules! edit_kind {
    ($(#[$doc:meta])* $name:ident, $kind:literal) => {
        $(#[$doc])*
        #[derive(Debug)]
        pub struct $name<'t>($crate::model::runtime::EditBase<'t>);

        impl<'t> $crate::model::runtime::EditKind<'t> for $name<'t> {
            const KIND: &'static str = $kind;

            fn at(base: $crate::model::runtime::EditBase<'t>) -> Self {
                Self(base)
            }
        }

        impl<'t> $name<'t> {
            /// The kind.
            pub const KIND: &'static str = $kind;

            /// The edit of the object of a key in a transaction.
            ///
            /// # Errors
            /// `bigip.view.kind` when the key is of another kind.
            pub fn new(
                tx: &'t mut $crate::blocking::Transaction,
                key: &::bigip_object::ObjectRef,
            ) -> Result<Self, ::bigip_call::Error> {
                $crate::model::runtime::EditBase::new(tx, key, $kind).map(Self)
            }

            /// The key of the object.
            #[must_use]
            pub fn key(&self) -> &::bigip_object::ObjectRef {
                self.0.key()
            }
        }
    };
}

pub(crate) use {edit_kind, read_kind};
