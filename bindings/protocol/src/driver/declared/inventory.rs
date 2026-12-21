// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Carries a checked workload inventory over the binding's pinned REST exchange.

use crate::ReadError;
use bigip_adaptor::codec::declared::DeclaredCodec;
use bigip_control::{
    Call, Problem,
    application::declared::{ApplicationPath, ApplicationRead, Applications, Check, Plan},
};

use crate::{
    adaptor::session::Session,
    driver::pinned_rest::{PinnedExchange, read_pinned},
};

/// A Declarative API inventory pinned to the member and build that opened the session.
pub struct DeclaredInventory<'a> {
    session: &'a Session,
}

impl std::fmt::Debug for DeclaredInventory<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DeclaredInventory")
            .finish_non_exhaustive()
    }
}

impl<'a> DeclaredInventory<'a> {
    /// Borrows the pinned REST exchange without opening a different device.
    ///
    /// # Errors
    /// The session must use direct REST.
    pub fn new(session: &'a Session) -> Result<Self, ReadError> {
        session.rest("the Declarative API")?;
        Ok(Self { session })
    }

    /// Lists the paths of declared applications.
    ///
    /// # Errors
    /// The problem of the REST read, or a change to the pinned appliance identity.
    pub fn applications(&self) -> Result<Applications, ReadError> {
        self.read("/mgmt/shared/declarative/app-service", |codec, call| {
            let (device, applications) = codec.applications(call)?;
            Ok(Applications {
                device,
                applications,
            })
        })
    }

    /// Reads one declared application, or confirms its absence.
    ///
    /// # Errors
    /// The problem of the REST read, a conflicting reply or an identity change.
    pub fn application(&self, path: &ApplicationPath) -> Result<ApplicationRead, ReadError> {
        self.read(&path.to_string(), |codec, call| {
            let (device, application) = codec.application(call, path)?;
            Ok(ApplicationRead {
                device,
                application,
            })
        })
    }

    /// Checks the plan against the pinned member without sending any change.
    ///
    /// # Errors
    /// The problem of a REST read, a conflicting reply or an identity change.
    pub fn check(&self, plan: &Plan) -> Result<Check, ReadError> {
        self.read(&plan.application().to_string(), |codec, call| {
            codec.check(call, plan)
        })
    }

    fn read<T>(
        &self,
        subject: &str,
        read: impl FnOnce(&DeclaredCodec<&PinnedExchange<'_>>, &Call) -> Result<T, Problem>,
    ) -> Result<T, ReadError> {
        read_pinned(
            self.session,
            "the Declarative API",
            subject,
            |wire, identity, call| {
                let codec = DeclaredCodec::new(wire).pinned_to(identity.clone());
                read(&codec, call)
            },
        )
    }
}
