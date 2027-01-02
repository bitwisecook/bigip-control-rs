// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Offline identity checks shared with admission of managed certificates.

use std::{sync::Arc, time::Duration};

use rustls::{
    client::{WebPkiServerVerifier, danger::ServerCertVerifier},
    crypto::aws_lc_rs,
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime},
};

use super::CaCertificates;

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("the certificate verification names are invalid")]
    Name,
    #[error("the certificate chain did not validate against the supplied trust roots and time")]
    Trust,
    #[error("the supplied private key does not correspond to the certificate")]
    Key,
}

/// Use the native TLS chain and hostname validator at the caller's trusted
/// time. The caller collects separate revocation status when required.
///
/// # Errors
/// Invalid root bundle or name, expired or untrusted certificate, or a name
/// absent from the certificate.
pub fn verify_server_chain(
    roots: &CaCertificates,
    leaf: &[u8],
    chain: &[Vec<u8>],
    dns_names: &[String],
    at: Duration,
) -> Result<(), IdentityError> {
    if dns_names.is_empty() {
        return Err(IdentityError::Name);
    }
    let roots = roots.root_store().map_err(|_| IdentityError::Trust)?;
    let verifier = WebPkiServerVerifier::builder_with_provider(
        Arc::new(roots),
        Arc::new(aws_lc_rs::default_provider()),
    )
    .build()
    .map_err(|_| IdentityError::Trust)?;
    let leaf = CertificateDer::from(leaf);
    let chain = chain
        .iter()
        .map(|cert| CertificateDer::from(cert.as_slice()))
        .collect::<Vec<_>>();
    let time = UnixTime::since_unix_epoch(at);
    for name in dns_names {
        let server_name = ServerName::try_from(name.as_str()).map_err(|_| IdentityError::Name)?;
        if !matches!(server_name, ServerName::DnsName(_)) {
            return Err(IdentityError::Name);
        }
        verifier
            .verify_server_cert(&leaf, &chain, &server_name, &[], time)
            .map_err(|_| IdentityError::Trust)?;
    }
    Ok(())
}

/// Check DER key correspondence using the public subject key from the TLS
/// signing provider. Only the return status leaves the custody worker.
///
/// # Errors
/// Invalid or unsupported key material, missing key identity, or a mismatch.
pub fn verify_private_key(key_der: &[u8], expected_spki: &[u8]) -> Result<(), IdentityError> {
    let key = PrivateKeyDer::try_from(key_der).map_err(|_| IdentityError::Key)?;
    let signing_key = aws_lc_rs::sign::any_supported_type(&key).map_err(|_| IdentityError::Key)?;
    let public = signing_key.public_key().ok_or(IdentityError::Key)?;
    if public.as_ref() == expected_spki {
        Ok(())
    } else {
        Err(IdentityError::Key)
    }
}
