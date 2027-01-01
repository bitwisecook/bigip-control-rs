// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The password of an account at the point of login.
//!
//! A connection and a driver never hold a password. They hold a
//! [`CredentialSlot`], and at each login they ask the [`CredentialProvider`]
//! in it for the [`Password`] of one account on one authority. Thus a rotation
//! needs no new connection. A login that is open stays in use for a short time,
//! 60 seconds at most over SSH. The adaptor puts the provider of the program in
//! each slot that has none when it opens.
//!
//! ```
//! use std::sync::Arc;
//! use bigip_call::Call;
//! use bigip_call::credential::{CredentialSlot, Password};
//!
//! let slot = CredentialSlot::default();
//! assert!(slot.resolve(&Call::new(), "bigip.example", "admin").is_err());
//! slot.fill(&(Arc::new(|_: &Call, _: &str, _: &str| Ok(Password::new("pw")))
//!     as Arc<dyn bigip_call::credential::CredentialProvider>));
//! let password = slot.resolve(&Call::new(), "bigip.example", "admin")?;
//! assert_eq!(password.reveal(), "pw");
//! assert_eq!(format!("{password:?}"), "Password(<redacted>)");
//! # Ok::<(), bigip_call::Problem>(())
//! ```

use std::fmt;
use std::sync::{Arc, PoisonError, RwLock, Weak};

use zeroize::Zeroize as _;

use crate::{Call, Class, Problem};

/// The password of one account. Its text form is redacted, it cannot be
/// serialised, and its memory is cleared when it is dropped.
pub struct Password(String);

impl Password {
    /// A password from its text.
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The text, for the one exchange that sends it.
    #[must_use]
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl From<String> for Password {
    fn from(text: String) -> Self {
        Self(text)
    }
}

impl From<&str> for Password {
    fn from(text: &str) -> Self {
        Self(text.to_owned())
    }
}

impl Drop for Password {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(<redacted>)")
    }
}

impl fmt::Display for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// A function of the program that gives the password of an account at each
/// login.
pub trait CredentialProvider: Send + Sync {
    /// The password of `account` on `authority`.
    ///
    /// # Errors
    /// A problem when the provider does not have the password or cannot get
    /// it. The driver gives the problem to the caller as it is.
    fn resolve(&self, call: &Call, authority: &str, account: &str) -> Result<Password, Problem>;
}

impl<F> CredentialProvider for F
where
    F: Fn(&Call, &str, &str) -> Result<Password, Problem> + Send + Sync,
{
    fn resolve(&self, call: &Call, authority: &str, account: &str) -> Result<Password, Problem> {
        self(call, authority, account)
    }
}

/// The place for the provider of a connection. Clones share one place, so the
/// adaptor can fill it after the connection is made.
#[derive(Clone, Default)]
pub struct CredentialSlot(Arc<RwLock<Option<Held>>>);

struct Held {
    provider: Arc<dyn CredentialProvider>,
    /// The adaptors that use the provider. `None` for a provider that the
    /// program gave to the connection itself.
    owners: Option<Vec<Weak<Owner>>>,
}

/// The use of a slot by one open adaptor. Its drop ends the use.
#[derive(Debug, Default)]
pub struct Owner(());

impl Held {
    fn fixed(provider: Arc<dyn CredentialProvider>) -> Self {
        Self {
            provider,
            owners: None,
        }
    }
}

impl CredentialSlot {
    /// A slot with a provider.
    #[must_use]
    pub fn with(provider: Arc<dyn CredentialProvider>) -> Self {
        Self(Arc::new(RwLock::new(Some(Held::fixed(provider)))))
    }

    /// Puts the provider in the slot, in place of the provider that it has.
    pub fn set(&self, provider: Arc<dyn CredentialProvider>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Some(Held::fixed(provider));
    }

    /// Puts the provider in the slot only if it has none. True if it did.
    pub fn fill(&self, provider: &Arc<dyn CredentialProvider>) -> bool {
        let mut slot = self.0.write().unwrap_or_else(PoisonError::into_inner);
        if slot.is_some() {
            return false;
        }
        *slot = Some(Held::fixed(Arc::clone(provider)));
        true
    }

    /// Puts the provider of an adaptor in the slot, for as long as `owner` lives.
    /// A provider that the program gave to the connection stays. The provider
    /// of an adaptor that is closed does not.
    ///
    /// # Errors
    /// `invalid` with `bigip.credentials.shared` if an open adaptor uses the
    /// slot with another provider.
    pub fn claim(
        &self,
        provider: &Arc<dyn CredentialProvider>,
        owner: &Arc<Owner>,
    ) -> Result<(), Problem> {
        let mut slot = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let mut owners = Vec::new();
        if let Some(held) = slot.as_mut() {
            let Some(users) = held.owners.as_mut() else {
                return Ok(());
            };
            users.retain(|user| user.strong_count() > 0);
            if !users.is_empty() && !Arc::ptr_eq(&held.provider, provider) {
                return Err(Problem::new(
                    Class::Invalid,
                    "bigip.credentials.shared",
                    "another open adaptor uses this connection with its own credentials \
                     provider: close that adaptor, or make a new connection",
                ));
            }
            owners = std::mem::take(users);
        }
        owners.push(Arc::downgrade(owner));
        *slot = Some(Held {
            provider: Arc::clone(provider),
            owners: Some(owners),
        });
        Ok(())
    }

    /// True if the slot has a provider.
    #[must_use]
    pub fn is_filled(&self) -> bool {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    /// Asks the provider for the password of `account` on `authority`.
    ///
    /// # Errors
    /// `invalid` with `bigip.credentials.none` when the slot has no provider,
    /// or the problem of the provider.
    pub fn resolve(
        &self,
        call: &Call,
        authority: &str,
        account: &str,
    ) -> Result<Password, Problem> {
        call.check()?;
        let provider = self
            .0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|held| Arc::clone(&held.provider))
            .ok_or_else(|| {
                Problem::new(
                    Class::Invalid,
                    "bigip.credentials.none",
                    format!(
                        "no credentials provider gives the password of {account} on {authority}"
                    ),
                )
                .device(authority)
            })?;
        provider.resolve(call, authority, account)
    }
}

impl fmt::Debug for CredentialSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CredentialSlot")
            .field("filled", &self.is_filled())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(text: &'static str) -> Arc<dyn CredentialProvider> {
        Arc::new(move |_: &Call, _: &str, account: &str| {
            Ok(Password::new(format!("{text}-{account}")))
        })
    }

    #[test]
    fn an_empty_slot_refuses_and_names_the_account() {
        let error = CredentialSlot::default()
            .resolve(&Call::new(), "bigip.example", "admin")
            .unwrap_err();
        assert_eq!(
            (error.class, error.code.as_str()),
            (Class::Invalid, "bigip.credentials.none")
        );
        assert!(error.message.contains("admin"));
    }

    #[test]
    fn fill_keeps_a_provider_that_the_slot_has() {
        let slot = CredentialSlot::with(provider("first"));
        assert!(!slot.fill(&provider("second")));
        let call = Call::new();
        assert_eq!(slot.resolve(&call, "a", "u").unwrap().reveal(), "first-u");
        slot.set(provider("third"));
        assert_eq!(slot.resolve(&call, "a", "u").unwrap().reveal(), "third-u");
    }

    #[test]
    fn an_open_adaptor_keeps_its_provider_and_a_closed_one_does_not() {
        let slot = CredentialSlot::default();
        let password = || slot.resolve(&Call::new(), "a", "u").unwrap();
        let (shared, first, same) = (provider("first"), Arc::default(), Arc::default());
        slot.claim(&shared, &first).unwrap();
        slot.claim(&shared, &same).unwrap();
        drop(first);
        let refused = slot.claim(&provider("second"), &Arc::default());
        assert_eq!(refused.unwrap_err().code, "bigip.credentials.shared");
        assert_eq!(password().reveal(), "first-u");
        drop(same);
        assert_eq!(password().reveal(), "first-u");
        slot.claim(&provider("second"), &Arc::default()).unwrap();
        assert_eq!(password().reveal(), "second-u");

        slot.set(provider("own"));
        slot.claim(&provider("third"), &Arc::default()).unwrap();
        assert_eq!(password().reveal(), "own-u");
    }

    #[test]
    fn clones_share_the_slot() {
        let slot = CredentialSlot::default();
        let other = slot.clone();
        assert!(other.fill(&provider("p")));
        assert!(slot.is_filled());
    }

    #[test]
    fn the_text_forms_have_no_password() {
        let password = Password::new("not-for-a-log");
        assert!(!format!("{password:?} {password}").contains("not-for-a-log"));
    }
}
