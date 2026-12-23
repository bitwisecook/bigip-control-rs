// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The requests of the Declarative API, over the session of the iControl REST
//! driver. Each returns the native reply. A read is sent again after a
//! transport failure; a write is sent once.

use std::sync::Arc;

use bigip_application::declared::{ApplicationPath, Member};
use bigip_call::{Call, Class, Delivery, DeviceIdentity, Problem, RetryClass};
use bigip_driver_rest::{RestDriver, routes::encode_object_name};
use bigip_secrets::SecretResolver;
use bigip_transport::{HttpExchange, HttpRequest};
use serde::Deserialize;
use serde_json::Value;

use super::{ObservedResource, steps};

/// The collection of the applications.
pub(super) const APPLICATIONS: &str = "/mgmt/shared/declarative/app-service";

/// The path of one application, such as `/Common/shop`.
#[must_use]
pub(super) fn application_path(application: &str) -> String {
    format!("{APPLICATIONS}/{}", encode_object_name(application))
}

pub(super) fn member_collection(member: &Member) -> String {
    member
        .kind
        .replacen("tm:", "/mgmt/tm/", 1)
        .replace(':', "/")
}

/// Decodes the REST collection of declared applications into their full paths.
///
/// # Errors
/// Returns an error if an entry lacks a name or partition.
pub fn application_paths(reply: &Value) -> Result<Vec<String>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Entry {
        name: String,
        partition: String,
    }

    Ok(Vec::<Entry>::deserialize(reply)?
        .into_iter()
        .map(|entry| {
            if entry.name.starts_with('/') {
                entry.name
            } else {
                format!("/{}/{}", entry.partition, entry.name)
            }
        })
        .collect())
}

/// The message for a write that the service could not pass to mcpd. On
/// 21.1.0.4 the service then answers 500 to each update and delete until it
/// restarts, and a refusal of a declaration is a 400 or a 422.
pub(super) const LOST_MCPD: &str = "the Declarative API service lost its connection to mcpd, \
     and the declared service on the device may need a restart";

/// Names a lost connection to mcpd. The driver calls this before it removes
/// the native text of an exchange with a secret.
fn diagnose(problem: &mut Problem) {
    if problem.native.status == Some(500)
        && problem.retry_class != Some(RetryClass::Read)
        && problem
            .native
            .text
            .as_deref()
            .is_some_and(|text| text.contains("write: broken pipe"))
    {
        LOST_MCPD.clone_into(&mut problem.message);
    }
}

/// The Declarative API over one REST session.
#[derive(Debug)]
pub(super) struct Requests<E> {
    rest: RestDriver<E>,
}

impl<E: HttpExchange> Requests<E> {
    /// The exchange of the REST session.
    pub fn new(exchange: E) -> Self {
        Self {
            rest: RestDriver::new(exchange).with_classifier(diagnose),
        }
    }

    /// Resolves the secret tokens of a body just before its one send.
    pub fn with_secrets(mut self, resolver: Arc<dyn SecretResolver>) -> Self {
        self.rest = self.rest.with_secrets(resolver);
        self
    }

    pub fn applications(&self, call: &Call) -> Result<Vec<String>, Problem> {
        application_paths(&self.rest.get(call, APPLICATIONS)?).map_err(|error| {
            Problem::new(
                Class::Integrity,
                "bigip.rest.reply",
                format!("invalid declared application list: {error}"),
            )
            .delivered(Delivery::Answered)
        })
    }

    pub fn on_same_appliance<T>(
        &self,
        call: &Call,
        expected: Option<&DeviceIdentity>,
        subject: &str,
        read: impl FnOnce() -> Result<T, Problem>,
    ) -> Result<(DeviceIdentity, T), Problem> {
        let before = self.identity(call, expected, subject)?;
        let result = read()?;
        self.rest.verify_appliance(call, &before, subject)?;
        Ok((before, result))
    }

    pub fn identity(
        &self,
        call: &Call,
        expected: Option<&DeviceIdentity>,
        subject: &str,
    ) -> Result<DeviceIdentity, Problem> {
        if let Some(expected) = expected {
            self.rest.verify_appliance(call, expected, subject)?;
            Ok(expected.clone())
        } else {
            self.rest.appliance_identity(call)
        }
    }

    /// Reads one application, or `None` when the device does not find it.
    ///
    /// # Errors
    /// The problem of the REST driver, except `not-found`.
    pub fn read(&self, call: &Call, application: &str) -> Result<Option<Value>, Problem> {
        match self.rest.get(call, &application_path(application)) {
            Ok(reply) => Ok(Some(reply)),
            Err(problem)
                if problem.class == Class::NotFound && !bigip_driver_rest::is_no_kind(&problem) =>
            {
                Ok(None)
            }
            Err(problem) => Err(problem),
        }
    }

    /// Sends one native request of a codec step: a method, a path and a body.
    /// A null body sends none. The value of each secret token goes in the sent
    /// copy only.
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
        if body.is_null() {
            return self.rest.send(call, &request, steps::DEPLOY.class);
        }
        self.rest.send_filled(
            call,
            request,
            body,
            steps::DEPLOY.class,
            &crate::codec::exact::declared,
        )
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
            encode_object_name(full_path)
        );
        match self.rest.get(call, &path) {
            Ok(reply) => Ok(Some(reply)),
            Err(problem) if problem.class == Class::NotFound => Ok(None),
            Err(problem) => Err(problem),
        }
    }

    /// Reads an owned object, falling back to the partition collection when its
    /// individual path does not give a matching representation.
    pub fn member(
        &self,
        call: &Call,
        application: &ApplicationPath,
        member: &Member,
        full_path: &str,
    ) -> Result<Option<ObservedResource>, Problem> {
        let collection = member_collection(member);
        let direct = match self.object(call, &collection, full_path) {
            Ok(reply) => reply.filter(|value| value["fullPath"] == full_path),
            Err(error) if can_fall_back(&error) => None,
            Err(error) => return Err(error),
        };
        let observed = if direct.is_some() {
            direct
        } else {
            let path = format!(
                "{collection}?%24filter=partition%20eq%20{}&expandSubcollections=true",
                encode_object_name(application.partition()),
            );
            match self.rest.collection(call, &path) {
                Ok(items) => items.into_iter().find(|item| item["fullPath"] == full_path),
                Err(error) if can_fall_back(&error) => None,
                Err(error) => return Err(error),
            }
        };
        Ok(observed.and_then(|mut value| {
            Some(ObservedResource {
                kind: member.kind.clone(),
                path: full_path.into(),
                properties: std::mem::take(value.as_object_mut()?),
            })
        }))
    }

    pub fn partition_exists(&self, call: &Call, name: &str) -> Result<bool, Problem> {
        let partitions = self.rest.collection(call, "/mgmt/tm/auth/partition")?;
        Ok(partitions.iter().any(|partition| partition["name"] == name))
    }
}

fn can_fall_back(error: &Problem) -> bool {
    error.delivery == Delivery::Answered
        && !matches!(error.class, Class::Denied | Class::Unauthenticated)
}
