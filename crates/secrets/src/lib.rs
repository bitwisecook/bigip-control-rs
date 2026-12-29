// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Gets the value of a secret immediately before a driver sends it.
//!
//! Everything above the driver uses a [token](bigip_call::secret), which says
//! *which* secret a field uses. Only the driver has a [`SecretResolver`], and
//! only the driver gets the value.
//!
//! These resolvers are ready to use:
//!
//! | Resolver | Where it looks for `checkout-probe` |
//! |---|---|
//! | [`EnvSecretResolver`] | The environment variable `CHECKOUT_PROBE` |
//! | [`DotEnvSecretResolver`] | `CHECKOUT_PROBE` in a `.env` file |
//! | [`KeyValueSecretResolver`] | The line `checkout-probe=` in a file |
//! | [`ArgumentSecretResolver`] | `--secret checkout-probe=` in the arguments of the program |
//! | [`ChainSecretResolver`] | Other resolvers, in order |
//!
//! For a store such as Vault, write a resolver with the client of that store:
//!
//! ```
//! use bigip_call::secret::{SecretLookup, SecretToken};
//! use bigip_secrets::{ResolverError, SecretResolver, SecretValue, resolve};
//!
//! struct VaultSecretResolver {
//!     address: String,
//! }
//!
//! # fn read_vault(_: &str, _: &str) -> Result<Option<String>, std::io::Error> { Ok(Some("example".into())) }
//! impl SecretResolver for VaultSecretResolver {
//!     fn resolve(&self, lookup: &SecretLookup) -> Result<Option<SecretValue>, ResolverError> {
//!         let found = read_vault(&self.address, &lookup.location)?;
//!         Ok(found.map(SecretValue::from))
//!     }
//! }
//!
//! let vault = VaultSecretResolver { address: "https://vault.shop.example:8200".into() };
//! let token = SecretToken::at("vault", "kv/shop/probe#password")?;
//! let password = resolve(&vault, &token)?;
//! assert_eq!(password.reveal(), b"example");
//! assert_eq!(format!("{password:?}"), "SecretValue(hidden)");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! An agent that serves more than one application also has a [`SecretAgent`],
//! which adds a map of names and permissions in front of its resolvers.

use std::{error::Error, fmt, str::Utf8Error};

use bigip_call::secret::{Refusal, SecretLookup, SecretToken};
use zeroize::Zeroizing;

mod agent;
mod local;
mod supplied;

pub use agent::SecretAgent;
pub use local::{
    ArgumentError, ArgumentSecretResolver, ChainSecretResolver, DotEnvSecretResolver,
    EnvSecretResolver, KeyValueSecretResolver,
};
pub use supplied::SuppliedSecrets;
/// Clears memory that held a value: for a driver that puts one in a request.
pub use zeroize;

/// The value of one secret.
///
/// The memory is overwritten when you drop the value. The value cannot be
/// printed, compared, copied or saved as JSON. A copy that you make from
/// [`SecretValue::reveal`] does not have this protection.
pub struct SecretValue(Zeroizing<Vec<u8>>);

impl SecretValue {
    /// Returns the bytes of the secret.
    #[must_use]
    pub fn reveal(&self) -> &[u8] {
        &self.0
    }

    /// Returns the secret as text.
    ///
    /// # Errors
    /// Returns an error if the bytes are not UTF-8. The error does not contain
    /// them.
    pub fn reveal_text(&self) -> Result<&str, Utf8Error> {
        std::str::from_utf8(&self.0)
    }
}

/// Takes the memory of the text, and makes no copy.
impl From<String> for SecretValue {
    fn from(text: String) -> Self {
        text.into_bytes().into()
    }
}

/// Takes the memory of the bytes, and makes no copy.
impl From<Vec<u8>> for SecretValue {
    fn from(bytes: Vec<u8>) -> Self {
        Self(Zeroizing::new(bytes))
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretValue(hidden)")
    }
}

/// An error from a resolver.
pub type ResolverError = Box<dyn Error + Send + Sync>;

/// Gets secrets from one place, such as a store or a file.
///
/// Implement this for your store, and give it to a driver. A function that takes
/// a [`SecretLookup`] is also a resolver.
///
/// The driver calls it one time for each token in a change, immediately before
/// it sends the change. The call can block, so give it a timeout.
pub trait SecretResolver: Send + Sync {
    /// Returns the value, or `None` if this place does not have the secret.
    ///
    /// # Errors
    /// Returns an error if the place cannot answer. Make sure that the error
    /// does not contain a value.
    fn resolve(&self, lookup: &SecretLookup) -> Result<Option<SecretValue>, ResolverError>;
}

impl<F> SecretResolver for F
where
    F: Fn(&SecretLookup) -> Result<Option<SecretValue>, ResolverError> + Send + Sync,
{
    fn resolve(&self, lookup: &SecretLookup) -> Result<Option<SecretValue>, ResolverError> {
        self(lookup)
    }
}

/// A resolver cannot supply a secret. No message contains a value, and `Debug`
/// does not show the cause of `Failed`.
#[derive(thiserror::Error)]
#[non_exhaustive]
pub enum SecretError {
    /// The map of the agent does not permit the lookup.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// The driver has no resolver, or the agent has none for the kind of the
    /// source.
    #[error("{token} needs a secret resolver{}", for_kind(kind.as_deref()))]
    NoResolver {
        /// The kind in the map of an agent.
        kind: Option<String>,
        /// The token in the change.
        token: SecretToken,
    },
    /// The place does not have the secret.
    #[error("the secret resolver does not have {0}")]
    NotFound(SecretToken),
    /// The resolver failed.
    ///
    /// The message does not contain the cause, because the cause can repeat a
    /// part of the answer from the store. Do not put the cause in a journal.
    #[error("the secret resolver failed for {token}")]
    Failed {
        /// The token in the change.
        token: SecretToken,
        /// The error from the resolver.
        cause: ResolverError,
    },
    /// The value is empty, is not text or starts with `$M$`. BIG-IP reads empty
    /// text as no password, and `$M$` as a value that it encrypted.
    #[error("the value for {0} is empty, is not text or starts with $M$")]
    Value(SecretToken),
}

impl fmt::Debug for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refusal) => f.debug_tuple("Refused").field(refusal).finish(),
            Self::NoResolver { kind, token } => f
                .debug_struct("NoResolver")
                .field("kind", kind)
                .field("token", token)
                .finish(),
            Self::NotFound(token) => f.debug_tuple("NotFound").field(token).finish(),
            // The cause can repeat a part of the answer from the store.
            Self::Failed { token, .. } => f
                .debug_struct("Failed")
                .field("token", token)
                .field("cause", &format_args!("hidden"))
                .finish(),
            Self::Value(token) => f.debug_tuple("Value").field(token).finish(),
        }
    }
}

impl SecretError {
    /// Returns the code that every language binding gives.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::Refused(refusal) => refusal.reason(),
            Self::NoResolver { .. } => "no_resolver",
            Self::NotFound(_) => "not_found",
            Self::Failed { .. } => "resolver_failed",
            Self::Value(_) => "invalid_value",
        }
    }
}

fn for_kind(kind: Option<&str>) -> String {
    kind.map_or_else(String::new, |kind| format!(" for the kind {kind}"))
}

/// Gets the value of a token, and refuses a value that BIG-IP would not read as
/// a secret.
///
/// A driver calls this. Drop the value immediately after the request.
///
/// # Errors
/// Returns an error if the resolver does not give a value that is permitted.
pub fn resolve(
    resolver: &dyn SecretResolver,
    token: &SecretToken,
) -> Result<SecretValue, SecretError> {
    checked(resolver.resolve(&SecretLookup::from(token)), token)
}

fn checked(
    found: Result<Option<SecretValue>, ResolverError>,
    token: &SecretToken,
) -> Result<SecretValue, SecretError> {
    let value = match found {
        Ok(Some(value)) => value,
        Ok(None) => return Err(SecretError::NotFound(token.clone())),
        // An agent is also a resolver, and its error already has a reason.
        Err(cause) => {
            return Err(cause.downcast::<SecretError>().map_or_else(
                |cause| SecretError::Failed {
                    token: token.clone(),
                    cause,
                },
                |error| *error,
            ));
        }
    };
    if value.reveal().is_empty()
        || value.reveal().starts_with(b"$M$")
        || value.reveal_text().is_err()
    {
        return Err(SecretError::Value(token.clone()));
    }
    Ok(value)
}
/// The passphrase of a UCS as one quoted word, for a command of tmsh or for
/// an option of iControl REST. The device reads the text of such an option
/// again as a command, so a bare value with a space becomes a second option.
///
/// `None` for a passphrase that the device cannot take or could read as
/// something else, as [`UCS_PASSPHRASE`] says. BIG-IP 21.1.0.4 refuses the
/// other characters and 257 characters, over REST and tmsh.
#[must_use]
pub fn ucs_passphrase(text: &str) -> Option<Zeroizing<String>> {
    let known = |byte: u8| byte.is_ascii_alphanumeric() || b" !#%()*+,-.=?@^_".contains(&byte);
    let good = (1..=256).contains(&text.len()) && text.trim() == text && text.bytes().all(known);
    good.then(|| Zeroizing::new(format!("\"{text}\"")))
}

/// Why [`ucs_passphrase`] gives nothing. It does not have the value.
pub const UCS_PASSPHRASE: &str = "the passphrase of a UCS has 1 to 256 characters: ASCII letters, digits, spaces and ! # % ( ) * + , - . = ? @ ^ _, with no space at the start or the end";
