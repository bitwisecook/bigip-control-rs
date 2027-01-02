// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Bounded DNS-01 ACME with a pinned account and a journaled send per effect.

mod wire;

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
    time::Duration,
};

use bigip_call::{Delivery, InDoubt, RunRef};
use bigip_orchestrator::estate::{
    definitions::Digest,
    history::{
        Committed, ConditionalStore, History,
        certificates::{
            AcmeEffect, AcmeStep, Approval, Challenge, Event, EventKind, Order as RetainedOrder,
            Request, Status, Version,
        },
    },
    inventory::Time,
    publication::{Key, Readback},
};
use futures_executor::block_on;
use http::Uri;
use instant_acme::{
    Account, AccountBuilder, AuthorizationStatus, ChallengeStatus, ChallengeType, Identifier,
    NewOrder, Order, OrderStatus,
};
use serde::Deserialize;
use x509_parser::{certification_request::X509CertificationRequest, pem::Pem, prelude::FromDer};

use super::{
    CertificateRequestEvidence, ImportedCertificate, IssuerTrust, validate_imported_certificate,
};
use crate::{
    Call, Class, Error, Problem,
    secret::SecretValue,
    transport::{HttpExchange, https::identity},
};
use wire::{SharedWire, Wire, allowed};

/// The directory preset and origin for a reviewed ACME account.
#[derive(Clone, Debug)]
pub enum AcmeDirectory {
    LetsEncryptProduction,
    LetsEncryptStaging,
    Private(String),
}

/// A worker's existing account, certificate trust and verified HTTPS route.
pub struct AcmeClient<'a> {
    origin: Uri,
    directory: Digest,
    account: Digest,
    credential: SecretValue,
    trust: IssuerTrust<'a>,
    exchange: Arc<dyn HttpExchange>,
}

impl fmt::Debug for AcmeClient<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("AcmeClient")
            .field("directory", &self.directory)
            .finish_non_exhaustive()
    }
}

/// The reviewed request, original approval and exact signed DER CSR. The key
/// remains with the custody worker and does not appear in the journal.
pub struct AcmeRequest<'a> {
    pub request: &'a Request,
    pub approval: &'a Approval,
    pub csr_der: &'a [u8],
    pub private_key_der: &'a SecretValue,
    pub checkpoint: u64,
    pub now: Time,
}

impl fmt::Debug for AcmeRequest<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("AcmeRequest")
            .field("checkpoint", &self.checkpoint)
            .finish_non_exhaustive()
    }
}

/// The original new-order receipt. Persist the location with the protected
/// worker. The journal stores only the bound identity and attempt.
pub struct AcmeOrderReceipt {
    attempt: Digest,
    location: Uri,
}

impl fmt::Debug for AcmeOrderReceipt {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("AcmeOrderReceipt")
            .field("attempt", &self.attempt)
            .finish_non_exhaustive()
    }
}

impl AcmeOrderReceipt {
    /// Original durable effect identity and returned order location for
    /// protected custody. Only a verified original receipt may be restored.
    #[must_use]
    pub const fn original_location(&self) -> (Digest, &Uri) {
        (self.attempt, &self.location)
    }
}

#[derive(Debug)]
pub enum AcmeStart {
    Opened(AcmeOrderReceipt),
    Existing { attempt: Digest },
}

/// The independently qualified DNS writer route for one effective challenge.
#[derive(Clone, Debug)]
pub struct AcmeDnsRoute {
    pub key: Key,
    pub route: Digest,
    pub delegation: Digest,
}

/// The value is only available to the bound DNS worker. Use `record.token`
/// as its handle when preparing the authoritative change.
#[derive(Debug)]
pub struct AcmeDnsChallenge {
    pub record: Challenge,
    pub value: SecretValue,
}

#[derive(Debug)]
pub struct AcmeObservation {
    pub checkpoint: u64,
    pub status: Status,
    pub challenges: Vec<AcmeDnsChallenge>,
    pub certificate: Option<AcmeCertificate>,
}

#[derive(Debug)]
pub struct AcmeCertificate {
    pub version: Version,
    pub leaf_der: Vec<u8>,
    pub chain_der: Vec<Vec<u8>>,
}

/// Result of consuming or reopening a challenge or finalization permit.
#[derive(Debug)]
pub struct AcmeSubmission {
    pub attempt: Digest,
    pub checkpoint: u64,
    pub sent: bool,
}

impl<'a> AcmeClient<'a> {
    /// Bind one existing ACME account credential to the reviewed directory,
    /// verified HTTPS carrier and separate issuance trust anchors.
    ///
    /// # Errors
    /// The origin, credential scope or protected carrier is invalid.
    pub fn new(
        directory: &AcmeDirectory,
        credential: SecretValue,
        trust: IssuerTrust<'a>,
        exchange: Arc<dyn HttpExchange>,
    ) -> Result<Self, Problem> {
        let origin = match directory {
            AcmeDirectory::LetsEncryptProduction => instant_acme::LetsEncrypt::Production.url(),
            AcmeDirectory::LetsEncryptStaging => instant_acme::LetsEncrypt::Staging.url(),
            AcmeDirectory::Private(pinned) => pinned,
        }
        .parse::<Uri>()
        .map_err(|_| scope())?;
        let metadata: CredentialScope<'_> =
            serde_json::from_slice(credential.reveal()).map_err(|_| scope())?;
        let account_url: Uri = metadata.id.parse().map_err(|_| scope())?;
        if !allowed(&origin, &origin)
            || !allowed(&origin, &account_url)
            || metadata.directory.parse::<Uri>().ok().as_ref() != Some(&origin)
            || !exchange.protects_secrets()
            || exchange.page_path(&origin.to_string()).as_deref() != Some(origin.path())
        {
            return Err(scope());
        }
        let directory = digest("estate.acme-directory", &(origin.to_string(), trust.issuer))?;
        let account = digest("estate.acme-account", &(directory, account_url.to_string()))?;
        Ok(Self {
            origin,
            directory,
            account,
            credential,
            trust,
            exchange,
        })
    }

    #[must_use]
    pub const fn directory(&self) -> Digest {
        self.directory
    }

    #[must_use]
    pub const fn account(&self) -> Digest {
        self.account
    }

    /// Restore the exact location recorded with the original provider reply in
    /// the protected worker. An uncorrelated order URL is not recovery proof.
    ///
    /// # Errors
    /// The recorded location is outside the configured ACME origin.
    pub fn restore_order(
        &self,
        attempt: Digest,
        original_location: &str,
    ) -> Result<AcmeOrderReceipt, Problem> {
        let location = original_location.parse().map_err(|_| scope())?;
        if !allowed(&self.origin, &location) {
            return Err(scope());
        }
        Ok(AcmeOrderReceipt { attempt, location })
    }

    /// Send `newOrder` once after its journal commit. Reopening an existing
    /// attempt does zero provider I/O.
    ///
    /// # Errors
    /// Scope, expiry, custody, history, or exchange did not qualify the send.
    pub fn begin<S: ConditionalStore>(
        &self,
        call: &Call,
        history: &mut History<S>,
        selection: &AcmeRequest<'_>,
        transition: Digest,
    ) -> Result<AcmeStart, Error> {
        self.verify(selection)?;
        if let Some(retained) = Self::existing(history, selection)? {
            return Ok(AcmeStart::Existing {
                attempt: retained.attempt,
            });
        }
        let call = send_call(call, selection)?;
        let (account, wire) = self.open(call)?;
        let endpoint = wire.new_order().map_err(|_| scope())?;
        let identifiers = selection
            .request
            .names
            .iter()
            .map(|name| Identifier::Dns(name.trim_end_matches('.').into()))
            .collect::<Vec<_>>();
        wire.call.check()?;
        let committed = history
            .begin_certificate_order(
                selection.checkpoint,
                transition,
                selection.request,
                selection.approval,
                selection.now,
            )
            .map_err(|_| journal())?;
        let Committed::Applied {
            version,
            subject: attempt,
        } = committed
        else {
            return Ok(AcmeStart::Existing {
                attempt: subject(committed),
            });
        };
        wire.arm(endpoint)
            .map_err(|_| uncertain(selection, attempt))?;
        let order = block_on(account.new_order(&NewOrder::new(&identifiers)))
            .map_err(|_| uncertain(selection, attempt))?;
        let receipt = self
            .restore_order(attempt, order.url())
            .map_err(|_| uncertain(selection, attempt))?;
        let retained = Self::existing(history, selection)
            .ok()
            .flatten()
            .filter(|retained| retained.attempt == attempt)
            .ok_or_else(|| uncertain(selection, attempt))?;
        observe(
            history,
            &retained,
            self.order_identity(&receipt)?,
            version,
            EventKind::Pending,
            selection.now,
        )
        .map_err(|_| uncertain(selection, attempt))?;
        Ok(AcmeStart::Opened(receipt))
    }

    /// Independently observe the original CA order once. Record each expected
    /// challenge or an exact ready, refused or issued observation in history.
    ///
    /// # Errors
    /// Missing original receipt, changed account, names or delegated binding,
    /// foreign CA response, invalid certificate, or history conflict.
    pub fn inspect<S: ConditionalStore>(
        &self,
        call: &Call,
        history: &mut History<S>,
        selection: &AcmeRequest<'_>,
        receipt: &AcmeOrderReceipt,
        routes: &BTreeMap<String, AcmeDnsRoute>,
    ) -> Result<AcmeObservation, Error> {
        let (retained, provider_order) = self.correlate(history, selection, receipt)?;
        let (mut order, _) = self.open_order(call.clone(), receipt)?;
        let pending = self.authorizations(&mut order, selection, provider_order)?;
        let mut checkpoint = selection.checkpoint;
        let mut certificate = None;
        let mut challenges = Vec::new();
        let outcome = match order.state().status {
            OrderStatus::Pending => {
                challenges = pending
                    .into_iter()
                    .map(|challenge| {
                        let route = routes.get(&challenge.name).ok_or_else(scope)?;
                        let record = Challenge {
                            name: challenge.name,
                            key: route.key.clone(),
                            route: route.route,
                            token: challenge.token,
                            delegation: route.delegation,
                        };
                        Ok(AcmeDnsChallenge {
                            record,
                            value: challenge.value,
                        })
                    })
                    .collect::<Result<Vec<_>, Problem>>()?;
                for challenge in &challenges {
                    checkpoint = observe(
                        history,
                        &retained,
                        provider_order,
                        checkpoint,
                        EventKind::Challenge(challenge.record.clone()),
                        selection.now,
                    )?;
                }
                EventKind::Pending
            }
            OrderStatus::Ready => EventKind::Ready,
            OrderStatus::Processing => EventKind::Pending,
            OrderStatus::Invalid => EventKind::Refused,
            OrderStatus::Valid => {
                let mut acquired = self.certificate(&mut order, selection, provider_order)?;
                if let Status::Issued(previous) = &retained.status {
                    let reopened = Version {
                        proof: previous.proof,
                        ..acquired.version.clone()
                    };
                    if &reopened == previous.as_ref() {
                        acquired.version = reopened;
                    }
                }
                let outcome = EventKind::Issued(Box::new(acquired.version.clone()));
                certificate = Some(acquired);
                outcome
            }
        };
        checkpoint = observe(
            history,
            &retained,
            provider_order,
            checkpoint,
            outcome,
            selection.now,
        )?;
        let status = history
            .certificate_order(selection.request)
            .map_err(|_| journal())?
            .ok_or_else(journal)?
            .status;
        if status == Status::Quarantined {
            return Err(journal().into());
        }
        Ok(AcmeObservation {
            checkpoint,
            status,
            challenges,
            certificate,
        })
    }

    /// Notify the CA about the existing challenge once, with current
    /// authoritative evidence for the exact value and delegated route.
    ///
    /// # Errors
    /// The order, original challenge, approved DNS proof or send fails.
    pub fn validate_dns<S: ConditionalStore>(
        &self,
        call: &Call,
        history: &mut History<S>,
        selection: &AcmeRequest<'_>,
        receipt: &AcmeOrderReceipt,
        name: &str,
        authoritative: &Readback,
    ) -> Result<AcmeSubmission, Error> {
        let (retained, provider_order) = self.correlate(history, selection, receipt)?;
        if let Some(known) = retained.acme_attempt(Some(name)) {
            return Ok(existing_submission(known, selection.checkpoint));
        }
        let dns_seconds = authoritative.valid_until.0.saturating_sub(selection.now.0);
        if dns_seconds == 0 {
            return Err(scope().into());
        }
        let call = send_call(call, selection)?.capped_within(Duration::from_secs(dns_seconds));
        let (mut order, wire) = self.open_order(call, receipt)?;
        let pending = self.authorizations(&mut order, selection, provider_order)?;
        let selected = pending
            .iter()
            .find(|candidate| candidate.name == name)
            .ok_or_else(scope)?;
        if order.state().status != OrderStatus::Pending
            || retained
                .challenges
                .get(name)
                .is_none_or(|record| record.token != selected.token)
        {
            return Err(scope().into());
        }
        let effect = AcmeEffect {
            request: selection.request,
            approval: selection.approval,
            provider_order,
            endpoint: digest("estate.acme-endpoint", &selected.endpoint.to_string())?,
            step: AcmeStep::Validate {
                name,
                authoritative,
            },
        };
        let mut authorizations = order.authorizations();
        while let Some(authorization) = block_on(authorizations.next()) {
            let mut authorization = authorization.map_err(|_| scope())?;
            if authorized_name(&authorization.identifier())? != name {
                continue;
            }
            let mut challenge = authorization
                .challenge(ChallengeType::Dns01)
                .ok_or_else(scope)?;
            return submit(
                history,
                selection,
                &wire,
                &effect,
                selected.endpoint.clone(),
                || block_on(challenge.set_ready()),
            );
        }
        Err(scope().into())
    }

    /// Submit the same reviewed CSR to the finalizer of the original Ready
    /// order once. A later call can only inspect that original order.
    ///
    /// # Errors
    /// The scope, retained Ready state, original CSR, or send failed.
    pub fn finalize<S: ConditionalStore>(
        &self,
        call: &Call,
        history: &mut History<S>,
        selection: &AcmeRequest<'_>,
        receipt: &AcmeOrderReceipt,
    ) -> Result<AcmeSubmission, Error> {
        let (retained, provider_order) = self.correlate(history, selection, receipt)?;
        if let Some(known) = retained.acme_attempt(None) {
            return Ok(existing_submission(known, selection.checkpoint));
        }
        let (mut order, wire) = self.open_order(send_call(call, selection)?, receipt)?;
        self.authorizations(&mut order, selection, provider_order)?;
        if order.state().status != OrderStatus::Ready {
            return Err(scope().into());
        }
        let endpoint = self.endpoint(&order.state().finalize)?;
        let effect = AcmeEffect {
            request: selection.request,
            approval: selection.approval,
            provider_order,
            endpoint: digest("estate.acme-endpoint", &endpoint.to_string())?,
            step: AcmeStep::Finalize,
        };
        submit(history, selection, &wire, &effect, endpoint, || {
            block_on(order.finalize_csr(selection.csr_der))
        })
    }

    fn endpoint(&self, raw: &str) -> Result<Uri, Problem> {
        let endpoint = raw.parse().map_err(|_| scope())?;
        if allowed(&self.origin, &endpoint) {
            Ok(endpoint)
        } else {
            Err(scope())
        }
    }

    fn open(&self, call: Call) -> Result<(Account, Arc<Wire>), Error> {
        let credential = serde_json::from_slice(self.credential.reveal()).map_err(|_| scope())?;
        let wire = Arc::new(Wire::new(
            call,
            Arc::clone(&self.exchange),
            self.origin.clone(),
        ));
        let builder: AccountBuilder =
            Account::builder_with_http(Box::new(SharedWire(Arc::clone(&wire))));
        let account = block_on(builder.from_credentials(credential)).map_err(|_| unavailable())?;
        if digest(
            "estate.acme-account",
            &(self.directory, self.endpoint(account.id())?.to_string()),
        )? != self.account
        {
            return Err(scope().into());
        }
        Ok((account, wire))
    }

    fn open_order(
        &self,
        call: Call,
        receipt: &AcmeOrderReceipt,
    ) -> Result<(Order, Arc<Wire>), Error> {
        let (account, wire) = self.open(call)?;
        let order =
            block_on(account.order(receipt.location.to_string())).map_err(|_| unavailable())?;
        Ok((order, wire))
    }

    fn verify(&self, selection: &AcmeRequest<'_>) -> Result<(), Problem> {
        let request = selection.request;
        if request.directory != self.directory
            || request.account != self.account
            || request.issuer != self.trust.issuer
            || request.names.len() > 32
            || selection.approval.request != request.material().map_err(|_| scope())?
        {
            return Err(scope());
        }
        CertificateRequestEvidence::read(selection.csr_der)
            .and_then(|evidence| evidence.verify(request))
            .map_err(|_| scope())?;
        let (_, csr) =
            X509CertificationRequest::from_der(selection.csr_der).map_err(|_| scope())?;
        identity::verify_private_key(
            selection.private_key_der.reveal(),
            csr.certification_request_info.subject_pki.raw,
        )
        .map_err(|_| scope())
    }

    fn existing<S: ConditionalStore>(
        history: &mut History<S>,
        selection: &AcmeRequest<'_>,
    ) -> Result<Option<RetainedOrder>, Problem> {
        let existing = history
            .certificate_order(selection.request)
            .map_err(|_| journal())?;
        if existing.as_ref().is_some_and(|order| {
            order.request != *selection.request
                || order.run != selection.approval.run
                || order.original_approval != selection.approval.grant
                || order.original_valid_until != Some(selection.approval.valid_until)
        }) {
            return Err(scope());
        }
        Ok(existing)
    }

    fn correlate<S: ConditionalStore>(
        &self,
        history: &mut History<S>,
        selection: &AcmeRequest<'_>,
        receipt: &AcmeOrderReceipt,
    ) -> Result<(RetainedOrder, Digest), Problem> {
        self.verify(selection)?;
        let retained = Self::existing(history, selection)?.ok_or_else(scope)?;
        let identity = self.order_identity(receipt)?;
        if !allowed(&self.origin, &receipt.location)
            || retained.attempt != receipt.attempt
            || retained.provider_order != Some(identity)
            || retained.status == Status::Quarantined
        {
            return Err(scope());
        }
        Ok((retained, identity))
    }

    fn order_identity(&self, receipt: &AcmeOrderReceipt) -> Result<Digest, Problem> {
        digest(
            "estate.acme-order",
            &(self.account, receipt.location.to_string()),
        )
    }

    fn authorizations(
        &self,
        order: &mut Order,
        selection: &AcmeRequest<'_>,
        provider_order: Digest,
    ) -> Result<Vec<PendingChallenge>, Problem> {
        if order.state().authorizations.len() != selection.request.names.len() {
            return Err(scope());
        }
        let requires_valid = matches!(
            order.state().status,
            OrderStatus::Ready | OrderStatus::Processing | OrderStatus::Valid
        );
        let mut results = Vec::new();
        let mut names = BTreeSet::new();
        let mut authorizations = order.authorizations();
        while let Some(authorization) = block_on(authorizations.next()) {
            let mut authorization = authorization.map_err(|_| unavailable())?;
            let name = authorized_name(&authorization.identifier())?;
            if !selection.request.names.contains(&name) || !names.insert(name.clone()) {
                return Err(scope());
            }
            if requires_valid && authorization.status != AuthorizationStatus::Valid {
                return Err(scope());
            }
            if authorization.status != AuthorizationStatus::Pending {
                continue;
            }
            let challenge = authorization
                .challenge(ChallengeType::Dns01)
                .ok_or_else(scope)?;
            if challenge.status != ChallengeStatus::Pending {
                continue;
            }
            let endpoint = self.endpoint(&challenge.url)?;
            let token = digest(
                "estate.acme-dns-handle",
                &(
                    provider_order,
                    &name,
                    endpoint.to_string(),
                    &challenge.token,
                ),
            )?;
            let value = SecretValue::from(challenge.key_authorization().dns_value());
            results.push(PendingChallenge {
                name,
                endpoint,
                token,
                value,
            });
        }
        Ok(results)
    }

    fn certificate(
        &self,
        order: &mut Order,
        selection: &AcmeRequest<'_>,
        provider_order: Digest,
    ) -> Result<AcmeCertificate, Problem> {
        let pem = block_on(order.certificate())
            .map_err(|_| unavailable())?
            .ok_or_else(scope)?;
        let mut chain = Pem::iter_from_buffer(pem.as_bytes())
            .map(|result| {
                let pem = result.map_err(|_| scope())?;
                if pem.label != "CERTIFICATE" {
                    return Err(scope());
                }
                Ok(pem.contents)
            })
            .collect::<Result<Vec<_>, Problem>>()?
            .into_iter();
        let leaf_der = chain.next().ok_or_else(scope)?;
        let chain_der = chain.collect::<Vec<_>>();
        let imported = ImportedCertificate {
            order: provider_order,
            leaf_der: &leaf_der,
            intermediates_der: &chain_der,
            custody: selection.request.custody,
            key_version: selection.request.key_version,
            private_key_der: selection.private_key_der,
        };
        let version =
            validate_imported_certificate(selection.request, &self.trust, &imported, selection.now)
                .map_err(|_| scope())?;
        Ok(AcmeCertificate {
            version,
            leaf_der,
            chain_der,
        })
    }
}

#[derive(Deserialize)]
struct CredentialScope<'a> {
    id: &'a str,
    directory: &'a str,
}

struct PendingChallenge {
    name: String,
    endpoint: Uri,
    token: Digest,
    value: SecretValue,
}

fn authorized_name(identifier: &instant_acme::AuthorizedIdentifier<'_>) -> Result<String, Problem> {
    let Identifier::Dns(name) = identifier.identifier else {
        return Err(scope());
    };
    if name.contains('*') {
        return Err(scope());
    }
    let prefix = if identifier.wildcard { "*." } else { "" };
    Ok(format!(
        "{prefix}{}.",
        name.trim_end_matches('.').to_ascii_lowercase()
    ))
}

fn observe<S: ConditionalStore>(
    history: &mut History<S>,
    order: &RetainedOrder,
    provider_order: Digest,
    checkpoint: u64,
    outcome: EventKind,
    now: Time,
) -> Result<u64, Problem> {
    let proof = digest("estate.acme-observation", &(provider_order, &outcome))?;
    let event = Event {
        slot: order.slot,
        attempt: order.attempt,
        issuer: order.request.issuer,
        directory: order.request.directory,
        account: order.request.account,
        provider_order,
        outcome,
        proof,
    };
    let committed = history
        .observe_certificate_order(checkpoint, &event, now)
        .map_err(|_| journal())?;
    let version = match committed {
        Committed::Applied { version, .. } | Committed::Replay { version, .. } => version,
    };
    Ok(checkpoint.max(version))
}

fn submit<S: ConditionalStore>(
    history: &mut History<S>,
    selection: &AcmeRequest<'_>,
    wire: &Wire,
    effect: &AcmeEffect<'_>,
    endpoint: Uri,
    send: impl FnOnce() -> Result<(), instant_acme::Error>,
) -> Result<AcmeSubmission, Error> {
    wire.call.check()?;
    let committed = history
        .begin_acme_effect(selection.checkpoint, effect, selection.now)
        .map_err(|_| journal())?;
    let Committed::Applied {
        version: checkpoint,
        subject: attempt,
    } = committed
    else {
        return Ok(existing_submission(
            subject(committed),
            selection.checkpoint,
        ));
    };
    wire.arm(endpoint)
        .and_then(|()| send())
        .map_err(|_| uncertain(selection, attempt))?;
    Ok(AcmeSubmission {
        attempt,
        checkpoint,
        sent: true,
    })
}

fn existing_submission(attempt: Digest, checkpoint: u64) -> AcmeSubmission {
    AcmeSubmission {
        attempt,
        checkpoint,
        sent: false,
    }
}

fn subject(committed: Committed) -> Digest {
    match committed {
        Committed::Applied { subject, .. } | Committed::Replay { subject, .. } => subject,
    }
}

fn send_call(call: &Call, selection: &AcmeRequest<'_>) -> Result<Call, Problem> {
    let seconds = selection
        .approval
        .valid_until
        .0
        .saturating_sub(selection.now.0);
    if seconds == 0 {
        return Err(scope());
    }
    Ok(call.capped_within(Duration::from_secs(seconds)))
}

fn digest(domain: &str, value: &impl serde::Serialize) -> Result<Digest, Problem> {
    Digest::of(domain, value).map_err(|_| scope())
}

fn scope() -> Problem {
    Problem::new(
        Class::Denied,
        "bigip.ownership.other",
        "the ACME order or route does not match the reviewed certificate scope",
    )
}

fn unavailable() -> Problem {
    Problem::new(
        Class::Unavailable,
        "bigip.transport.failed",
        "the ACME provider did not establish the requested observation",
    )
}

fn journal() -> Problem {
    Problem::new(
        Class::Integrity,
        "bigip.preview.incomplete-baseline",
        "the ACME journal checkpoint or stored order is ineligible",
    )
}

fn uncertain(selection: &AcmeRequest<'_>, attempt: Digest) -> Error {
    Error::InDoubt(Box::new(InDoubt {
        run: RunRef(selection.approval.run.to_string()),
        attempt: attempt.to_string(),
        last_attempt: unavailable().delivered(Delivery::MaybeDelivered),
    }))
}
