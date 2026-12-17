// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::{collections::BTreeMap, net::IpAddr};

use ipnet::IpNet;
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned, de::Error as _};
use serde_json::Value;

use crate::{Call, Endpoint, Error, Functions, Prefix, call::Answers};

/// Names and values, such as `region` and `eu`.
pub type Labels = BTreeMap<String, String>;

/// Units and amounts, such as `tls-tps` and `20000`.
pub type Amounts = BTreeMap<String, u64>;

/// A value, or the function that gives it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Field<T> {
    Call(Call),
    Value(T),
}

impl<T> Field<T> {
    /// Returns `None` if a function gives the value.
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Call(_) => None,
            Self::Value(value) => Some(value),
        }
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Field<T> {
    /// An untagged enum would hide why a value is wrong.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if value.get("$call").is_some() {
            serde_json::from_value(value).map(Self::Call)
        } else {
            serde_json::from_value(value).map(Self::Value)
        }
        .map_err(D::Error::custom)
    }
}

impl<T> From<Call> for Field<T> {
    fn from(call: Call) -> Self {
        Self::Call(call)
    }
}

macro_rules! values {
    ($($from:ty => $to:ty),* $(,)?) => {$(
        impl From<$from> for Field<$to> {
            fn from(value: $from) -> Self {
                Self::Value(value.into())
            }
        }
    )*};
}
pub(crate) use values;

values!(
    &str => String,
    &String => String,
    String => String,
    IpNet => IpNet,
    IpAddr => IpAddr,
    Endpoint => Endpoint,
    IpNet => Prefix,
    IpAddr => Prefix,
    Prefix => Prefix,
    u16 => u16,
    u32 => u32,
    i32 => i32,
);

impl<T: Into<U>, U, const N: usize> From<[T; N]> for Field<Vec<U>> {
    fn from(values: [T; N]) -> Self {
        Self::Value(values.map(Into::into).into())
    }
}

impl<T> From<Vec<T>> for Field<Vec<T>> {
    fn from(values: Vec<T>) -> Self {
        Self::Value(values)
    }
}

impl<K: Into<String>, V: Into<T>, T, const N: usize> From<[(K, V); N]>
    for Field<BTreeMap<String, T>>
{
    fn from(values: [(K, V); N]) -> Self {
        let pairs = values
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()));
        Self::Value(pairs.collect())
    }
}

impl<T> From<BTreeMap<String, T>> for Field<BTreeMap<String, T>> {
    fn from(values: BTreeMap<String, T>) -> Self {
        Self::Value(values)
    }
}

/// How the text form writes a value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Shape {
    Text,
    Number,
    Flag,
    List,
    Labels,
    Amounts,
    Call,
}

/// What each option of an item can do, if it has a value or not.
pub(crate) trait Slot {
    fn call(&self) -> Option<&Call> {
        None
    }

    fn bind(&mut self, _: &Functions) {}

    /// Puts the answer in the place of the function.
    fn settle(&mut self, _: &Answers, _: &str, _: &Value) -> Result<(), Error> {
        Ok(())
    }

    /// Returns true if the text form does not write the option.
    fn is_unset(&self) -> bool;
}

impl Slot for bool {
    fn is_unset(&self) -> bool {
        !self
    }
}

impl Slot for Option<Call> {
    fn call(&self) -> Option<&Call> {
        self.as_ref()
    }

    fn bind(&mut self, functions: &Functions) {
        if let Some(call) = self {
            call.bind(functions);
        }
    }

    fn is_unset(&self) -> bool {
        self.is_none()
    }
}

impl<T: DeserializeOwned + Contents> Slot for Option<Field<T>> {
    fn call(&self) -> Option<&Call> {
        match self {
            Some(Field::Call(call)) => Some(call),
            _ => None,
        }
    }

    fn bind(&mut self, functions: &Functions) {
        if let Some(Field::Call(call)) = self {
            call.bind(functions);
        }
    }

    fn settle(&mut self, answers: &Answers, point: &str, item: &Value) -> Result<(), Error> {
        if let Some(Field::Call(call)) = self
            && let Some(answer) = answers.ask::<Option<T>>(point, call, item)?
        {
            *self = answer.map(Field::Value);
        }
        Ok(())
    }

    fn is_unset(&self) -> bool {
        match self {
            None => true,
            Some(Field::Call(_)) => false,
            Some(Field::Value(value)) => value.is_nothing(),
        }
    }
}

/// An empty list or map says nothing, so no form writes it.
pub(crate) trait Contents {
    fn is_nothing(&self) -> bool {
        false
    }
}

impl<T> Contents for Vec<T> {
    fn is_nothing(&self) -> bool {
        self.is_empty()
    }
}

impl<T> Contents for BTreeMap<String, T> {
    fn is_nothing(&self) -> bool {
        self.is_empty()
    }
}

macro_rules! one_value {
    ($($type:ty),* $(,)?) => {$(
        impl $crate::field::Contents for $type {}
    )*};
}
pub(crate) use one_value;

one_value!(String, IpNet, IpAddr, Endpoint, Prefix, u16, u32, i32);

pub(crate) fn is_unset(slot: &impl Slot) -> bool {
    slot.is_unset()
}

/// The value of an option. A snapshot has no functions in its values, so there
/// `None` means that the user did not set the option.
pub(crate) trait Known {
    type Value;

    fn known(&self) -> Option<&Self::Value>;

    fn text(&self) -> Option<&str>
    where
        Self::Value: AsRef<str>,
    {
        self.known().map(AsRef::as_ref)
    }

    fn list<'a, T: 'a>(&'a self) -> &'a [T]
    where
        Self: Known<Value = Vec<T>>,
    {
        self.known().map_or(&[], Vec::as_slice)
    }
}

impl<T> Known for Option<Field<T>> {
    type Value = T;

    fn known(&self) -> Option<&T> {
        self.as_ref().and_then(Field::value)
    }
}
