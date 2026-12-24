// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The comparison of a certificate with a key.

use bigip_call::{Class, Error, Problem};
use bigip_object::Observation;

use super::sys::{FileSslCert, FileSslKey};

impl FileSslCert<'_> {
    /// Whether the key belongs to the certificate: both have the same public
    /// key.
    ///
    /// # Errors
    /// The source does not give one of the two public keys, or the key has a
    /// passphrase. The answer is never a false `no`.
    pub fn matches(&self, key: &FileSslKey<'_>) -> Result<bool, Error> {
        let missing = |object: &dyn std::fmt::Display| {
            let text = format!("{object}: the load did not read it");
            Problem::new(Class::Invalid, "bigip.view.not-loaded", text)
        };
        let certificate: &Observation = self
            .observation()
            .ok_or_else(|| missing(self.object_ref()))?;
        let key = key.observation().ok_or_else(|| missing(key.object_ref()))?;
        Ok(bigip_adaptor::tls::is_pair(certificate, key)?)
    }
}
