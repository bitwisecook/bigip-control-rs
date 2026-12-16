// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Reads, changes and commands on any catalogued endpoint.

use serde_json::{Map, Value};

use crate::{
    http::{HeaderMap, Method, Response},
    routes::EndpointPath,
    transport::Transport,
};

use super::{Api, Class, Error};

/// One change to a collection or to a resource.
#[derive(Clone, Copy, Debug)]
pub enum Change<'a> {
    /// Adds a resource to a collection.
    Create(&'a Value),
    /// Changes only the fields that the payload contains.
    Modify(&'a Value),
    /// Changes the fields that the payload contains. The other fields get their
    /// default values.
    Replace(&'a Value),
    /// Deletes a resource.
    Delete,
}

/// The answer to a command, for example `run` or `save`.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandResult {
    /// The text that the command wrote. `None` if it wrote nothing.
    pub output: Option<String>,
    pub document: Value,
}

impl<T: Transport> Api<T> {
    /// Reads the JSON document of any endpoint.
    ///
    /// This examines only the status and the error envelope. To compare the kind
    /// and the identity also, use [`Api::object`] or [`Api::collection`].
    ///
    /// # Errors
    /// Returns a transport or appliance error.
    pub fn read(&self, endpoint: &EndpointPath) -> Result<Response<Value>, Error> {
        self.json(
            Method::GET,
            endpoint.as_str(),
            None,
            HeaderMap::new(),
            |_| true,
        )
    }

    /// Changes a resource. The body is null if the appliance sends none, which
    /// is usual after a delete.
    ///
    /// Use `headers` for a precondition such as `If-Match`. The appliance can
    /// ignore it. To add the change to a transaction, use [`Api::enqueue`].
    ///
    /// # Errors
    /// Returns a transport or appliance error. After an exchange error the
    /// result is not known, so read the resource.
    pub fn change(
        &self,
        endpoint: &EndpointPath,
        change: Change<'_>,
        headers: HeaderMap,
    ) -> Result<Response<Value>, Error> {
        let (method, payload) = match change {
            Change::Create(payload) => (Method::POST, Some(payload)),
            Change::Modify(payload) => (Method::PATCH, Some(payload)),
            Change::Replace(payload) => (Method::PUT, Some(payload)),
            Change::Delete => (Method::DELETE, None),
        };
        self.send_change(method, endpoint.as_str(), payload, headers)
    }

    pub(super) fn send_change(
        &self,
        method: Method,
        path: &str,
        payload: Option<&Value>,
        headers: HeaderMap,
    ) -> Result<Response<Value>, Error> {
        let response = self.request(method.clone(), path, payload, "application/json", headers)?;
        if response.status().is_success() && response.body().is_empty() {
            return Ok(response.map(|_| Value::Null));
        }
        Self::checked_json(method, path, response, |_| true)
    }

    /// Runs a tmsh command that has no HTTP method, such as `run`, `save`,
    /// `load`, `install` or `publish`.
    ///
    /// An answer shows that the appliance ran the command. It does not show that
    /// the command was successful, so examine the output or the result.
    ///
    /// # Errors
    /// Returns a transport or appliance error, or an error if the answer is for
    /// a different command.
    pub fn run_command(
        &self,
        endpoint: &EndpointPath,
        command: &str,
        arguments: &Map<String, Value>,
    ) -> Result<CommandResult, Error> {
        let mut payload = arguments.clone();
        payload.insert("command".into(), command.into());
        let document = self
            .json(
                Method::POST,
                endpoint.as_str(),
                Some(&Value::Object(payload)),
                HeaderMap::new(),
                |value| value["command"] == command,
            )?
            .into_body();
        let output = ["/commandResult", "/apiRawValues/apiAnonymous"]
            .into_iter()
            .filter_map(|field| document.pointer(field)?.as_str())
            .find(|text| !text.is_empty())
            .map(str::to_owned);
        Ok(CommandResult { output, document })
    }

    pub(super) fn delete_if_present(&self, path: &str) -> Result<(), Error> {
        match self.send_change(Method::DELETE, path, None, HeaderMap::new()) {
            Err(error) if error.class() != Some(Class::NotFound) => Err(error),
            _ => Ok(()),
        }
    }
}
