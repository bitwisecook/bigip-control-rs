// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! One journalled CSR send to a pinned `OpenBao` issuer and role.

use std::{borrow::Cow, fmt, num::NonZeroU32};

use bigip_call::{Delivery, InDoubt, RunRef};
use bigip_orchestrator::estate::{
    definitions::Digest,
    history::{
        Committed, ConditionalStore, History, HistoryError,
        certificates::{Approval, Event, EventKind, Request, Version},
    },
    inventory::Time,
};
use bigip_secrets::zeroize::{Zeroize, Zeroizing};
use serde::Deserialize;
use serde_json::{json, value::RawValue};
use x509_parser::{
    certification_request::X509CertificationRequest, pem::parse_x509_pem, prelude::FromDer,
};

use super::{OpenBaoPki, scope_mismatch};
use crate::{
    Call, Class, Error, Problem,
    estate_providers::{
        CertificateRequestEvidence, CompleteCrl, ImportedCertificate, IssuerTrust,
        certificate::verify_direct_issuer, openbao::segment, valid_bearer,
        validate_imported_certificate,
    },
    secret::SecretValue,
    transport::{HttpRequest, https::identity},
};

/// A separate signing grant for one configured role and issuer. The reader
/// pins the cluster and the issuer certificate used by the sign operation.
pub struct OpenBaoPkiSigner<'a> {
    reader: OpenBaoPki<'a>,
    trust: IssuerTrust<'a>,
    role: String,
    account: Digest,
    lifetime: NonZeroU32,
    token: SecretValue,
    directory: Digest,
}

impl fmt::Debug for OpenBaoPkiSigner<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("OpenBaoPkiSigner")
            .field("role", &self.role)
            .field("directory", &self.directory)
            .finish_non_exhaustive()
    }
}

/// Exactly the CSR bytes, custody handle and approved journal checkpoint.
pub struct OpenBaoSignRequest<'a> {
    pub request: &'a Request,
    pub approval: &'a Approval,
    pub csr_pem: &'a str,
    pub private_key_der: &'a SecretValue,
    pub checkpoint: u64,
    pub transition: Digest,
    pub now: Time,
}

impl fmt::Debug for OpenBaoSignRequest<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("OpenBaoSignRequest")
            .field("transition", &self.transition)
            .field("checkpoint", &self.checkpoint)
            .finish_non_exhaustive()
    }
}

/// A verified signing result or an existing attempt that may only be read.
#[derive(Debug)]
pub enum OpenBaoIssue {
    Issued(Box<OpenBaoIssued>),
    Existing { slot: Digest, attempt: Digest },
}

/// Public material of a certificate and the accepted version in history.
#[derive(Debug)]
pub struct OpenBaoIssued {
    pub version: Version,
    pub certificate_der: Vec<u8>,
    pub intermediates_der: Vec<Vec<u8>>,
}

impl<'a> OpenBaoPkiSigner<'a> {
    /// Bind one reviewed role, immutable issuer, token and lifetime.
    ///
    /// # Errors
    /// The issuer trust, role, credential or directory grant is invalid.
    pub fn new(
        reader: OpenBaoPki<'a>,
        trust: IssuerTrust<'a>,
        role: String,
        account: Digest,
        lifetime: NonZeroU32,
        token: SecretValue,
    ) -> Result<Self, Problem> {
        if reader.scope.issuer != trust.issuer
            || !segment(&role)
            || token
                .reveal_text()
                .map_or(true, |value| !valid_bearer(value))
        {
            return Err(scope_mismatch());
        }
        let directory = Digest::of(
            "estate.openbao-pki-signing-directory",
            &(
                &reader.scope.cluster_id,
                &reader.scope.mount,
                &reader.scope.issuer_id,
                reader.scope.issuer_certificate,
                &role,
                account,
                lifetime,
            ),
        )
        .map_err(|_| scope_mismatch())?;
        Ok(Self {
            reader,
            trust,
            role,
            account,
            lifetime,
            token,
            directory,
        })
    }

    /// Identity of the pinned signing route and role for an issuance request.
    #[must_use]
    pub const fn directory(&self) -> Digest {
        self.directory
    }

    /// Commit the one send permit, submit the exact CSR, and retain verified
    /// issuance in the same versioned history. A lost send or response leaves
    /// the original order outstanding. Reopening its slot sends no request.
    ///
    /// # Errors
    /// Invalid grant, CSR, key, authority or receipt, or an uncertain result.
    pub fn issue<S: ConditionalStore>(
        &self,
        call: &Call,
        history: &mut History<S>,
        selection: &OpenBaoSignRequest<'_>,
    ) -> Result<OpenBaoIssue, Error> {
        let request = selection.request;
        let slot = request.slot().map_err(|error| history_problem(&error))?;
        if request.issuer != self.reader.scope.issuer
            || request.directory != self.directory
            || request.account != self.account
            || request
                .material()
                .map_err(|error| history_problem(&error))?
                != selection.approval.request
        {
            return Err(scope_mismatch().into());
        }
        if let Some(existing) = history
            .certificate_order(request)
            .map_err(|error| history_problem(&error))?
        {
            if existing.request != *request
                || existing.run != selection.approval.run
                || existing.original_approval != selection.approval.grant
            {
                return Err(scope_mismatch().into());
            }
            return Ok(OpenBaoIssue::Existing {
                slot,
                attempt: existing.attempt,
            });
        }
        let prepared = self.prepare(call, selection)?;
        let token = self.token.reveal_text().map_err(|_| scope_mismatch())?;
        call.check()?;
        let permitted = history
            .begin_certificate_order(
                selection.checkpoint,
                selection.transition,
                request,
                selection.approval,
                selection.now,
            )
            .map_err(|error| history_problem(&error))?;
        let (version, attempt) = match permitted {
            Committed::Replay { subject, .. } => {
                return Ok(OpenBaoIssue::Existing {
                    slot,
                    attempt: subject,
                });
            }
            Committed::Applied { version, subject } => (version, subject),
        };
        let mut wire = prepared.header("X-Vault-Token", token);
        let result = self.reader.exchange.exchange(call, &wire);
        if let Some((_, value)) = wire.headers.last_mut() {
            value.zeroize();
        }
        let uncertain = || {
            Error::InDoubt(Box::new(InDoubt {
                run: RunRef(selection.approval.run.to_string()),
                attempt: attempt.to_string(),
                last_attempt: Problem::new(
                    Class::Unavailable,
                    "bigip.transport.failed",
                    "the original OpenBao signing attempt needs inspection",
                )
                .delivered(Delivery::MaybeDelivered),
            }))
        };
        let reply = result.map_err(|_| uncertain())?;
        if reply.status != 200 || reply.body.len() > 2 * 1024 * 1024 {
            return Err(uncertain());
        }
        let body = Zeroizing::new(reply.body);
        let envelope: IssuanceResponse<'_> =
            serde_json::from_slice(&body).map_err(|_| uncertain())?;
        let issued = self
            .validate(selection, envelope)
            .map_err(|_| uncertain())?;
        history
            .observe_certificate_order(
                version,
                &Event {
                    slot,
                    attempt,
                    issuer: request.issuer,
                    directory: request.directory,
                    account: request.account,
                    provider_order: issued.version.order,
                    proof: issued.version.proof,
                    outcome: EventKind::Issued(Box::new(issued.version.clone())),
                },
                selection.now,
            )
            .map_err(|_| uncertain())?;
        Ok(OpenBaoIssue::Issued(Box::new(issued)))
    }

    fn prepare(
        &self,
        call: &Call,
        selection: &OpenBaoSignRequest<'_>,
    ) -> Result<HttpRequest, Error> {
        let csr = pem(selection.csr_pem, "CERTIFICATE REQUEST")?;
        let evidence = CertificateRequestEvidence::read(&csr).map_err(|_| scope_mismatch())?;
        evidence
            .verify(selection.request)
            .map_err(|_| scope_mismatch())?;
        let (_, subject) =
            X509CertificationRequest::from_der(&csr).map_err(|_| scope_mismatch())?;
        identity::verify_private_key(
            selection.private_key_der.reveal(),
            subject.certification_request_info.subject_pki.raw,
        )
        .map_err(|_| scope_mismatch())?;
        let host = &self.reader.scope;
        self.reader.verify_cluster(call)?;
        let issuer_path = format!("/v1/{}/issuer/{}/der", host.mount, host.issuer_id);
        let issuer_der = self
            .reader
            .get(call, issuer_path, "application/pkix-cert", 128 * 1024)?;
        if CompleteCrl::issuer_fingerprint(&issuer_der).ok() != Some(host.issuer_certificate) {
            return Err(scope_mismatch().into());
        }
        let name = selection
            .request
            .names
            .first()
            .ok_or_else(scope_mismatch)?
            .trim_end_matches('.');
        let mut wire = HttpRequest::new(
            "POST",
            format!(
                "/v1/{}/issuer/{}/sign/{}",
                host.mount, host.issuer_id, self.role
            ),
        )
        .header("Content-Type", "application/json");
        wire.body = json!({"csr":selection.csr_pem, "common_name":name, "ttl":format!("{}s", self.lifetime), "exclude_cn_from_sans":true})
            .to_string().into_bytes();
        Ok(wire)
    }

    fn validate(
        &self,
        issued_for: &OpenBaoSignRequest<'_>,
        response: IssuanceResponse<'_>,
    ) -> Result<OpenBaoIssued, Problem> {
        let request = issued_for.request;
        let issued = response.data;
        if !super::uuid(response.request_id) || issued.private_key.is_some() {
            return Err(scope_mismatch());
        }
        let authority_der = pem(&issued.issuing_ca, "CERTIFICATE")?;
        if CompleteCrl::issuer_fingerprint(&authority_der).ok()
            != Some(self.reader.scope.issuer_certificate)
        {
            return Err(scope_mismatch());
        }
        let certificate_der = pem(&issued.certificate, "CERTIFICATE")?;
        verify_direct_issuer(&certificate_der, &authority_der).map_err(|_| scope_mismatch())?;
        let intermediates_der = issued
            .ca_chain
            .iter()
            .map(|csr| pem(csr, "CERTIFICATE"))
            .collect::<Result<Vec<_>, _>>()?;
        let serial = issued
            .serial_number
            .replace([':', '-'], "")
            .to_ascii_lowercase();
        let order = Digest::of(
            "estate.openbao-pki-order",
            &(request.directory, response.request_id, &serial),
        )
        .map_err(|_| scope_mismatch())?;
        let version = validate_imported_certificate(
            request,
            &self.trust,
            &ImportedCertificate {
                order,
                leaf_der: &certificate_der,
                intermediates_der: &intermediates_der,
                custody: request.custody,
                key_version: request.key_version,
                private_key_der: issued_for.private_key_der,
            },
            issued_for.now,
        )
        .map_err(|_| scope_mismatch())?;
        if version.serial != serial.trim_start_matches('0')
            || version.valid_until.0
                > issued_for
                    .now
                    .0
                    .saturating_add(u64::from(self.lifetime.get()))
        {
            return Err(scope_mismatch());
        }
        Ok(OpenBaoIssued {
            version,
            certificate_der,
            intermediates_der,
        })
    }
}

fn pem(text: &str, label: &str) -> Result<Vec<u8>, Problem> {
    let text = text.trim();
    if !text.starts_with(&format!("-----BEGIN {label}-----")) || text.len() > 128 * 1024 {
        return Err(scope_mismatch());
    }
    let (tail, parsed) = parse_x509_pem(text.as_bytes()).map_err(|_| scope_mismatch())?;
    if parsed.label != label || !tail.iter().all(u8::is_ascii_whitespace) {
        return Err(scope_mismatch());
    }
    Ok(parsed.contents)
}

fn history_problem(error: &HistoryError) -> Problem {
    Problem::new(Class::Conflict, "bigip.lock.held", error.to_string())
}

#[derive(Deserialize)]
struct IssuanceResponse<'a> {
    request_id: &'a str,
    #[serde(borrow)]
    data: Issued<'a>,
}

#[derive(Deserialize)]
struct Issued<'a> {
    #[serde(borrow)]
    certificate: Cow<'a, str>,
    #[serde(borrow)]
    issuing_ca: Cow<'a, str>,
    serial_number: &'a str,
    #[serde(borrow)]
    ca_chain: Vec<Cow<'a, str>>,
    #[serde(borrow)]
    private_key: Option<&'a RawValue>,
}
