// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Backend-neutral reads used by estate planning.

#[cfg(not(target_family = "wasm"))]
mod connections;
#[cfg(not(target_family = "wasm"))]
pub mod ltm;
#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(not(target_family = "wasm"))]
mod session;
#[cfg(all(not(target_family = "wasm"), feature = "ssh"))]
pub use crate::ssh::fetch as collect_ssh_configuration;
#[cfg(not(target_family = "wasm"))]
pub use native::{BasicConnection, NativeAppliance, allows_ssh_fallback};
#[cfg(not(target_family = "wasm"))]
pub use session::{ArchiveFormat, ReadConnection, ReadSession};
mod monitors;
#[cfg(not(target_family = "wasm"))]
mod rest;
#[cfg(not(target_family = "wasm"))]
mod tmsh;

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
pub use tmsh::{TmshDriver, TmshList, TmshTransport};

use bigip_model::lifecycle::{Kind, ObjectId, Observation};
use bigip_model::observe::{ObservationSource, ReadFailure};
use serde_json::Value;

use crate::archive::ArchiveDriver;
#[cfg(not(target_family = "wasm"))]
use crate::{
    api::Class,
    appliance::{self, Appliance},
    transport::{Delivery, Transport},
};

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[cfg(not(target_family = "wasm"))]
    #[error(transparent)]
    Rest(#[from] appliance::Error),
    #[error("{0}")]
    Driver(String),
}

#[cfg(not(target_family = "wasm"))]
impl ReadError {
    #[must_use]
    pub fn class(&self) -> Option<Class> {
        match self {
            Self::Rest(appliance::Error::Api(error)) => error.class(),
            _ => None,
        }
    }

    #[must_use]
    pub fn delivery(&self) -> Option<Delivery> {
        match self {
            Self::Rest(appliance::Error::Api(error)) => Some(error.delivery()),
            _ => None,
        }
    }
}

impl From<ReadError> for ReadFailure {
    fn from(error: ReadError) -> Self {
        // Archives are the only source in a browser build. They have no REST
        // class, and nothing was delivered.
        #[cfg(target_family = "wasm")]
        let (class, delivery) = (None, None);
        #[cfg(not(target_family = "wasm"))]
        let (class, delivery) = (
            error.class().map(|class| format!("{class:?}")),
            error.delivery().map(|delivery| format!("{delivery:?}")),
        );
        Self {
            message: error.to_string(),
            class,
            delivery,
        }
    }
}

/// Read the projection used to compare a desired object with an observed one.
pub trait ReadDriver {
    /// Sample iRule timing with the connected appliance's identity.
    ///
    /// # Errors
    /// The driver must support native REST timing and verify the appliance.
    #[cfg(not(target_family = "wasm"))]
    fn profile_timing(&self, _: &str) -> Result<bigip_profiler::TimingSample, ReadError> {
        Err(ReadError::Driver(
            "rule timing requires the native REST driver".into(),
        ))
    }

    /// Sample both legs of connections to a listener port.
    ///
    /// # Errors
    /// Requires a driver that supports the connection table.
    #[cfg(not(target_family = "wasm"))]
    fn connection_sample(&self, _: ConnectionQuery) -> Result<ConnectionSample, ReadError> {
        Err(ReadError::Driver(
            "connection sampling requires the native REST driver".into(),
        ))
    }

    /// Inspect a native REST route through an already bound session.
    ///
    /// # Errors
    /// An archive or tmsh driver cannot supply a native REST response.
    #[cfg(not(target_family = "wasm"))]
    fn inspect_endpoint(
        &self,
        _: &crate::routes::EndpointPath,
        _: crate::routes::InspectMethod,
    ) -> Result<crate::http::Response<Vec<u8>>, ReadError> {
        Err(ReadError::Driver(
            "this driver has no native REST route interface".into(),
        ))
    }

    /// # Errors
    /// Returns the original failure when the driver cannot complete the read.
    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, ReadError>;
}

#[cfg(not(target_family = "wasm"))]
impl<T: Transport> ReadDriver for Appliance<T> {
    fn profile_timing(&self, rule: &str) -> Result<bigip_profiler::TimingSample, ReadError> {
        Ok(Appliance::profile_timing(self, rule)?)
    }

    fn connection_sample(&self, query: ConnectionQuery) -> Result<ConnectionSample, ReadError> {
        Appliance::connection_sample(self, query)
    }

    fn inspect_endpoint(
        &self,
        endpoint: &crate::routes::EndpointPath,
        method: crate::routes::InspectMethod,
    ) -> Result<crate::http::Response<Vec<u8>>, ReadError> {
        let response = self
            .api()
            .inspect_endpoint(endpoint, method)
            .map_err(appliance::Error::from)?;
        let identity = self.current_identity().map_err(appliance::Error::from)?;
        if self.identity() != Some(&identity) {
            return Err(ReadError::Driver(
                "REST device changed during inspection".into(),
            ));
        }
        Ok(response)
    }

    fn observe(
        &self,
        writer: &str,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Observation, ReadError> {
        if id.kind == Kind::Pool {
            return self.observe_pool(writer, id, projection);
        }
        projected(id.kind, projection, |native| match id.kind {
            Kind::Monitor => self.observe_ltm_fields(writer, id, native),
            Kind::Virtual
                if native.get("destination").is_some() || native.get("pool").is_some() =>
            {
                self.observe_ltm_fields(writer, id, native)
            }
            _ => Ok(self.estate_observation(writer, id)?),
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

// Keep this mapping scoped by kind. Native names remain valid in old manifests.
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
        .keys()
        .map(|key| (native(key), Value::Null))
        .collect();
    if wire_fields.len() != requested.len() {
        return Err(ReadError::Driver(
            "projection names the same property twice".into(),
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
