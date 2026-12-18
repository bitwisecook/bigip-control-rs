// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The requests of the Declarative API, over the session of the iControl REST
//! driver. Each returns the native reply. A read is sent again after a
//! transport failure; a write is sent once.

use bigip_call::{Call, Class, Problem};
use bigip_driver_rest::{RestDriver, rest_name};
use bigip_transport::{HttpExchange, HttpRequest};
use serde_json::Value;

/// The collection of the applications.
pub const APPLICATIONS: &str = "/mgmt/shared/declarative/app-service";

/// The path of one application, such as `/Common/shop`.
#[must_use]
pub fn application_path(application: &str) -> String {
    format!("{APPLICATIONS}/{}", rest_name(application))
}

/// The Declarative API over one REST session.
#[derive(Debug)]
pub struct DeclaredDriver<E> {
    rest: RestDriver<E>,
}

impl<E: HttpExchange> DeclaredDriver<E> {
    /// A driver over the exchange of the REST session.
    pub fn new(exchange: E) -> Self {
        Self {
            rest: RestDriver::new(exchange),
        }
    }

    /// The REST driver of the session, for the objects of an application.
    pub fn rest(&self) -> &RestDriver<E> {
        &self.rest
    }

    /// Lists the applications.
    ///
    /// # Errors
    /// The problem of the REST driver.
    pub fn list(&self, call: &Call) -> Result<Value, Problem> {
        self.rest.get(call, APPLICATIONS)
    }

    /// Reads one application, or `None` when the device does not find it.
    ///
    /// # Errors
    /// The problem of the REST driver, except `not-found`.
    pub fn read(&self, call: &Call, application: &str) -> Result<Option<Value>, Problem> {
        match self.rest.get(call, &application_path(application)) {
            Ok(reply) => Ok(Some(reply)),
            Err(problem) if problem.class == Class::NotFound => Ok(None),
            Err(problem) => Err(problem),
        }
    }

    /// Creates an application from a declaration.
    ///
    /// # Errors
    /// The problem of the REST driver with its delivery.
    pub fn create(&self, call: &Call, declaration: &Value) -> Result<Value, Problem> {
        self.send(call, "POST", APPLICATIONS, declaration)
    }

    /// Replaces an application with a declaration.
    ///
    /// # Errors
    /// The problem of the REST driver with its delivery.
    pub fn replace(
        &self,
        call: &Call,
        application: &str,
        declaration: &Value,
    ) -> Result<Value, Problem> {
        self.send(call, "PUT", &application_path(application), declaration)
    }

    /// Deletes an application and its objects.
    ///
    /// # Errors
    /// The problem of the REST driver with its delivery.
    pub fn delete(&self, call: &Call, application: &str) -> Result<(), Problem> {
        self.rest
            .send(
                call,
                &HttpRequest::new("DELETE", application_path(application)),
                crate::steps::DELETE.class,
            )
            .map(|_| ())
    }

    /// Sends one native request of a codec step: a method, a path and a body.
    /// A null body sends none.
    ///
    /// # Errors
    /// The problem of the REST driver with its delivery.
    pub fn send(
        &self,
        call: &Call,
        method: &str,
        path: &str,
        body: &Value,
    ) -> Result<Value, Problem> {
        let request = HttpRequest::new(method, path);
        let request = if body.is_null() {
            request
        } else {
            request.json(&body.to_string())
        };
        self.rest.send(call, &request, crate::steps::DEPLOY.class)
    }

    /// Reads one object that an application made, by its REST collection and
    /// full path, with its subcollections. The Declarative API omits a
    /// property that has its default, and some kinds, so a codec reads each
    /// object in doubt here. `None` when the device does not find it.
    ///
    /// # Errors
    /// The problem of the REST driver, except `not-found`.
    pub fn object(
        &self,
        call: &Call,
        collection: &str,
        full_path: &str,
    ) -> Result<Option<Value>, Problem> {
        let path = format!(
            "{collection}/{}?expandSubcollections=true",
            rest_name(full_path)
        );
        match self.rest.get(call, &path) {
            Ok(reply) => Ok(Some(reply)),
            Err(problem) if problem.class == Class::NotFound => Ok(None),
            Err(problem) => Err(problem),
        }
    }
}
