// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Imported server identity proof without private material in estate history.

use std::{collections::BTreeSet, fmt, time::Duration};

use bigip_orchestrator::estate::{
    definitions::Digest,
    history::certificates::{Request, Version},
    inventory::Time,
};
use bigip_transport_https::{CaCertificates, handshake, identity};
use x509_parser::{certificate::X509Certificate, extensions::GeneralName, parse_x509_certificate};

use crate::secret::SecretValue;

mod request;
mod revocation;
pub use request::CertificateRequestEvidence;
pub use revocation::{CompleteCrl, validate_complete_crl};

/// Trust anchors enrolled for one approved issuer binding.
#[derive(Debug)]
pub struct IssuerTrust<'a> {
    pub issuer: Digest,
    pub roots: &'a CaCertificates,
}

/// An import examined by its authorised custody worker. Leaf and chain are
/// public DER certificates. The private key stays in the worker's memory.
#[derive(Debug)]
pub struct ImportedCertificate<'a> {
    pub order: Digest,
    pub leaf_der: &'a [u8],
    pub intermediates_der: &'a [Vec<u8>],
    pub custody: Digest,
    pub key_version: Digest,
    pub private_key_der: &'a SecretValue,
}

#[derive(Debug)]
pub enum CertificateValidationError {
    Scope,
    Encoding,
    Names,
    Trust,
    Key,
    Revocation,
}

impl fmt::Display for CertificateValidationError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Scope => {
                "the certificate response does not use the approved issuer and custody version"
            }
            Self::Encoding => "the DER certificate or its subject alternative names are invalid",
            Self::Names => "the exact authorised DNS names differ from the certificate names",
            Self::Trust => {
                "the certificate or chain did not validate for the approved names and time"
            }
            Self::Key => {
                "the private key and approved public key do not correspond to the certificate"
            }
            Self::Revocation => "the certificate revocation list cannot establish current status",
        })
    }
}

impl std::error::Error for CertificateValidationError {}

/// The public key identifier used by estate certificate requests for this
/// exact DER Subject Public Key Info.
///
/// # Errors
/// The exact leaf DER or public key cannot be decoded.
pub fn certificate_public_key(leaf_der: &[u8]) -> Result<Digest, CertificateValidationError> {
    material(
        "estate.certificate-public-key",
        leaf(leaf_der)?.public_key().raw,
    )
}

/// Compare actual certificate and key material with a reviewed request.
/// Revocation and use permissions remain independent evidence for consumers.
///
/// # Errors
/// Different issuer, custody, DNS name, key, time or chain.
pub fn validate_imported_certificate(
    request: &Request,
    issuer: &IssuerTrust<'_>,
    supplied: &ImportedCertificate<'_>,
    now: Time,
) -> Result<Version, CertificateValidationError> {
    let reviewed = request
        .material()
        .map_err(|_| CertificateValidationError::Scope)?;
    if request.issuer != issuer.issuer
        || request.custody != supplied.custody
        || request.key_version != supplied.key_version
    {
        return Err(CertificateValidationError::Scope);
    }
    let entered = leaf(supplied.leaf_der)?;
    let names = names(&entered)?;
    if names != request.names {
        return Err(CertificateValidationError::Names);
    }
    let spki = entered.public_key().raw;
    let public_key = material("estate.certificate-public-key", spki)?;
    if request.public_key != public_key {
        return Err(CertificateValidationError::Key);
    }
    identity::verify_private_key(supplied.private_key_der.reveal(), spki)
        .map_err(|_| CertificateValidationError::Key)?;
    let hosts = names
        .iter()
        .map(|name| {
            let name = name.trim_end_matches('.');
            name.strip_prefix("*.")
                .map_or_else(|| name.into(), |suffix| format!("x.{suffix}"))
        })
        .collect::<Vec<_>>();
    identity::verify_server_chain(
        issuer.roots,
        supplied.leaf_der,
        supplied.intermediates_der,
        &hosts,
        Duration::from_secs(now.0),
    )
    .map_err(|_| CertificateValidationError::Trust)?;
    let chain = chain_digest(supplied.leaf_der, supplied.intermediates_der)?;
    let proof = Digest::of(
        "estate.certificate-import-proof",
        &(
            reviewed,
            supplied.order,
            public_key,
            chain,
            now,
            handshake::trust_roots_fingerprint(issuer.roots),
        ),
    )
    .map_err(|_| CertificateValidationError::Encoding)?;
    Ok(Version {
        issuer: request.issuer,
        names,
        order: supplied.order,
        csr: request.csr,
        public_key,
        key_version: supplied.key_version,
        chain,
        serial: hex::encode(entered.raw_serial())
            .trim_start_matches('0')
            .to_owned(),
        valid_from: Time(
            u64::try_from(entered.validity().not_before.timestamp())
                .map_err(|_| CertificateValidationError::Trust)?,
        ),
        valid_until: Time(
            u64::try_from(entered.validity().not_after.timestamp())
                .map_err(|_| CertificateValidationError::Trust)?,
        ),
        proof,
    })
}

fn material(domain: &str, der: &[u8]) -> Result<Digest, CertificateValidationError> {
    Digest::of(domain, &der).map_err(|_| CertificateValidationError::Encoding)
}

fn chain_digest(
    leaf: &[u8],
    intermediates: &[Vec<u8>],
) -> Result<Digest, CertificateValidationError> {
    Digest::of("estate.certificate-chain", &(leaf, intermediates))
        .map_err(|_| CertificateValidationError::Encoding)
}

pub(super) fn verify_direct_issuer(
    leaf_der: &[u8],
    issuer_der: &[u8],
) -> Result<(), CertificateValidationError> {
    let subject = leaf(leaf_der)?;
    let issuer = leaf(issuer_der)?;
    if subject.issuer() != issuer.subject() {
        return Err(CertificateValidationError::Trust);
    }
    subject
        .verify_signature(Some(issuer.public_key()))
        .map_err(|_| CertificateValidationError::Trust)
}

fn leaf(der: &[u8]) -> Result<X509Certificate<'_>, CertificateValidationError> {
    let (tail, parsed) =
        parse_x509_certificate(der).map_err(|_| CertificateValidationError::Encoding)?;
    if !tail.is_empty() || parsed.raw_serial().iter().all(|byte| *byte == 0) {
        return Err(CertificateValidationError::Encoding);
    }
    Ok(parsed)
}

fn names(leaf: &X509Certificate<'_>) -> Result<BTreeSet<String>, CertificateValidationError> {
    let san = leaf
        .subject_alternative_name()
        .map_err(|_| CertificateValidationError::Encoding)?
        .ok_or(CertificateValidationError::Names)?;
    dns_names(&san.value.general_names)
}

fn dns_names(
    names_in_der: &[GeneralName<'_>],
) -> Result<BTreeSet<String>, CertificateValidationError> {
    let mut names = BTreeSet::new();
    for name in names_in_der {
        let GeneralName::DNSName(name) = name else {
            return Err(CertificateValidationError::Names);
        };
        if !names.insert(dns_name(name)) {
            return Err(CertificateValidationError::Names);
        }
    }
    Ok(names)
}

fn dns_name(name: &str) -> String {
    let mut absolute = name.to_ascii_lowercase();
    if !absolute.ends_with('.') {
        absolute.push('.');
    }
    absolute
}

#[cfg(test)]
mod tests {
    use bigip_orchestrator::estate::history::certificates::Revocation;
    use rcgen::{
        BasicConstraints, CertificateParams, CertificateRevocationListParams, CertifiedIssuer,
        IsCa, KeyPair, RevocationReason, RevokedCertParams, date_time_ymd,
    };

    use super::*;

    fn root() -> CertifiedIssuer<'static, KeyPair> {
        let mut params = CertificateParams::new(Vec::new()).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap()
    }

    fn pin(label: &str) -> Digest {
        Digest::of("estate.certificate-fixture", &label).unwrap()
    }

    #[test]
    fn full_revocation_list_binds_the_issued_chain_and_freshness() {
        let ca = root();
        let mut params = CertificateParams::new(vec!["shop.example.test".into()]).unwrap();
        params.serial_number = Some(42u64.into());
        let issued_leaf = params
            .signed_by(&KeyPair::generate().unwrap(), &ca)
            .unwrap();
        let this_update = date_time_ymd(2027, 1, 1);
        let next_update = date_time_ymd(2027, 1, 2);
        let now = Time(u64::try_from(this_update.unix_timestamp()).unwrap() + 1);
        let version = Version {
            issuer: pin("ca"),
            names: ["shop.example.test.".into()].into(),
            order: pin("order"),
            csr: pin("csr"),
            public_key: certificate_public_key(issued_leaf.der()).unwrap(),
            key_version: pin("key"),
            chain: chain_digest(issued_leaf.der(), &[]).unwrap(),
            serial: "2a".into(),
            valid_from: Time(now.0 - 1000),
            valid_until: Time(now.0 + 100_000),
            proof: pin("version"),
        };
        let mut list = CertificateRevocationListParams {
            this_update,
            next_update,
            crl_number: 1u64.into(),
            issuing_distribution_point: None,
            revoked_certs: vec![],
            key_identifier_method: rcgen::KeyIdMethod::Sha256,
        };
        let good = list.signed_by(&ca).unwrap();
        let evidence = CompleteCrl {
            issuer: version.issuer,
            issuer_certificate: CompleteCrl::issuer_fingerprint(ca.der()).unwrap(),
            issuer_der: ca.der(),
            leaf_der: issued_leaf.der(),
            intermediates_der: &[],
            crl_der: good.der(),
            maximum_age_seconds: 900,
        };
        let accepted = validate_complete_crl(&version, &evidence, now).unwrap();
        assert_eq!(accepted.status, Revocation::Good);
        assert_eq!(accepted.observed, Time(now.0 - 1));
        assert_eq!(accepted.valid_until, Time(now.0 + 899));
        assert!(validate_complete_crl(&version, &evidence, accepted.valid_until).is_err());
        list.crl_number = 2u64.into();
        list.revoked_certs.push(RevokedCertParams {
            serial_number: 42u64.into(),
            revocation_time: this_update,
            reason_code: Some(RevocationReason::KeyCompromise),
            invalidity_date: None,
        });
        let revoked = list.signed_by(&ca).unwrap();
        let checked = validate_complete_crl(
            &version,
            &CompleteCrl {
                crl_der: revoked.der(),
                ..evidence
            },
            now,
        )
        .unwrap();
        assert_eq!(checked.status, Revocation::Revoked);
        assert_ne!(checked.evidence, accepted.evidence);

        let unrelated = list.signed_by(&root()).unwrap();
        assert!(
            validate_complete_crl(
                &version,
                &CompleteCrl {
                    crl_der: unrelated.der(),
                    ..evidence
                },
                now
            )
            .is_err()
        );
        list.revoked_certs[0].reason_code = Some(RevocationReason::RemoveFromCrl);
        let partial = list.signed_by(&ca).unwrap();
        assert!(
            validate_complete_crl(
                &version,
                &CompleteCrl {
                    crl_der: partial.der(),
                    ..evidence
                },
                now
            )
            .is_err()
        );
    }

    #[test]
    fn imported_certificate_proves_the_exact_names_key_and_issuer() {
        let ca = root();
        let roots = CaCertificates::from_pem(ca.pem()).unwrap();
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(vec![
            "shop.example.test".into(),
            "*.assets.example.test".into(),
        ])
        .unwrap();
        params.serial_number = Some(42u64.into());
        let certificate = params.signed_by(&key, &ca).unwrap();
        let secret = SecretValue::from(key.serialize_der());
        let request = Request {
            owner: pin("commerce"),
            assignment: pin("release"),
            issuer: pin("private-ca"),
            directory: pin("certificate-import"),
            account: pin("custodian"),
            custody: pin("store"),
            names: ["shop.example.test.".into(), "*.assets.example.test.".into()].into(),
            generation: 1,
            key_version: pin("v1"),
            public_key: certificate_public_key(certificate.der()).unwrap(),
            csr: pin("import-request"),
        };
        let issuer = IssuerTrust {
            issuer: request.issuer,
            roots: &roots,
        };
        let candidate = ImportedCertificate {
            order: pin("import-42"),
            leaf_der: certificate.der(),
            intermediates_der: &[],
            custody: request.custody,
            key_version: request.key_version,
            private_key_der: &secret,
        };
        let now = Time(1_800_000_000);
        let checked = validate_imported_certificate(&request, &issuer, &candidate, now).unwrap();
        assert_eq!(checked.public_key, request.public_key);
        assert_eq!(checked.names, request.names);
        assert_eq!(checked.serial, "2a");
        let wrong_key = SecretValue::from(KeyPair::generate().unwrap().serialize_der());
        assert!(matches!(
            validate_imported_certificate(
                &request,
                &issuer,
                &ImportedCertificate {
                    private_key_der: &wrong_key,
                    ..candidate
                },
                now
            ),
            Err(CertificateValidationError::Key)
        ));
        let wrong_ca = CaCertificates::from_pem(root().pem()).unwrap();
        assert!(matches!(
            validate_imported_certificate(
                &request,
                &IssuerTrust {
                    roots: &wrong_ca,
                    ..issuer
                },
                &candidate,
                now
            ),
            Err(CertificateValidationError::Trust)
        ));
        let wrong_names = Request {
            names: ["shop.example.test.".into()].into(),
            ..request.clone()
        };
        assert!(matches!(
            validate_imported_certificate(&wrong_names, &issuer, &candidate, now),
            Err(CertificateValidationError::Names)
        ));
        assert!(matches!(
            validate_imported_certificate(&request, &issuer, &candidate, Time(1)),
            Err(CertificateValidationError::Trust)
        ));
    }
}
