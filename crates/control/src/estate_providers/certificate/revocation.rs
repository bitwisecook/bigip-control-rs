// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Full issuer-signed revocation lists for the exact issued leaf.

use std::{collections::BTreeSet, fmt};

use bigip_orchestrator::estate::{
    definitions::Digest,
    history::certificates::{Revocation, StatusProof, Version},
    inventory::Time,
};
use x509_parser::{
    extensions::ParsedExtension,
    prelude::{FromDer, X509Extension},
    revocation_list::CertificateRevocationList,
};

use super::{CertificateValidationError, chain_digest, leaf, material};
use CertificateValidationError::{Encoding, Revocation as Unproved, Scope};

/// A full CRL and the pinned CA that directly signed the issued leaf.
/// The caller binds the distribution route to this issuer.
pub struct CompleteCrl<'a> {
    pub issuer: Digest,
    /// The reviewed digest of the pinned CA's complete DER certificate.
    pub issuer_certificate: Digest,
    pub issuer_der: &'a [u8],
    pub leaf_der: &'a [u8],
    pub intermediates_der: &'a [Vec<u8>],
    pub crl_der: &'a [u8],
    pub maximum_age_seconds: u64,
}

impl fmt::Debug for CompleteCrl<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("CompleteCrl")
            .field("issuer", &self.issuer)
            .field("issuer_certificate", &self.issuer_certificate)
            .finish_non_exhaustive()
    }
}

impl CompleteCrl<'_> {
    /// Obtain the fingerprint of a DER issuer certificate to pin in policy.
    ///
    /// # Errors
    /// The certificate is invalid or cannot be fingerprinted.
    pub fn issuer_fingerprint(issuer_der: &[u8]) -> Result<Digest, CertificateValidationError> {
        leaf(issuer_der)?;
        material("estate.crl-signer", issuer_der)
    }
}

/// Verify current status using a full CRL from the pinned direct issuer.
/// A stale, indirect, partial or delta CRL cannot establish good status.
///
/// # Errors
/// The exact issued chain, issuer, signature, coverage or validity differs.
pub fn validate_complete_crl(
    issued: &Version,
    supplied: &CompleteCrl<'_>,
    now: Time,
) -> Result<StatusProof, CertificateValidationError> {
    if issued.issuer != supplied.issuer
        || issued.chain != chain_digest(supplied.leaf_der, supplied.intermediates_der)?
        || supplied.issuer_certificate != CompleteCrl::issuer_fingerprint(supplied.issuer_der)?
        || supplied.maximum_age_seconds == 0
    {
        return Err(Scope);
    }
    let signer = leaf(supplied.issuer_der)?;
    let entered = leaf(supplied.leaf_der)?;
    if signer.subject() != entered.issuer()
        || !signer
            .basic_constraints()
            .map_err(|_| Encoding)?
            .is_some_and(|constraints| constraints.value.ca)
        || signer
            .key_usage()
            .map_err(|_| Encoding)?
            .is_some_and(|usage| !usage.value.crl_sign())
        || hex::encode(entered.raw_serial()).trim_start_matches('0') != issued.serial
    {
        return Err(Scope);
    }
    entered
        .verify_signature(Some(signer.public_key()))
        .map_err(|_| Scope)?;
    if supplied.crl_der.len() > 2 * 1024 * 1024 {
        return Err(Encoding);
    }
    let (tail, crl) =
        CertificateRevocationList::from_der(supplied.crl_der).map_err(|_| Encoding)?;
    if !tail.is_empty()
        || crl.issuer() != signer.subject()
        || crl.signature_algorithm != crl.tbs_cert_list.signature
    {
        return Err(Unproved);
    }
    checked_extensions(crl.extensions(), false)?;
    crl.verify_signature(signer.public_key())
        .map_err(|_| Unproved)?;
    let observed = utc(crl.last_update().timestamp())?;
    let next = utc(crl.next_update().ok_or(Unproved)?.timestamp())?;
    let valid_until = Time(
        next.0
            .min(observed.0.saturating_add(supplied.maximum_age_seconds)),
    )
    .min(utc(signer.validity().not_after.timestamp())?)
    .min(issued.valid_until);
    if observed > now
        || now < issued.valid_from
        || now >= valid_until
        || observed < utc(signer.validity().not_before.timestamp())?
    {
        return Err(Unproved);
    }
    let mut serials = BTreeSet::new();
    for entry in crl.iter_revoked_certificates() {
        checked_extensions(entry.extensions(), true)?;
        if entry.revocation_date > crl.last_update() || !serials.insert(entry.serial()) {
            return Err(Unproved);
        }
    }
    let status = if serials.contains(&entered.serial) {
        Revocation::Revoked
    } else {
        Revocation::Good
    };
    let evidence = Digest::of(
        "estate.full-issuer-revocation-list",
        &(
            issued.proof,
            supplied.issuer_certificate,
            material("estate.crl-der", supplied.crl_der)?,
            observed,
            valid_until,
            status,
        ),
    )
    .map_err(|_| Encoding)?;
    Ok(StatusProof {
        issuer: issued.issuer,
        serial: issued.serial.clone(),
        status,
        observed,
        valid_until,
        evidence,
    })
}

fn utc(seconds: i64) -> Result<Time, CertificateValidationError> {
    u64::try_from(seconds).map(Time).map_err(|_| Unproved)
}

fn checked_extensions(
    extensions: &[X509Extension<'_>],
    entry: bool,
) -> Result<(), CertificateValidationError> {
    let mut seen = BTreeSet::new();
    for extension in extensions {
        let oid = extension.oid.to_id_string();
        if matches!(oid.as_str(), "2.5.29.27" | "2.5.29.28" | "2.5.29.29") || !seen.insert(oid) {
            return Err(Unproved);
        }
        match (entry, extension.parsed_extension()) {
            (true, ParsedExtension::ReasonCode(reason)) if reason.0 == 8 => return Err(Unproved),
            (true, ParsedExtension::ReasonCode(_) | ParsedExtension::InvalidityDate(_))
            | (false, ParsedExtension::CRLNumber(_) | ParsedExtension::AuthorityKeyIdentifier(_)) =>
                {}
            (_, ParsedExtension::ParseError { .. }) => return Err(Encoding),
            _ if extension.critical => return Err(Unproved),
            _ => {}
        }
    }
    Ok(())
}
