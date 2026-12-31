// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One explicitly named REST object, with the managed wire projection.

use std::collections::BTreeMap;

use bigip_call::{Call, Class, DeviceIdentity, Problem};
use bigip_driver_rest::routes::{EndpointPath, bind_catalogued};
use bigip_object::{Kind, ObjectId, ObjectRef};
use bigip_transport::HttpExchange;
use serde_json::Value;

use super::{RestCodec, native};
use crate::{
    Batch, Reach, Read, assemble, catalogue,
    projection::{self, Fields, Options, Projected, Revision},
};

/// A REST reader tied to the member and software build that opened it.
#[derive(Debug)]
pub struct ManagedReads<E> {
    codec: RestCodec<E>,
    identity: DeviceIdentity,
}

impl<E: HttpExchange> ManagedReads<E> {
    /// Opens a connection and records its member and running build.
    /// # Errors
    /// The management connection cannot identify its member or build.
    pub fn connect(call: &Call, exchange: E) -> Result<Self, Problem> {
        let codec = RestCodec::new(exchange);
        let identity = codec.driver().appliance_identity(call)?;
        Ok(Self { codec, identity })
    }

    /// Shares the exchange and the identity already recorded by the caller.
    #[must_use]
    pub fn pinned(exchange: E, identity: DeviceIdentity) -> Self {
        Self {
            codec: RestCodec::new(exchange),
            identity,
        }
    }

    /// The member that this connection must still reach.
    #[must_use]
    pub fn writer(&self) -> &str {
        &self.identity.member
    }

    /// The physical member and running build recorded when this reader was pinned.
    /// Each device operation verifies that the carrier still reaches this identity.
    #[must_use]
    pub fn identity(&self) -> &DeviceIdentity {
        &self.identity
    }

    pub(super) fn bound_driver(&self) -> (&bigip_driver_rest::RestDriver<E>, &DeviceIdentity) {
        (self.codec.driver(), &self.identity)
    }

    /// Loads the named REST object and projects the requested fields.
    /// # Errors
    /// The writer changed, the key or projection was invalid, the carrier
    /// failed, or the successful reply did not identify this object.
    pub fn observe(
        &self,
        call: &Call,
        writer: Option<&str>,
        id: &ObjectId,
        projection: &Value,
    ) -> Result<Projected, Problem> {
        if writer.is_some_and(|writer| writer != self.writer()) {
            return Err(Problem::new(
                Class::Integrity,
                "bigip.read.failed",
                "the driver is bound to a different writer",
            ));
        }
        let Some(fields) = Fields::new(id.kind(), projection).map_err(|error| {
            Problem::new(
                Class::Invalid,
                "bigip.transport.request",
                format!("invalid projection: {error}"),
            )
        })?
        else {
            return Ok(Projected::Unknown);
        };
        if !id.is_qualified() {
            return Err(Problem::new(
                Class::Invalid,
                "bigip.transport.request",
                format!("{:?} is not a full object path", id.name()),
            ));
        }
        if !projection::reads(id.kind(), fields.native()) {
            return Ok(Projected::Unknown);
        }
        let Some((endpoint, kind, expected)) = target(id)? else {
            return Ok(Projected::Unknown);
        };
        let key = ObjectRef::new(kind, id.name());
        let driver = self.codec.driver();
        driver.verify_appliance(call, &self.identity, id.name())?;
        let mut batch = Batch {
            inputs: vec![],
            absent: vec![],
            epochs: BTreeMap::new(),
            source: "rest".into(),
            complete: true,
            supplied: true,
            reach: Reach::Kinds,
            activations: BTreeMap::new(),
            joined: crate::Joined::default(),
        };
        if let Some(reply) = driver.get_named(call, &endpoint, &expected, id.name())? {
            batch.inputs.push(native(&key.kind, &reply)?);
        } else {
            batch.absent.push(key.clone());
        }
        driver.verify_appliance(call, &self.identity, id.name())?;
        let view = assemble(&id.authority, batch, &Read::key(key))?;
        let identity = &self.identity;
        let options = Options {
            revision: Revision::Generation(format!(
                "{}:{}:{}",
                identity.member, identity.version, identity.build
            )),
            implicit_empty_rules: true,
        };
        Ok(fields.project(projection::observe_in(&view, id, fields.native(), &options)))
    }
}

/// The named native route and the resource kind that authenticates its body.
fn target(id: &ObjectId) -> Result<Option<(EndpointPath, Kind, String)>, Problem> {
    let Some(exact) = projection::exact(id.kind()) else {
        return Ok(None);
    };
    let kind = Kind::new(exact);
    let Some(entry) = catalogue()
        .kinds()
        .into_iter()
        .find(|entry| Kind::new(&entry.id) == kind)
    else {
        return Ok(None);
    };
    let Some(route) = entry.rest.as_deref() else {
        return Ok(None);
    };
    let state = entry.tm.as_deref().map_or_else(
        || {
            let path = route.strip_prefix("/mgmt/tm/").unwrap_or(route);
            let last = path.rsplit('/').next().unwrap_or(path);
            format!("tm:{}:{last}state", path.replace('/', ":"))
        },
        str::to_owned,
    );
    let endpoint = bind_catalogued(&format!("{route}/{{resource-id}}"), &[id.name()])
        .map_err(|error| {
            Problem::new(Class::Invalid, "bigip.transport.request", error.to_string())
        })?
        .with_query(&[("expandSubcollections", "true")]);
    Ok(Some((endpoint, kind, state)))
}
