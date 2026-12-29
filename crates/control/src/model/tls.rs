// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The comparison of a certificate with a key.

use bigip_call::Error;

use super::dynamic;
use super::sys::{FileSslCert, FileSslKey};

impl FileSslCert<'_> {
    /// Whether the key belongs to the certificate: both have the same public
    /// key.
    ///
    /// # Errors
    /// The source does not give one of the two public keys, or the key has a
    /// passphrase. The answer is never a false `no`.
    pub fn matches(&self, key: &FileSslKey<'_>) -> Result<bool, Error> {
        dynamic::is_pair(self.0.0, key.0.0)
    }
}
