// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

use std::sync::Arc;

use bigip_control::{
    Call, Class, Delivery, Problem,
    driver::tmsh::{
        change::{Change, ChangeError, ChangeTransport},
        query::{Output, Query},
    },
    transport::ssh::{Ssh, TmshForms},
};

use crate::adaptor::raw::Gate;

/// The SSH carrier for raw tmsh commands from a binding.
#[derive(Debug)]
pub struct SshWriter {
    connection: Arc<Ssh>,
    gate: Gate,
}

impl SshWriter {
    /// Opens a writer on an SSH carrier that asks a credential provider at login. It sends
    /// nothing more after the call of the gate ends.
    #[must_use]
    pub fn new(connection: Arc<Ssh>, gate: Gate) -> Self {
        Self { connection, gate }
    }

    /// Runs a query through the same SSH carrier.
    /// # Errors
    /// The transport or device refused the read or returned an incomplete reply.
    pub fn read(&self, query: &Query) -> Result<Output, Problem> {
        query
            .run(self.gate.call(), self.connection.as_ref())
            .map_err(super::describe_read_failure)
    }
}

impl ChangeTransport for SshWriter {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        let forms = &TmshForms {
            shell_command: change.shell_command(),
            shell_input: change.input(),
            tmsh_command: change.tmsh_command(),
            tmsh_input: change.tmsh_input(),
        };
        let call = Call::within(change.limit());
        self.gate
            .call()
            .check()
            .map_err(|ended| change.not_sent(ended))?;
        let reply = self
            .connection
            .run_prepared_tmsh(&call, forms, &|| self.gate.admit());
        let (tmsh_login, reply) = reply.map_err(|problem| match problem.delivery {
            Delivery::NotSent => change.not_sent(problem),
            _ => change.uncertain(problem),
        })?;
        let refused_input = tmsh_login
            && !String::from_utf8_lossy(&reply.stderr)
                .lines()
                .all(|line| line.is_empty() || line.starts_with("[api-status-warning] "));
        match reply.status {
            Some(0) if !refused_input => Ok(String::from_utf8_lossy(&reply.stdout).into_owned()),
            Some(0 | 1) => Err(change.refused(reply.message())),
            status => Err(change.uncertain(
                Problem::new(
                    Class::Unavailable,
                    "bigip.transport.ssh",
                    status.map_or_else(
                        || "the command gave no exit status".into(),
                        |status| format!("the command gave unexpected exit status {status}"),
                    ),
                )
                .delivered(Delivery::MaybeDelivered),
            )),
        }
    }
}
