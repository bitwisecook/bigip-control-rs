// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The raw layer over a native driver: typed reads and tmsh changes for one call.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use bigip_control::{
    Call, Problem,
    blocking::Providers,
    driver::tmsh::change::{Change, ChangeError, ChangeTransport},
    transport::{Connection, HttpExchange, HttpReply, HttpRequest, ssh::Ssh},
};

use super::session::Session;
use crate::{
    ConnectedDriver, Failure,
    driver::tmsh::{RestWriter, SshWriter},
};

/// The call of the caller, and if a change possibly went to the device.
///
/// A change is recorded before the check of the call. So when the caller cancels first and
/// then sees no record, the change is not sent.
#[derive(Clone, Debug, Default)]
pub struct Gate {
    call: Call,
    sending: Arc<AtomicBool>,
}

impl Gate {
    #[must_use]
    pub fn new(call: Call, sending: Arc<AtomicBool>) -> Self {
        Self { call, sending }
    }

    #[must_use]
    pub fn call(&self) -> &Call {
        &self.call
    }

    /// Lets one change go to the device.
    ///
    /// # Errors
    /// The call ended.
    pub fn admit(&self) -> Result<(), Problem> {
        let before = self.sending.swap(true, Ordering::SeqCst);
        self.call.check().inspect_err(|_| {
            // Only this change was stopped. An earlier one can be on the device.
            self.sending.store(before, Ordering::SeqCst);
        })
    }
}

/// Sends through the connection of a driver until the call of the caller ends.
pub(crate) struct Bounded {
    connection: Connection,
    gate: Gate,
}

impl HttpExchange for Bounded {
    fn exchange(&self, call: &Call, request: &HttpRequest) -> Result<HttpReply, Problem> {
        if request.method == "GET" {
            self.gate.call.check()?;
        } else {
            self.gate.admit()?;
        }
        self.connection.exchange(call, request)
    }

    fn page_path(&self, link: &str) -> Option<String> {
        self.connection.page_path(link)
    }

    fn protects_secrets(&self) -> bool {
        self.connection.protects_secrets()
    }
}

pub(crate) enum Wire {
    Rest(Bounded),
    ShellOverRest(Bounded),
    Ssh(Arc<Ssh>, Gate),
}

impl Wire {
    pub(crate) fn of(
        driver: &ConnectedDriver,
        providers: &Providers,
        gate: &Gate,
    ) -> Result<Self, Failure> {
        let bounded = |connection: &Connection| {
            providers.configure_connection(connection);
            Bounded {
                connection: connection.clone(),
                gate: gate.clone(),
            }
        };
        match driver {
            ConnectedDriver::Archive(_) => {
                Err(Failure::invalid("an archive driver has no raw operations"))
            }
            ConnectedDriver::Rest(connection) => Ok(Self::Rest(bounded(connection))),
            ConnectedDriver::Tmsh(connection) => {
                if let Some(ssh) = connection.ssh_carrier() {
                    providers.configure_connection(connection);
                    return Ok(Self::Ssh(ssh.clone(), gate.clone()));
                }
                let origin = connection.shell_rest_origin().ok_or_else(|| {
                    Failure::invalid("raw tmsh requires an SSH or shell-over-REST connection")
                })?;
                if connection.account() != origin.account()
                    || connection.authority() != origin.authority()
                {
                    return Err(Failure::invalid(
                        "raw tmsh must keep the account and authority of its REST origin",
                    ));
                }
                Ok(Self::ShellOverRest(bounded(origin)))
            }
        }
    }
}

/// Opens the typed raw reads of a driver. They send nothing more after the call ends.
///
/// # Errors
/// The driver has no raw reads, or the identity of the appliance failed.
pub fn session(
    driver: &ConnectedDriver,
    providers: &Providers,
    gate: &Gate,
) -> Result<Session, Failure> {
    Ok(match Wire::of(driver, providers, gate)? {
        Wire::Rest(transport) => Session::over(transport)?,
        Wire::ShellOverRest(transport) => Session::over_shell(transport)?,
        Wire::Ssh(ssh, gate) => Session::over_ssh(ssh, gate.call),
    })
}

/// Carries raw tmsh changes over a native driver.
#[derive(Debug)]
pub enum RawChanges {
    Rest(Box<RestWriter>),
    Ssh(SshWriter),
}

impl RawChanges {
    /// Opens the carrier. It sends nothing more after the call ends.
    ///
    /// # Errors
    /// The driver is not a tmsh driver, or the identity of the appliance failed.
    pub fn open(
        driver: &ConnectedDriver,
        providers: &Providers,
        gate: &Gate,
    ) -> Result<Self, Failure> {
        match Wire::of(driver, providers, gate)? {
            Wire::Rest(_) => Err(Failure::invalid("a tmsh change requires a tmsh driver")),
            Wire::ShellOverRest(transport) => {
                Ok(Self::Rest(Box::new(RestWriter::over(transport)?)))
            }
            Wire::Ssh(ssh, gate) => Ok(Self::Ssh(SshWriter::provided(ssh, gate))),
        }
    }
}

impl ChangeTransport for RawChanges {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        match self {
            Self::Rest(writer) => writer.apply(change),
            Self::Ssh(writer) => writer.apply(change),
        }
    }
}
