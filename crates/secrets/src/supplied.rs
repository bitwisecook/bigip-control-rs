// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Values that a host supplies in memory for one call, such as a Terraform
//! ephemeral value or an Ansible Vault value.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use bigip_call::secret::{FormatError, SecretLookup, SecretToken};

use crate::{ResolverError, SecretResolver, SecretValue};

type Found = Result<Option<SecretValue>, ResolverError>;

static INSTANCES: AtomicU64 = AtomicU64::new(1);

/// A resolver for values that the host supplies in memory.
///
/// [`SuppliedSecrets::supply`] keeps a value and gives the token for the
/// draft. The value stays in this process: it never goes into a file, a
/// preview, a view or the journal. Each instance has its own source, so it
/// never resolves the token of another instance, and a remote worker cannot
/// resume a run with it. Make one for each call, and drop it after the call:
/// the memory of each value is overwritten.
///
/// The host gives each value a version. The planner writes the secret again
/// when the version changes, because the device does not return a secret to
/// compare.
///
/// ```
/// use bigip_secrets::{SecretResolver, SuppliedSecrets};
/// use bigip_call::secret::SecretLookup;
///
/// let supplied = SuppliedSecrets::new();
/// let token = supplied.supply("dummy-only".to_owned().into(), "1").unwrap();
/// let value = supplied.resolve(&SecretLookup::from(&token)).unwrap().unwrap();
/// assert_eq!(value.reveal(), b"dummy-only");
/// ```
pub struct SuppliedSecrets {
    source: String,
    next: AtomicU64,
    values: Mutex<BTreeMap<String, (SecretValue, String)>>,
}

impl SuppliedSecrets {
    /// A resolver with no values yet, and a source of its own.
    #[must_use]
    pub fn new() -> Self {
        Self {
            source: format!("supplied-{}", INSTANCES.fetch_add(1, Ordering::Relaxed)),
            next: AtomicU64::new(1),
            values: Mutex::new(BTreeMap::new()),
        }
    }

    /// Keeps a value with the version that the host set, and gives the token
    /// for the draft.
    ///
    /// # Errors
    /// Returns an error if the version is empty, too long or has a character
    /// that a token does not permit.
    pub fn supply(&self, value: SecretValue, version: &str) -> Result<SecretToken, FormatError> {
        let name = format!("value-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let token = SecretToken::at(&self.source, &name)?.with_version(version)?;
        self.values
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name, (value, version.to_owned()));
        Ok(token)
    }

    /// Forgets the value of a token, and overwrites its memory.
    pub fn forget(&self, token: &SecretToken) {
        if token.source() == Some(self.source.as_str()) {
            self.values
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(token.reference());
        }
    }

    /// The number of values that it keeps.
    #[must_use]
    pub fn len(&self) -> usize {
        self.values
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Whether it keeps no value.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for SuppliedSecrets {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for SuppliedSecrets {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SuppliedSecrets")
            .field("source", &self.source)
            .field("values", &self.len())
            .finish_non_exhaustive()
    }
}

impl SecretResolver for SuppliedSecrets {
    /// Gives the value of a token of this instance, at the version that the
    /// host set. A token of another source, or of another version, is not
    /// here.
    fn resolve(&self, lookup: &SecretLookup) -> Found {
        if lookup.source != self.source {
            return Ok(None);
        }
        let values = self.values.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(values
            .get(&lookup.location)
            .filter(|(_, version)| lookup.version.as_deref().is_none_or(|v| v == version))
            .map(|(value, _)| SecretValue::from(value.reveal().to_vec())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChainSecretResolver, SecretError, resolve};

    fn value(text: &str) -> SecretValue {
        text.to_owned().into()
    }

    #[test]
    fn a_supplied_value_resolves_only_through_its_own_token() {
        let supplied = SuppliedSecrets::new();
        let token = supplied.supply(value("dummy-one"), "7").unwrap();
        assert_eq!(token.version(), Some("7"));
        assert_eq!(resolve(&supplied, &token).unwrap().reveal(), b"dummy-one");
        // The token holds no value, so the draft and the journal can keep it.
        let json = serde_json::to_string(&token).unwrap();
        assert!(!json.contains("dummy-one"), "{json}");
        // Another instance has another source.
        let other = SuppliedSecrets::new();
        assert!(matches!(
            resolve(&other, &token),
            Err(SecretError::NotFound(_))
        ));
        // Another version is not here.
        let older = token.clone().with_version("6").unwrap();
        assert!(matches!(
            resolve(&supplied, &older),
            Err(SecretError::NotFound(_))
        ));
    }

    #[test]
    fn a_forgotten_or_dropped_value_is_gone() {
        let supplied = SuppliedSecrets::new();
        let first = supplied.supply(value("dummy-a"), "1").unwrap();
        let second = supplied.supply(value("dummy-b"), "1").unwrap();
        assert_ne!(first, second);
        assert_eq!(supplied.len(), 2);
        supplied.forget(&first);
        assert!(matches!(
            resolve(&supplied, &first),
            Err(SecretError::NotFound(_))
        ));
        assert_eq!(resolve(&supplied, &second).unwrap().reveal(), b"dummy-b");
        let debug = format!("{supplied:?}");
        assert!(!debug.contains("dummy"), "{debug}");
        drop(supplied);
    }

    #[test]
    fn a_chain_asks_the_supplied_values_first_and_then_the_store() {
        let supplied = SuppliedSecrets::new();
        let token = supplied.supply(value("dummy-host"), "1").unwrap();
        let store = |lookup: &SecretLookup| -> Found {
            Ok((lookup.location == "app-password").then(|| value("dummy-store")))
        };
        let chain = ChainSecretResolver::new().then(supplied).then(store);
        assert_eq!(resolve(&chain, &token).unwrap().reveal(), b"dummy-host");
        let stored = SecretToken::new("app-password").unwrap();
        assert_eq!(resolve(&chain, &stored).unwrap().reveal(), b"dummy-store");
    }
}
