// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! tmsh through the REST utility that runs a shell command.
//!
//! The answer has no exit status, so the command adds it to the output.

use super::{
    Change, ChangeError, ChangeTransport, ReadError, TmshList, TmshTransport,
    change::{MAX_SCRIPT, with_input},
};
use crate::{
    api::{Api, Error},
    appliance::Appliance,
    transport::{Delivery, Transport},
};

const TRAILER: &str = "__tcl_lsp_tmsh_status=";

/// Returns the text for the double quotes of the utility.
fn script(command: &str) -> String {
    let command = command.replace('\\', r"\\").replace('"', r#"\""#);
    format!(
        "if {command} 2>&1; then printf '\\n{TRAILER}ok\\n'; else printf '\\n{TRAILER}failed\\n'; fi"
    )
}

/// Separates the output from the trailer. An output without one is incomplete.
fn finished(result: &str) -> Result<Result<&str, String>, Error> {
    let (output, status) = result
        .rsplit_once(&format!("\n{TRAILER}"))
        .ok_or_else(|| Error::response("tmsh command exit status is missing"))?;
    match status.trim_end() {
        "ok" => Ok(Ok(output)),
        "failed" => Ok(Err(output.trim().chars().take(512).collect())),
        _ => Err(Error::response("tmsh command status trailer is malformed")),
    }
}

impl<T: Transport> TmshTransport for Api<T> {
    fn list(&self, request: &TmshList) -> Result<String, ReadError> {
        let result = self.read_with_shell(&script(request.shell_command()))?;
        finished(&result)?
            .map(str::to_owned)
            .map_err(ReadError::TmshRefused)
    }
}

impl<T: Transport> TmshTransport for Appliance<T> {
    fn list(&self, request: &TmshList) -> Result<String, ReadError> {
        self.api().list(request)
    }
}

impl<T: Transport> ChangeTransport for Api<T> {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        if change.has_secret() {
            return Err(change.not_sent(ReadError::invalid(
                "tmsh change",
                "it has a secret, which the process list of the device would show. Use SSH",
            )));
        }
        let command = match change.input() {
            None => change.shell_command().to_owned(),
            Some(input) => with_input(change.shell_command(), input),
        };
        let script = script(&command);
        if script.len() > MAX_SCRIPT {
            return Err(change.not_sent(ReadError::invalid(
                "tmsh change",
                "it is too large for the REST utility, so use SSH",
            )));
        }
        let uncertain = |error: Error| change.uncertain(error.into());
        match self.change_with_shell(&script) {
            Ok(result) => match finished(&result).map_err(uncertain)? {
                Ok(output) => Ok(output.into()),
                Err(message) => Err(change.refused(message)),
            },
            Err(error) if error.delivery() == Delivery::NotSent => {
                Err(change.not_sent(error.into()))
            }
            // The service refuses such a request before it starts the shell.
            Err(Error::Appliance(error)) if error.status.is_client_error() => {
                Err(change.refused(error.to_string()))
            }
            Err(error) => Err(uncertain(error)),
        }
    }
}

impl<T: Transport> ChangeTransport for Appliance<T> {
    fn apply(&self, change: &Change) -> Result<String, ChangeError> {
        self.api().apply(change)
    }
}
