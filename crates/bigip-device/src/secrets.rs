// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#![expect(
    deprecated,
    reason = "the deprecated typed writes stay for one minor version, for their callers"
)]
//! Writes one secret to a field of an object that exists.
//!
//! The caller gives a [`SecretToken`]. The driver has the
//! [`SecretResolver`](bigip_secrets::SecretResolver), and it gets the value
//! immediately before it sends the change. Then this reads the field again, and
//! makes sure that the device encrypted the value.
//!
//! ```no_run
//! use bigip_device::{api::Api, appliance::Appliance, secrets::SecretField};
//! use bigip_device::transport::{Access, Authentication, Client, Options};
//! use bigip_model::secret::SecretToken;
//! use bigip_secrets::EnvSecretResolver;
//!
//! # let password = "";
//! let client = Client::new(
//!     "bigip.shop.example:443",
//!     Authentication::Basic { user: "deploy", password },
//!     &Options { access: Access::ReadWrite, ..Options::default() },
//! )?;
//! let device = Appliance::connect(Api::new(client).with_secrets(EnvSecretResolver::new()))?;
//! let field = SecretField::new("ltm monitor http".parse()?, "/Common/probe", "password")?;
//! // The value is in the environment variable CHECKOUT_PROBE.
//! device.write_secret(&field, &SecretToken::new("checkout-probe")?)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Over SSH, [`Writer::write_secret`] does the same through tmsh.

use std::{error::Error, fmt};

use bigip_model::secret::{SecretToken, is_secret_field};
use bigip_secrets::SecretError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    api::{self, Change, Class},
    appliance::Appliance,
    http::HeaderMap,
    managed::{
        ReadError, TmshTransport,
        tmsh::{ChangeError, ChangeTransport, Command, Component, Query, Verb, Writer},
    },
    routes::bind_uncatalogued,
    transport::{Delivery, Transport},
};

/// A field for a secret in an object that exists.
#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(try_from = "Parts")]
pub struct SecretField {
    component: Component,
    object: String,
    field: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Parts {
    component: Component,
    object: String,
    field: String,
}

impl TryFrom<Parts> for SecretField {
    type Error = SecretFieldError;

    fn try_from(parts: Parts) -> Result<Self, Self::Error> {
        Self::new(parts.component, parts.object, parts.field)
    }
}

/// The field cannot contain a secret, or the name is not for one object.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum SecretFieldError {
    /// A device shows the value of such a field, and puts it in its logs.
    #[error("{0:?} is not a field for a secret")]
    Field(String),
    /// The name is empty, or it has a character of a pattern.
    #[error("{0:?} is not the name of one object")]
    Object(String),
}

impl SecretField {
    /// Selects a field, such as `password` of the `ltm monitor http` with the
    /// name `/Common/probe`.
    ///
    /// The name of the field can be as in REST, `apiPassword`, or as in tmsh,
    /// `api-password`.
    ///
    /// # Errors
    /// Returns an error if the field is not for a secret, or if the name is not
    /// for one object.
    pub fn new(
        component: Component,
        object: impl Into<String>,
        field: impl Into<String>,
    ) -> Result<Self, SecretFieldError> {
        let (object, field) = (object.into(), field.into());
        let is_word = field
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        if !is_word || !is_secret_field(&field) {
            return Err(SecretFieldError::Field(field));
        }
        if object.is_empty() || object == "all" || object.contains(['*', '?', '[', ']']) {
            return Err(SecretFieldError::Object(object));
        }
        Ok(Self {
            component,
            object,
            field,
        })
    }

    #[must_use]
    pub fn component(&self) -> &Component {
        &self.component
    }

    #[must_use]
    pub fn object(&self) -> &str {
        &self.object
    }

    #[must_use]
    pub fn field(&self) -> &str {
        &self.field
    }

    /// Returns the name of the field in REST, such as `apiPassword`.
    fn rest_name(&self) -> String {
        let mut parts = self.field.split('-');
        let mut name = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let (first, rest) = part.split_at(part.len().min(1));
            name += &first.to_ascii_uppercase();
            name += rest;
        }
        name
    }

    /// Returns the name of the field in tmsh, such as `api-password`.
    fn tmsh_name(&self) -> String {
        let mut name = String::with_capacity(self.field.len() + 2);
        for character in self.field.chars() {
            if character.is_ascii_uppercase() {
                name.push('-');
            }
            name.push(character.to_ascii_lowercase());
        }
        name
    }
}

impl fmt::Display for SecretField {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            component,
            object,
            field,
        } = self;
        write!(formatter, "{field} of {component} {object}")
    }
}

/// How the device shows the field after the write.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SecretState {
    /// The device shows text that it encrypted with its master key.
    Encrypted,
    /// The device accepted the change, but it does not show the field. Some
    /// objects never show it, and some roles see only `****`. REST also ignores
    /// a field that the object does not have, so examine the name of the field.
    NotShown,
}

/// A secret was not written, or the write is not confirmed. No message contains
/// the value.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SecretWriteError {
    /// The write failed. The delivery shows how far it came.
    #[error("cannot write the secret to {field}")]
    Failed {
        field: SecretField,
        delivery: Delivery,
        #[source]
        cause: Box<dyn Error + Send + Sync>,
    },
    /// The device accepted the value, but the read after the write failed.
    #[error("the secret is in {field}, but the read after the write failed")]
    Unconfirmed {
        field: SecretField,
        #[source]
        cause: Box<dyn Error + Send + Sync>,
    },
    /// Each user who can read the object can read the secret. Remove the value,
    /// and replace the secret at its source.
    #[error("the device did not encrypt {0}")]
    NotEncrypted(SecretField),
}

impl SecretWriteError {
    /// Returns how far the write came.
    #[must_use]
    pub fn delivery(&self) -> Delivery {
        match self {
            Self::Failed { delivery, .. } => *delivery,
            Self::Unconfirmed { .. } | Self::NotEncrypted(_) => Delivery::Answered,
        }
    }

    /// Returns the code that every language binding gives. If the driver could
    /// not get the value, this is the [reason](SecretError::reason) for that.
    #[must_use]
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Failed {
                delivery, cause, ..
            } => match (secret_error(&**cause), delivery) {
                (Some(error), _) => error.reason(),
                (None, Delivery::NotSent) => "not_written",
                (None, Delivery::Answered) => "refused",
                (None, Delivery::MaybeDelivered) => "uncertain",
            },
            Self::Unconfirmed { .. } => "unconfirmed",
            Self::NotEncrypted(_) => "not_encrypted",
        }
    }

    /// Returns the class of the response, if the appliance answered over REST.
    #[must_use]
    pub fn class(&self) -> Option<Class> {
        match self {
            Self::Failed { cause, .. } | Self::Unconfirmed { cause, .. } => {
                cause.downcast_ref::<api::Error>()?.class()
            }
            Self::NotEncrypted(_) => None,
        }
    }

    fn failed(
        field: &SecretField,
        delivery: Delivery,
        cause: impl Into<Box<dyn Error + Send + Sync>>,
    ) -> Self {
        Self::Failed {
            field: field.clone(),
            delivery,
            cause: cause.into(),
        }
    }

    fn not_sent(field: &SecretField, cause: impl Into<Box<dyn Error + Send + Sync>>) -> Self {
        Self::failed(field, Delivery::NotSent, cause)
    }

    fn unconfirmed(field: &SecretField, cause: impl Into<Box<dyn Error + Send + Sync>>) -> Self {
        Self::Unconfirmed {
            field: field.clone(),
            cause: cause.into(),
        }
    }
}

/// Finds the error of the resolver in the causes of an error.
fn secret_error<'a>(error: &'a (dyn Error + 'static)) -> Option<&'a SecretError> {
    if let Some(api::Error::Secret(error)) = error.downcast_ref() {
        return Some(error);
    }
    error
        .downcast_ref()
        .or_else(|| secret_error(error.source()?))
}

/// Finds the state of the field from each text that the device shows for it.
fn state<'a>(
    field: &SecretField,
    shown: impl IntoIterator<Item = &'a str>,
) -> Result<SecretState, SecretWriteError> {
    let mut state = SecretState::NotShown;
    for text in shown {
        match text {
            "" | "none" => {}
            // The role of the account cannot see the encrypted text.
            text if text.bytes().all(|byte| byte == b'*') => {}
            text if text.starts_with("$M$") => state = SecretState::Encrypted,
            _ => return Err(SecretWriteError::NotEncrypted(field.clone())),
        }
    }
    Ok(state)
}

impl<T: Transport> Appliance<T> {
    /// Writes a secret to one field, and makes sure that the device encrypted
    /// it.
    ///
    /// Only the driver gets the value. Give it a resolver with
    /// [`Api::with_secrets`](crate::api::Api::with_secrets). The same device
    /// must answer before and after the write.
    ///
    /// This does not save the configuration.
    ///
    /// # Errors
    /// Returns an error if the object does not exist, the resolver has no value,
    /// the device refuses the change, or the field is not encrypted after it.
    #[deprecated(
        since = "0.2.0",
        note = "set the field to a token in a transaction: `tx.secret(key, path, token)`"
    )]
    pub fn write_secret(
        &self,
        field: &SecretField,
        token: &SecretToken,
    ) -> Result<SecretState, SecretWriteError> {
        let component = field.component.as_str().replace(' ', "/");
        let endpoint = bind_uncatalogued(
            &format!("/mgmt/tm/{component}/{{object}}"),
            &[&field.object],
        )
        .map_err(|error| SecretWriteError::not_sent(field, error))?;
        let read = || -> Result<Value, api::Error> {
            let object = self.api().read(&endpoint)?.into_body();
            if [&object["fullPath"], &object["name"]]
                .iter()
                .all(|name| **name != *field.object)
            {
                return Err(api::Error::response("it is for a different object"));
            }
            Ok(object)
        };
        self.verify_device(&field.object)
            .map_err(|error| SecretWriteError::not_sent(field, error))?;
        read().map_err(|error| SecretWriteError::not_sent(field, error))?;

        let name = field.rest_name();
        let change = json!({ (name.as_str()): token });
        self.api()
            .change(&endpoint, Change::Modify(&change), HeaderMap::new())
            .map_err(|error| SecretWriteError::failed(field, error.delivery(), error))?;

        let object = read().map_err(|error| SecretWriteError::unconfirmed(field, error))?;
        self.verify_device(&field.object)
            .map_err(|error| SecretWriteError::unconfirmed(field, error))?;
        // Some objects show the encrypted text in a field of its own.
        let encrypted = format!("{name}Encrypted");
        state(
            field,
            [&object[name], &object[encrypted]]
                .into_iter()
                .filter_map(Value::as_str),
        )
    }
}

impl<T: ChangeTransport + TmshTransport> Writer<T> {
    /// Writes a secret to one field, and makes sure that the device encrypted
    /// it.
    ///
    /// Only the writer gets the value. Give it a resolver with
    /// [`Writer::with_secrets`]. Over SSH, the value goes to the standard input
    /// of tmsh. The REST utility that runs a shell refuses it.
    ///
    /// This does not save the configuration.
    ///
    /// # Errors
    /// Returns an error if the object does not exist, the resolver has no value,
    /// the device refuses the change, or the field is not encrypted after it.
    #[deprecated(
        since = "0.2.0",
        note = "set the field to a token in a transaction: `tx.secret(key, path, token)`"
    )]
    pub fn write_secret(
        &self,
        field: &SecretField,
        token: &SecretToken,
    ) -> Result<SecretState, SecretWriteError> {
        let query = Query::list(field.component.clone()).named(&field.object);
        let read = || -> Result<Vec<(String, String)>, ReadError> {
            let output = self.read(&query)?;
            match output.entries.as_deref() {
                Some([entry]) => Ok(entry.settings().collect()),
                _ => Err(ReadError::invalid("tmsh output", "it is not one object")),
            }
        };
        read().map_err(|error| SecretWriteError::not_sent(field, error))?;

        let name = field.tmsh_name();
        let command = Command::new(Verb::Modify, field.component.clone())
            .named(&field.object)
            .argument(name.as_str());
        // The device puts the value of an unknown option in its logs. A command
        // without a value changes nothing, and its error tells if the option
        // exists.
        let known = format!("\"{name}\" requires a value");
        match self.run(&command) {
            Err(ChangeError::Refused { message, .. }) if message.contains(&known) => {}
            Err(error) => return Err(SecretWriteError::not_sent(field, error)),
            Ok(_) => {
                let error =
                    ReadError::invalid("tmsh output", "it has no error for a missing value");
                return Err(SecretWriteError::not_sent(field, error));
            }
        }
        self.run(&command.argument(token.clone()))
            .map_err(|error| SecretWriteError::failed(field, error.delivery(), error))?;

        let settings = read().map_err(|error| SecretWriteError::unconfirmed(field, error))?;
        let encrypted = format!("{name}-encrypted");
        state(
            field,
            settings
                .iter()
                .filter(|(key, _)| *key == name || *key == encrypted)
                .map(|(_, value)| value.trim_matches('"')),
        )
    }
}
