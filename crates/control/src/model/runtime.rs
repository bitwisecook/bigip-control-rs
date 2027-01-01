// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The base of the generated types: the conversion of each form, the error of
//! a field that the load did not read, and the edit of one object.
// Without every module of the model, some readers have no user.
#![cfg_attr(
    not(feature = "model"),
    allow(dead_code, unused_macros, unused_imports)
)]

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::str::FromStr;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bigip_call::{Class, Error, Problem};
use bigip_object::{
    Address, Endpoint, FieldState, Kind, Object, ObjectRef, ReadRefusal, UnreadReason, Value, View,
};

use super::dynamic;
use super::link::{Links, MonitorRule, OrKeyword, Target, User, broken, users};
use super::network::Network;
use super::probe::ProbeTarget;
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

/// The type that reads one kind from an object of a view.
pub trait ReadKind<'v>: Copy {
    /// The kind, such as `ltm/pool`.
    const KIND: &'static str;
    /// What a program can do with the objects of the kind.
    const ACCESS: Access;

    /// The type over an object, without a check of its kind.
    #[doc(hidden)]
    fn of(object: Object<'v>) -> Self;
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
pub(crate) fn is(kind: &Kind, id: &str) -> bool {
    let held = kind.as_str();
    held.len() == id.len()
        && held
            .bytes()
            .zip(id.bytes())
            .all(|(a, b)| a == b || (a == b' ' && b == b'/'))
}

/// Each object of a kind in a view, by its full path. The map is empty only if
/// the load read the kind and the source has no such object.
///
/// # Errors
/// The problem of the source, if it refused the kind, or
/// `bigip.view.not-loaded` if the load did not read the kind. The parts of an
/// object, such as the members of a pool, are on the object.
pub fn all<'v, T: ReadKind<'v>>(view: &'v View) -> Result<BTreeMap<&'v str, T>, Error> {
    let found = dynamic::objects(view, T::KIND)?.into_iter();
    // The one object of a kind without names has an empty name.
    Ok(found
        .map(|object| (object.name().unwrap_or_default(), T::of(object)))
        .collect())
}

/// Refuses a kind if a list of its objects in the view would mislead: the
/// source refused the kind, or the list is empty and the load did not read it. A
/// kind of parts is refused too, because their names are not unique in a view.
pub(crate) fn check_kind(view: &View, kind: &str) -> Result<(), Error> {
    let known = Kind::new(kind);
    let entry = bigip_adaptor::catalogue().kind(kind);
    let is_block = kind.rsplit_once('/').is_some_and(|(owner, field)| {
        let owner = bigip_adaptor::schema().get(&Kind::new(owner));
        let field = owner.and_then(|owner| owner.get(field));
        field.and_then(|field| field.form.block()) == Some(&known)
    });
    if is_block
        || entry.is_some_and(|entry| entry.part_of.is_some())
        || view
            .objects()
            .any(|o| *o.kind() == known && o.parent().is_some())
    {
        let text = format!("{kind} is a part: read it from its object");
        return Err(Problem::new(Class::Invalid, "bigip.view.part", text).into());
    }
    if let Some(refusal) = view.refusal(&known) {
        return Err(refused(&known, refusal).into());
    }
    if view.has_read(&known) || view.objects().any(|object| *object.kind() == known) {
        return Ok(());
    }
    let why = "the load did not read all of them";
    Err(not_loaded(kind, "objects", why))
}

/// The problem of the source for a kind that it refused to read.
pub(crate) fn refused(kind: &Kind, refusal: &ReadRefusal) -> Problem {
    let class = Class::parse(&refusal.class);
    Problem::new(class, &refusal.code, &*refusal.message).target(kind.path())
}

/// The object of a key in a view, read as its kind.
///
/// # Errors
/// `bigip.view.not-loaded` when the view does not hold the key, and
/// `bigip.view.kind` when the key is of another kind.
pub fn get<'v, T: ReadKind<'v>>(view: &'v View, key: &ObjectRef) -> Result<T, Error> {
    if !is(&key.kind, T::KIND) {
        return Err(wrong_kind(T::KIND, &key.kind));
    }
    let object = view.get(key).ok_or_else(|| {
        not_loaded(
            T::KIND,
            key.name.as_deref().unwrap_or_default(),
            "the view does not hold it",
        )
    })?;
    Ok(T::of(object))
}

/// The object read as a kind, after a check of its kind.
pub(crate) fn to_kind<'v, T: ReadKind<'v>>(object: Object<'v>) -> Result<T, Error> {
    if is(object.kind(), T::KIND) {
        Ok(T::of(object))
    } else {
        Err(wrong_kind(T::KIND, object.kind()))
    }
}

fn wrong_kind(wanted: &str, found: &Kind) -> Error {
    let found = found.path();
    let text = format!("the type of {wanted} cannot read {found}");
    Problem::new(Class::Invalid, "bigip.view.kind", text).into()
}

pub(crate) fn not_loaded(kind: &str, field: &str, why: &str) -> Error {
    let text = format!("{kind} {field}: {why}; load it with device.load or device.extend");
    Problem::new(Class::Invalid, "bigip.view.not-loaded", text).into()
}

/// The code of a value that does not fit its field.
pub(crate) const NOT_RECOGNISED: &str = "bigip.view.not-recognised";

fn not_recognised(kind: &str, field: &str, value: &Value) -> Error {
    Problem::new(
        Class::Invalid,
        NOT_RECOGNISED,
        format!("{kind} {field}: {value} does not fit the field"),
    )
    .into()
}

/// The words that mean true.
const TRUE: [&str; 4] = ["true", "yes", "enabled", "enable"];

/// The fields of one object, read by the generated types.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fields<'v>(pub(crate) Object<'v>);

impl<'v> Fields<'v> {
    pub(crate) fn known(self, field: &str) -> Result<Option<&'v Value>, Error> {
        let Some(observation) = self.0.observation() else {
            let kind = self.0.kind().path();
            return Err(not_loaded(&kind, field, "the load did not read it"));
        };
        Ok(bigip_adaptor::field::value(observation, field)?)
    }

    pub fn state(self, field: &str) -> FieldState {
        let unread = FieldState::Unread(UnreadReason::NotRequested);
        let observation = self.0.observation();
        observation.map_or(unread, |found| found.field(field))
    }

    pub fn users(self) -> Vec<User<'v>> {
        users(self.0)
    }

    /// The target of a link, or `None` for a field that is not set or that has
    /// the word `none`.
    pub fn link<T: Target<'v>>(self, field: &'static str) -> Result<Option<T>, Error> {
        Ok(self.link_or(field)?.and_then(OrKeyword::value))
    }

    /// The target of a link, or a word that BIG-IP takes in its place.
    pub fn link_or<T: Target<'v>>(
        self,
        field: &'static str,
    ) -> Result<Option<OrKeyword<'v, T>>, Error> {
        // A name that the source gives without its folder is no link.
        if self.known(field)?.is_none() {
            return Ok(None);
        }
        if let Some(state) = self.0.link_states(field).next() {
            let object = state.map_err(|error| broken(self.0.view(), &error))?;
            return T::target(object).map(|object| Some(OrKeyword::Value(object)));
        }
        let word = self
            .text(field)?
            .filter(|word| !matches!(&**word, "" | "none"));
        Ok(word.map(OrKeyword::Keyword))
    }

    pub fn links<T: Target<'v>>(self, field: &'static str) -> Result<Links<'v, T>, Error> {
        self.known(field)?;
        Ok(Links::new(self.0, field, None))
    }

    pub fn links_of_kind<T: Target<'v>>(
        self,
        field: &'static str,
        kind: &'static str,
    ) -> Result<Links<'v, T>, Error> {
        Ok(self.links(field)?.with_kind(kind))
    }

    /// The objects that the parts of a field are named after.
    pub fn through<T: Target<'v>>(self, field: &'static str, link: &'static str) -> Links<'v, T> {
        Links::new(self.0, field, Some(link))
    }

    pub fn monitors(self, field: &'static str) -> Result<Option<MonitorRule<'v>>, Error> {
        let text = self.known(field)?;
        Ok(text.map(|text| MonitorRule::new(self.0, field, text)))
    }

    pub fn integer_or(self, field: &str) -> Result<Option<OrKeyword<'v, i64>>, Error> {
        self.convert(field, |value| {
            Some(match value {
                Value::Integer(number) => OrKeyword::Value(*number),
                Value::Text(text) => match text.trim().parse() {
                    Ok(number) => OrKeyword::Value(number),
                    Err(_) => OrKeyword::Keyword(Cow::Borrowed(text)),
                },
                _ => return None,
            })
        })
    }

    /// A choice of the words of the field.
    pub fn word<T: From<&'v str>>(self, field: &str) -> Result<Option<T>, Error> {
        self.convert(field, |value| match value {
            Value::Text(text) => Some(T::from(text)),
            _ => None,
        })
    }

    /// A point in time that the device gives as seconds since 1970.
    pub fn time(self, field: &str) -> Result<Option<SystemTime>, Error> {
        self.convert(field, |value| {
            let seconds: i64 = match value {
                Value::Integer(number) => *number,
                Value::Text(text) => text.trim().parse().ok()?,
                _ => return None,
            };
            let length = Duration::from_secs(seconds.unsigned_abs());
            if seconds < 0 {
                UNIX_EPOCH.checked_sub(length)
            } else {
                UNIX_EPOCH.checked_add(length)
            }
        })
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
                .ok_or_else(|| not_recognised(&self.0.kind().path(), field, value)),
        }
    }

    /// A list whose items are words of the field.
    pub fn words<T: for<'t> From<&'t str>>(self, field: &str) -> Result<Option<Vec<T>>, Error> {
        let list = self.list(field)?;
        Ok(list.map(|items| items.iter().map(|item| T::from(item)).collect()))
    }

    /// A list of values. An item that is not such a value stays a word.
    pub fn items<T: FromStr>(self, field: &str) -> Result<Option<Vec<OrKeyword<'v, T>>>, Error> {
        let item = |text: Cow<'v, str>| match text.parse() {
            Ok(value) => OrKeyword::Value(value),
            Err(_) => OrKeyword::Keyword(text),
        };
        let list = self.list(field)?;
        Ok(list.map(|items| items.into_iter().map(item).collect()))
    }

    pub fn list(self, field: &str) -> Result<Option<Vec<Cow<'v, str>>>, Error> {
        let word = |value: &'v Value| match value {
            Value::Text(text) => Cow::Borrowed(&**text),
            other => Cow::Owned(other.to_string()),
        };
        self.convert(field, |value| {
            Some(match value {
                Value::List(items) => items.iter().map(word).collect(),
                Value::Text(text) if matches!(&**text, "" | "none") => Vec::new(),
                other => vec![word(other)],
            })
        })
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

    pub fn network(self, field: &str) -> Result<Option<Network>, Error> {
        self.convert(field, |value| match value {
            Value::Address(address) => address.to_string().parse().ok(),
            Value::Text(text) => text.parse().ok(),
            _ => None,
        })
    }

    pub fn probe_target(self, field: &str) -> Result<Option<ProbeTarget>, Error> {
        self.convert(field, |value| match value {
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

    /// The nested block of a field, or `None` if the field is not set.
    pub fn block<T: ReadKind<'v>>(self, field: &str) -> Result<Option<T>, Error> {
        Ok(self.block_list(field)?.into_iter().next())
    }

    /// The nested blocks of a field, in the order of the source.
    pub fn block_list<T: ReadKind<'v>>(self, field: &str) -> Result<Vec<T>, Error> {
        let blocks = dynamic::blocks(self.0, field)?;
        Ok(blocks.into_iter().map(T::of).collect())
    }

    /// The nested blocks of a field, by name.
    pub fn block_map<T: ReadKind<'v>>(self, field: &str) -> Result<BTreeMap<&'v str, T>, Error> {
        let blocks = dynamic::blocks(self.0, field)?.into_iter();
        Ok(blocks
            .filter_map(|block| Some((block.name()?, T::of(block))))
            .collect())
    }

    /// The parts of a field, by name.
    pub fn parts<T: ReadKind<'v>>(self, field: &str) -> Result<BTreeMap<&'v str, T>, Error> {
        let parts = dynamic::parts(self.0, field, T::KIND)?.into_iter();
        Ok(parts
            .filter_map(|part| Some((part.name()?, T::of(part))))
            .collect())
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

/// The value of an edit of a list whose items can also be words.
#[expect(dead_code, reason = "no kind has such a field to edit yet")]
pub(crate) fn items<'s, T: ToString>(
    values: impl IntoIterator<Item = impl Into<OrKeyword<'s, T>>>,
) -> Value {
    let item = |value: OrKeyword<'s, T>| match value {
        OrKeyword::Keyword(word) => Value::Text(word.into()),
        OrKeyword::Value(value) => {
            let text = value.to_string();
            text.parse()
                .map_or_else(|_| Value::Text(text.into()), Value::Integer)
        }
    };
    Value::List(values.into_iter().map(|value| item(value.into())).collect())
}

/// The value of an edit of a number that can also be a word.
pub(crate) fn number_or_word(value: OrKeyword<'_, i64>) -> Value {
    match value {
        OrKeyword::Value(number) => Value::Integer(number),
        OrKeyword::Keyword(word) => Value::Text(word.into()),
    }
}

/// Defines the read type of a kind, with the members of every read type.
macro_rules! read_kind {
    ($(#[$doc:meta])* $name:ident, $kind:literal, $access:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub struct $name<'v>(pub(crate) $crate::model::runtime::Fields<'v>);

        impl<'v> $crate::model::runtime::ReadKind<'v> for $name<'v> {
            const KIND: &'static str = $kind;
            const ACCESS: $crate::model::Access = $crate::model::Access::$access;

            fn of(object: ::bigip_object::Object<'v>) -> Self {
                Self($crate::model::runtime::Fields(object))
            }
        }

        impl<'v> TryFrom<::bigip_object::Object<'v>> for $name<'v> {
            type Error = ::bigip_call::Error;

            fn try_from(object: ::bigip_object::Object<'v>) -> Result<Self, Self::Error> {
                $crate::model::runtime::to_kind(object)
            }
        }

        impl<'v> $name<'v> {
            /// The kind.
            pub const KIND: &'static str = $kind;
            /// What a program can do with the objects of the kind.
            pub const ACCESS: $crate::model::Access = $crate::model::Access::$access;

            /// The name of the object with its kind, for a call that takes one.
            #[must_use]
            pub fn object_ref(&self) -> &'v ::bigip_object::ObjectRef {
                self.0.0.reference()
            }

            /// The full path, such as `/Common/web`.
            #[must_use]
            pub fn name(&self) -> Option<&'v str> {
                self.0.0.name()
            }

            /// The facts of the load, or `None` if it did not read the object.
            #[must_use]
            pub fn observation(&self) -> Option<&'v ::bigip_object::Observation> {
                self.0.0.observation()
            }

            /// The state of a field by its catalogue name, such as
            /// `default-pool`.
            #[must_use]
            pub fn field_state(&self, field: &str) -> ::bigip_object::FieldState {
                self.0.state(field)
            }

            /// Each object of the view that links to this one.
            #[must_use]
            pub fn used_by(&self) -> Vec<$crate::model::User<'v>> {
                self.0.users()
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

/// Defines the choice of the words of a field. A read can give a word of a later
/// version, which is `Other`.
macro_rules! words {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $word:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum $name {
            $(#[doc = concat!("`", $word, "`")] $variant,)+
            /// A word that this library does not know.
            Other(Box<str>),
        }

        impl $name {
            /// The word that BIG-IP uses.
            #[must_use]
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $word,)+
                    Self::Other(word) => word,
                }
            }
        }

        impl From<&str> for $name {
            fn from(word: &str) -> Self {
                match word {
                    $($word => Self::$variant,)+
                    _ => Self::Other(word.into()),
                }
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

pub(crate) use {edit_kind, read_kind, words};
