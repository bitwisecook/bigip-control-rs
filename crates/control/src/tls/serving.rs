// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Produce rollout evidence from one verified, independently attributed socket.

use std::{
    io,
    net::SocketAddr,
    time::{Duration, UNIX_EPOCH},
};

use super::rollout::{HandshakeProof, LeafIdentity, Rollout, Selector, ServingPath};
use crate::files::Digest;
use crate::transport::https::{
    CaCertificates,
    handshake::{self, InspectionError, LiveConnection, Sni},
};

/// Independent evidence from the appliance about the exact live socket.
#[derive(Clone, Debug)]
pub struct Attribution {
    /// Physical member identified by the inspector's connection and ownership checks.
    pub member: Option<String>,
    /// Current selector and selection-input digest read from the appliance.
    pub selector_digest: Option<Digest>,
}

/// Trust revision for a rollout that uses these explicit CA roots.
#[must_use]
pub fn trust_revision(authorities: &CaCertificates) -> Digest {
    Digest::from_sha256(handshake::trust_roots_fingerprint(authorities))
}

/// Collect one fresh handshake proof for a path in a reviewed rollout.
///
/// Supply the enrolled literal listener address and the rollout's explicit CA
/// roots. The inspector must attribute the actual socket and read the current
/// selector while the connection is still open. Its external calls should use
/// the remaining connection budget. An unknown member or selector stays unknown.
/// The receipt records the native trust-root fingerprint as the trust revision.
/// Use [`trust_revision`] to record those roots in the reviewed rollout.
///
/// # Errors
/// Rejects an absent or ambiguous selection, unsupported SNI/name pairing, an
/// unverified handshake, a failed or late inspector, or invalid leaf or time data.
pub fn observe(
    rollout: &Rollout,
    path: &ServingPath,
    endpoint: SocketAddr,
    authorities: &CaCertificates,
    timeout: Duration,
    inspect: impl FnOnce(&mut LiveConnection<'_>) -> io::Result<Attribution>,
) -> Result<HandshakeProof, InspectionError<io::Error>> {
    let invalid =
        |message| InspectionError::Inspection(io::Error::new(io::ErrorKind::InvalidInput, message));
    let mut matching = rollout
        .required
        .iter()
        .filter(|required| &required.path == path);
    let required = matching
        .next()
        .ok_or_else(|| invalid("path is outside the reviewed rollout"))?;
    if matching.next().is_some() {
        return Err(invalid(
            "path occurs more than once in the reviewed rollout",
        ));
    }
    let sni = match (&path.selector, path.server_name.as_deref()) {
        (Selector::DefaultProfile | Selector::IRule(_) | Selector::LtmPolicy(_), None) => Sni::Omit,
        (Selector::Sni | Selector::IRule(_) | Selector::LtmPolicy(_), Some(name))
            if !name.is_empty() && name == required.verification_name =>
        {
            Sni::Send
        }
        _ => {
            return Err(invalid(
                "selection does not match the probe's SNI and verification name",
            ));
        }
    };

    let (observed, attribution) = handshake::with_verified_connection(
        endpoint,
        &required.verification_name,
        sni,
        authorities,
        timeout,
        inspect,
    )?;
    let leaf = decode_leaf(&observed.leaf_der).map_err(InspectionError::Inspection)?;
    let observed_at = observed
        .started_at
        .duration_since(UNIX_EPOCH)
        .map_err(|error| {
            InspectionError::Inspection(io::Error::new(io::ErrorKind::InvalidData, error))
        })?
        .as_secs();

    Ok(HandshakeProof {
        generation: rollout.generation.clone(),
        scope_revision: rollout.scope_revision.clone(),
        path: path.clone(),
        serving_member: attribution.member,
        observed_at,
        fresh_handshake: true,
        leaf: Some(leaf),
        selector_digest: attribution.selector_digest,
        chain_verified: true,
        trust_revision: Some(Digest::from_sha256(observed.trust_roots_sha256)),
        verified_name: Some(observed.verified_name),
    })
}

fn decode_leaf(der: &[u8]) -> io::Result<LeafIdentity> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid DER serving leaf");
    let (remaining, certificate) =
        x509_parser::parse_x509_certificate(der).map_err(|_| invalid())?;
    if !remaining.is_empty() || certificate.raw_serial().is_empty() {
        return Err(invalid());
    }
    let encoded = hex::encode(certificate.raw_serial());
    let serial = encoded.trim_start_matches('0');
    Ok(LeafIdentity {
        serial: if serial.is_empty() { "0" } else { serial }.into(),
        sha256: Digest::of(der),
    })
}
