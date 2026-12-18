// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads of managed objects that are the same for every driver.

#[cfg(not(target_family = "wasm"))]
mod connections;
#[cfg(not(target_family = "wasm"))]
pub mod ltm;
#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(not(target_family = "wasm"))]
mod session;
#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
pub use crate::ssh::{SshConnection, SshError};
#[cfg(not(target_family = "wasm"))]
pub use native::{
    NativeAppliance, RestConnection, TimeoutError, allows_ssh_fallback, timeout_from_seconds,
};
#[cfg(not(target_family = "wasm"))]
pub use session::{ArchiveFile, ReadConnection, ReadSession};
mod monitors;
#[cfg(not(target_family = "wasm"))]
mod rest;
#[cfg(not(target_family = "wasm"))]
pub mod tmsh;
pub(crate) mod view;

pub use bigip_conf_tree::value::{Address, Destination, ObjectPath};
#[cfg(not(target_family = "wasm"))]
pub use connections::{
    Connection, ConnectionDriver, ConnectionQuery, ConnectionSample, ConnectionTable, Endpoint,
    LegCounters,
};
pub use monitors::{MonitorPolicy, MonitorPolicyError};
#[cfg(not(target_family = "wasm"))]
pub use rest::{EndpointRead, ReadShape, ReadValue};
#[cfg(not(target_family = "wasm"))]
pub(crate) use tmsh::read as read_tmsh;
#[cfg(not(target_family = "wasm"))]
pub use tmsh::{TmshDriver, TmshList, TmshTransport};

use bigip_model::{
    Report,
    lifecycle::{Kind, ObjectId, Observation},
    observe::{Class, Delivery, ObservationSource, ReadFailure},
};
use serde_json::Value;

#[cfg(not(target_family = "wasm"))]
use crate::{
    api,
    appliance::{self, Appliance},
    declared,
    transport::Transport,
};
use crate::{
    archive::{self, ArchiveDriver},
    routes::PathError,
};

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ReadError {
    #[cfg(not(target_family = "wasm"))]
    #[error(transparent)]
    Rest(#[from] appliance::Error),
    #[error(transparent)]
    Archive(#[from] archive::Error),
    #[error(transparent)]
    Route(#[from] PathError),
    #[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
    #[error(transparent)]
    Ssh(#[from] SshError),
    /// A different driver can do this operation.
    #[error("{operation} needs {driver}")]
    Unsupported {
        operation: &'static str,
        driver: &'static str,
    },
    #[error("the driver is bound to a different writer")]
    WrongWriter,
    /// tmsh ran on the device and reported a failure. The text is its message.
    #[error("tmsh refused the command: {0}")]
    TmshRefused(String),
    #[error("the configuration kept changing while it was read")]
    Unstable,
    /// The adaptor could not load the object.
    #[error(transparent)]
    Driver(Box<bigip_adaptor::Problem>),
    /// The driver or the caller gave a value that is not valid.
    #[error("invalid {subject}")]
    Invalid {
        subject: &'static str,
        #[source]
        reason: Box<dyn std::error::Error + Send + Sync>,
    },
}

#[cfg(not(target_family = "wasm"))]
impl From<api::Error> for ReadError {
    fn from(error: api::Error) -> Self {
        Self::Rest(error.into())
    }
}

impl From<bigip_adaptor::Problem> for ReadError {
    fn from(problem: bigip_adaptor::Problem) -> Self {
        Self::Driver(Box::new(problem))
    }
}

impl ReadError {
    pub(crate) fn invalid(
        subject: &'static str,
        reason: impl Into<Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        Self::Invalid {
            subject,
            reason: reason.into(),
        }
    }

    /// Returns the class of the response, if the device answered.
    #[must_use]
    pub fn class(&self) -> Option<Class> {
        match self {
            #[cfg(not(target_family = "wasm"))]
            Self::Rest(error) => error.class(),
            Self::TmshRefused(_) => Some(Class::Unrecognised),
            Self::Driver(problem) => match problem.class {
                bigip_adaptor::ProblemClass::NotFound => Some(Class::NotFound),
                bigip_adaptor::ProblemClass::Denied => Some(Class::Denied),
                bigip_adaptor::ProblemClass::Unauthenticated => Some(Class::Unauthenticated),
                bigip_adaptor::ProblemClass::Refused => Some(Class::Rejected),
                bigip_adaptor::ProblemClass::Unavailable
                | bigip_adaptor::ProblemClass::Exhausted => Some(Class::Busy),
                _ => None,
            },
            _ => None,
        }
    }

    /// Returns how far the request came, if the driver knows it.
    #[must_use]
    pub fn delivery(&self) -> Option<Delivery> {
        match self {
            #[cfg(not(target_family = "wasm"))]
            Self::Rest(error) => error.delivery(),
            Self::TmshRefused(_) => Some(Delivery::Answered),
            Self::Driver(problem) => Some(match problem.delivery {
                bigip_adaptor::ProblemDelivery::NotSent => Delivery::NotSent,
                bigip_adaptor::ProblemDelivery::MaybeDelivered => Delivery::MaybeDelivered,
                bigip_adaptor::ProblemDelivery::Answered => Delivery::Answered,
            }),
            _ => None,
        }
    }
}

impl From<ReadError> for ReadFailure {
    fn from(error: ReadError) -> Self {
        Self {
            message: Report::new(&error).to_string(),
            class: error.class(),
            delivery: error.delivery(),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
const NO_DECLARATIVE_API: ReadError = ReadError::Unsupported {
    operation: "the Declarative API",
    driver: "the native REST driver",
};

/// A driver that reads the fields of an object.
pub trait ReadDriver {
    /// Reads iRule timing, with the identity of the connected appliance.
    ///
    /// # Errors
    /// Returns an error if the driver has no native REST timing, or if the
    /// appliance changed.
    #[cfg(not(target_family = "wasm"))]
    fn profile_timing(&self, _: &str) -> Result<bigip_profiler::TimingSample, ReadError> {
        Err(ReadError::Unsupported {
            operation: "rule timing",
            driver: "the native REST driver",
        })
    }

    /// Reads the two legs of each connection to a listener port.
    ///
    /// # Errors
    /// Returns an error if the driver cannot read the connection table.
    #[cfg(not(target_family = "wasm"))]
    fn connection_sample(&self, _: ConnectionQuery) -> Result<ConnectionSample, ReadError> {
        Err(ReadError::Unsupported {
            operation: "connection sampling",
            driver: "the native REST driver",
        })
    }

    /// Reads the full path of each declared application.
    ///
    /// # Errors
    /// Returns an error if the driver cannot use the Declarative API.
    #[cfg(not(target_family = "wasm"))]
    fn declared_applications(&self) -> Result<declared::Applications, ReadError> {
        Err(NO_DECLARATIVE_API)
    }

    /// Reads one declared application.
    ///
    /// # Errors
    /// Returns an error if the driver cannot use the Declarative API.
    #[cfg(not(target_family = "wasm"))]
    fn declared_application(
        &self,
        _: &declared::ApplicationPath,
    ) -> Result<declared::ApplicationRead, ReadError> {
        Err(NO_DECLARATIVE_API)
    }

    /// Finds what prevents a plan for a declared application. It sends no
    /// change.
    ///
    /// # Errors
    /// Returns an error if the driver cannot use the Declarative API.
    #[cfg(not(target_family = "wasm"))]
    fn check_declared(&self, _: &declared::Plan) -> Result<declared::Check, ReadError> {
        Err(NO_DECLARATIVE_API)
    }

    /// Reads any tmsh component.
    ///
    /// # Errors
    /// Returns an error for an archive, or if tmsh refuses the query.
    #[cfg(not(target_family = "wasm"))]
    fn tmsh(&self, _: &tmsh::Query) -> Result<tmsh::Output, ReadError> {
        Err(ReadError::Unsupported {
            operation: "a tmsh query",
            driver: "a connection to a device",
        })
    }

    /// Sends one inspection request to a native REST route, through this
    /// session.
    ///
    /// # Errors
    /// Returns an error for an archive or tmsh driver, because it has no native
    /// REST response.
    #[cfg(not(target_family = "wasm"))]
    fn inspect_endpoint(
        &self,
        _: &crate::routes::EndpointPath,
        _: crate::routes::InspectMethod,
    ) -> Result<crate::http::Response<Vec<u8>>, ReadError> {
        Err(ReadError::Unsupported {
            operation: "a request to a route",
            driver: "the native REST driver",
        })
    }

    /// Reads the fields that the keys of `projection` name.
    ///
    /// The value of `record_type` selects between two DNS objects with one
    /// name. The other values have no effect.
    ///
    /// # Errors
    /// Returns the original failure if the driver cannot complete the read.
    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, ReadError>;
}

#[cfg(not(target_family = "wasm"))]
impl<T: Transport> ReadDriver for Appliance<T> {
    fn tmsh(&self, query: &tmsh::Query) -> Result<tmsh::Output, ReadError> {
        query.run(self)
    }

    fn profile_timing(&self, rule: &str) -> Result<bigip_profiler::TimingSample, ReadError> {
        Ok(Appliance::profile_timing(self, rule)?)
    }

    fn connection_sample(&self, query: ConnectionQuery) -> Result<ConnectionSample, ReadError> {
        Appliance::connection_sample(self, query)
    }

    fn declared_applications(&self) -> Result<declared::Applications, ReadError> {
        Ok(Appliance::declared_applications(self)?)
    }

    fn declared_application(
        &self,
        application: &declared::ApplicationPath,
    ) -> Result<declared::ApplicationRead, ReadError> {
        Ok(Appliance::declared_application(self, application)?)
    }

    fn check_declared(&self, plan: &declared::Plan) -> Result<declared::Check, ReadError> {
        Ok(Appliance::check_declared(self, plan)?)
    }

    fn inspect_endpoint(
        &self,
        endpoint: &crate::routes::EndpointPath,
        method: crate::routes::InspectMethod,
    ) -> Result<crate::http::Response<Vec<u8>>, ReadError> {
        let response = self.api().inspect_endpoint(endpoint, method)?;
        self.verify_device(endpoint.as_str())?;
        Ok(response)
    }

    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, ReadError> {
        projected(id.kind, projection, |native| {
            self.observe_rest(writer, id, native)
        })
    }
}

impl ReadDriver for ArchiveDriver {
    fn observe(
        &self,
        _: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, ReadError> {
        projected(id.kind, projection, |native| Ok(self.observe(id, native)))
    }
}

impl ObservationSource for ArchiveDriver {
    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, ReadFailure> {
        Ok(ReadDriver::observe(self, writer, id, projection)?)
    }
}

#[cfg(not(target_family = "wasm"))]
impl ObservationSource for ReadSession {
    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, ReadFailure> {
        Ok(Self::observe(self, Some(writer), id, projection)?)
    }
}

// Each row applies to one kind only. A manifest can also contain the native
// name, which `projected` uses unchanged.
const PROPERTY_NAMES: &[(Kind, &str, &str)] = &[
    (Kind::Rule, "source", "apiAnonymous"),
    (Kind::Virtual, "rule_paths", "rules"),
];

fn projected(
    kind: Kind,
    projection: &Value,
    observe: impl FnOnce(&Value) -> Result<Observation, ReadError>,
) -> Result<Observation, ReadError> {
    let Some(requested) = projection.as_object().filter(|fields| !fields.is_empty()) else {
        return Ok(Observation::Unknown);
    };
    let native = |field: &str| -> String {
        PROPERTY_NAMES
            .iter()
            .find(|&&(owner, managed, _)| owner == kind && managed == field)
            .map_or(field, |&(_, _, native)| native)
            .into()
    };
    let wire_fields: serde_json::Map<_, _> = requested
        .iter()
        .map(|(key, desired)| (native(key), desired.clone()))
        .collect();
    if wire_fields.len() != requested.len() {
        return Err(ReadError::invalid(
            "projection",
            "it names the same property twice",
        ));
    }
    let mut observed = observe(&Value::Object(wire_fields))?;
    if let Observation::Present { value, .. } = &mut observed {
        let Some(source) = value.as_object_mut() else {
            return Ok(Observation::Unknown);
        };
        let fields: Option<serde_json::Map<_, _>> = requested
            .keys()
            .map(|key| {
                source
                    .remove(&native(key))
                    .map(|field| (key.clone(), field))
            })
            .collect();
        let Some(fields) = fields else {
            return Ok(Observation::Unknown);
        };
        *value = Value::Object(fields);
    }
    Ok(observed)
}
