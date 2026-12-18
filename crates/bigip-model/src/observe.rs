// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! An interface to read objects through any driver.
//!
//! A planner takes an [`ObservationSource`]. Device sessions and archives
//! implement it, so a planner contains no network code.

use std::fmt;

use serde::Serialize;
use serde_json::Value;

use crate::lifecycle::{ObjectId, Observation};

/// The appliance that answered, and its software.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DeviceIdentity {
    /// The appliance's name in its device group.
    pub member: String,
    /// The BIG-IP version, for example `21.0.0`.
    pub version: String,
    /// The build of that version.
    pub build: String,
}

impl DeviceIdentity {
    /// Returns the revision of an object on this appliance. `of` is a value
    /// that the appliance changes when the object changes.
    ///
    /// Two revisions are equal only for the same appliance and software.
    #[must_use]
    pub fn revision(&self, of: impl fmt::Display) -> String {
        format!("{}:{}:{}:{of}", self.member, self.version, self.build)
    }
}

/// What a response from the appliance means.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[non_exhaustive]
pub enum Class {
    /// The request is correct, and there is nothing to return.
    Empty,
    /// The object does not exist.
    NotFound,
    /// The account does not have permission.
    Denied,
    /// The appliance does not accept the credentials.
    Unauthenticated,
    /// The appliance examined the change and refused it.
    Rejected,
    /// The appliance cannot do the request now.
    Busy,
    /// No recorded response agrees with this one.
    Unrecognised,
}

impl Class {
    /// Returns the name that all language bindings use.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Empty => "Empty",
            Self::NotFound => "NotFound",
            Self::Denied => "Denied",
            Self::Unauthenticated => "Unauthenticated",
            Self::Rejected => "Rejected",
            Self::Busy => "Busy",
            Self::Unrecognised => "Unrecognised",
        }
    }
}

impl From<Class> for bigip_call::Class {
    /// The class of the taxonomy (errors.md "Across the bridge"): a refusal
    /// is `refused`, a busy device is `exhausted`, and a response that no
    /// record agrees with is `internal`.
    fn from(class: Class) -> Self {
        match class {
            Class::Empty | Class::NotFound => Self::NotFound,
            Class::Denied => Self::Denied,
            Class::Unauthenticated => Self::Unauthenticated,
            Class::Rejected => Self::Refused,
            Class::Busy => Self::Exhausted,
            Class::Unrecognised => Self::Internal,
        }
    }
}

impl From<Delivery> for bigip_call::Delivery {
    fn from(delivery: Delivery) -> Self {
        match delivery {
            Delivery::NotSent => Self::NotSent,
            Delivery::MaybeDelivered => Self::MaybeDelivered,
            Delivery::Answered => Self::Answered,
        }
    }
}

impl fmt::Display for Class {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// How far a request came.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Delivery {
    /// The appliance did not get the request.
    NotSent,
    /// The appliance possibly got the request and acted on it.
    MaybeDelivered,
    /// The appliance answered.
    Answered,
}

impl Delivery {
    /// Returns the name that all language bindings use.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotSent => "NotSent",
            Self::MaybeDelivered => "MaybeDelivered",
            Self::Answered => "Answered",
        }
    }
}

impl fmt::Display for Delivery {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A read that failed. It does not show if the object exists.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, thiserror::Error)]
#[error("{message}")]
pub struct ReadFailure {
    /// The cause of the failure.
    pub message: String,
    /// The class that the driver gives to the failure, if it has one.
    pub class: Option<Class>,
    /// The progress of the request, if the driver knows it.
    pub delivery: Option<Delivery>,
}

impl ReadFailure {
    /// Makes a failure with no class and no delivery state.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            class: None,
            delivery: None,
        }
    }
}

/// A source that can read the managed fields of one object.
pub trait ObservationSource {
    /// Reads the fields that the keys of `projection` name, through the writer
    /// of the authority.
    ///
    /// The value of `record_type` selects between two DNS objects with one
    /// name. The other values have no effect.
    ///
    /// # Errors
    /// Returns the failure if the read does not complete, or if the source is
    /// bound to a different writer.
    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, ReadFailure>;
}
