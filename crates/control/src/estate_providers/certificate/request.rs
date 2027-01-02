// Copyright (C) 2027 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! Proof of the exact signed server identity request before issuance.

use std::collections::BTreeSet;

use bigip_orchestrator::estate::{definitions::Digest, history::certificates::Request};
use x509_parser::{
    certification_request::X509CertificationRequest,
    cri_attributes::ParsedCriAttribute,
    extensions::ParsedExtension,
    prelude::{FromDer, X509Version},
};

use super::{CertificateValidationError, dns_name, dns_names, material};

/// A checked server CSR. Only names and digests can be carried into an estate
/// request. A signer must submit the exact DER covered by `csr()`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CertificateRequestEvidence {
    csr: Digest,
    public_key: Digest,
    names: BTreeSet<String>,
}

impl CertificateRequestEvidence {
    /// Validate a signed DER PKCS#10 request for a DNS server identity.
    ///
    /// # Errors
    /// Invalid DER or signature, duplicate or unqualified name material, or
    /// extensions requesting certificate authority privileges.
    pub fn read(der: &[u8]) -> Result<Self, CertificateValidationError> {
        if der.len() > 64 * 1024 {
            return Err(CertificateValidationError::Encoding);
        }
        let (remaining, csr) = X509CertificationRequest::from_der(der)
            .map_err(|_| CertificateValidationError::Encoding)?;
        let info = &csr.certification_request_info;
        if !remaining.is_empty() || info.version != X509Version::V1 {
            return Err(CertificateValidationError::Encoding);
        }
        info.attributes_map()
            .map_err(|_| CertificateValidationError::Encoding)?;
        csr.verify_signature()
            .map_err(|_| CertificateValidationError::Key)?;
        let mut names = None;
        let mut seen = BTreeSet::new();
        for attr in info.iter_attributes() {
            if matches!(
                attr.parsed_attribute(),
                ParsedCriAttribute::ChallengePassword(_)
            ) {
                return Err(CertificateValidationError::Scope);
            }
            let ParsedCriAttribute::ExtensionRequest(requested) = attr.parsed_attribute() else {
                continue;
            };
            for entry in &requested.extensions {
                if !seen.insert(entry.oid.to_id_string()) {
                    return Err(CertificateValidationError::Encoding);
                }
                match entry.parsed_extension() {
                    ParsedExtension::SubjectAlternativeName(san) => {
                        names = Some(dns_names(&san.general_names)?);
                    }
                    ParsedExtension::BasicConstraints(constraints) if constraints.ca => {
                        return Err(CertificateValidationError::Scope);
                    }
                    ParsedExtension::KeyUsage(usage)
                        if usage.key_cert_sign() || usage.crl_sign() =>
                    {
                        return Err(CertificateValidationError::Scope);
                    }
                    ParsedExtension::ParseError { .. } => {
                        return Err(CertificateValidationError::Encoding);
                    }
                    ParsedExtension::UnsupportedExtension { .. } if entry.critical => {
                        return Err(CertificateValidationError::Scope);
                    }
                    _ => {}
                }
            }
        }
        let names = names
            .filter(|names| !names.is_empty() && names.iter().all(|name| valid_dns_name(name)))
            .ok_or(CertificateValidationError::Names)?;
        let mut common = info.subject.iter_common_name();
        if let Some(name) = common.next() {
            let name = name
                .as_str()
                .map_err(|_| CertificateValidationError::Encoding)?;
            if common.next().is_some() || !names.contains(&dns_name(name)) {
                return Err(CertificateValidationError::Names);
            }
        }
        Ok(Self {
            csr: material("estate.certificate-csr", der)?,
            public_key: material("estate.certificate-public-key", info.subject_pki.raw)?,
            names,
        })
    }

    #[must_use]
    pub const fn csr(&self) -> Digest {
        self.csr
    }

    #[must_use]
    pub const fn public_key(&self) -> Digest {
        self.public_key
    }

    #[must_use]
    pub const fn names(&self) -> &BTreeSet<String> {
        &self.names
    }

    /// Check that the signed CSR exactly matches an approved issuance request.
    ///
    /// # Errors
    /// The reviewed scope, exact CSR, names or public key differ.
    pub fn verify(&self, reviewed: &Request) -> Result<(), CertificateValidationError> {
        reviewed
            .material()
            .map_err(|_| CertificateValidationError::Scope)?;
        if self.csr != reviewed.csr {
            return Err(CertificateValidationError::Scope);
        }
        if self.public_key != reviewed.public_key {
            return Err(CertificateValidationError::Key);
        }
        if self.names != reviewed.names {
            return Err(CertificateValidationError::Names);
        }
        Ok(())
    }
}

fn valid_dns_name(name: &str) -> bool {
    let name = name.strip_prefix("*.").unwrap_or(name);
    name.strip_suffix('.').is_some_and(|tail| {
        !tail.is_empty() && tail.len() <= 253 && tail.split('.').all(super::super::label)
    })
}

#[cfg(test)]
mod tests {
    use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, KeyUsagePurpose};

    use super::*;

    #[test]
    fn a_server_csr_binds_names_key_and_exact_signed_bytes() {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(vec![
            "shop.example.test".into(),
            "*.assets.example.test".into(),
        ])
        .unwrap();
        params.distinguished_name = DistinguishedName::new();
        params
            .distinguished_name
            .push(DnType::CommonName, "shop.example.test");
        let csr = params.serialize_request(&key).unwrap();
        let proof = CertificateRequestEvidence::read(csr.der()).unwrap();
        let pin = Digest::of("certificate-test", &"pin").unwrap();
        let review = Request {
            owner: pin,
            assignment: pin,
            issuer: pin,
            directory: pin,
            account: pin,
            custody: pin,
            names: ["shop.example.test.".into(), "*.assets.example.test.".into()].into(),
            generation: 1,
            key_version: pin,
            public_key: proof.public_key(),
            csr: proof.csr(),
        };
        proof.verify(&review).unwrap();
        assert_eq!(proof.names(), &review.names);
        let narrower = Request {
            names: ["shop.example.test.".into()].into(),
            ..review.clone()
        };
        assert!(matches!(
            proof.verify(&narrower),
            Err(CertificateValidationError::Names)
        ));
        let mut changed = csr.der().as_ref().to_vec();
        *changed.last_mut().unwrap() ^= 1;
        assert!(matches!(
            CertificateRequestEvidence::read(&changed),
            Err(CertificateValidationError::Key)
        ));

        params
            .distinguished_name
            .push(DnType::CommonName, "other.example.test");
        let wrong_subject = params.serialize_request(&key).unwrap();
        assert!(matches!(
            CertificateRequestEvidence::read(wrong_subject.der()),
            Err(CertificateValidationError::Names)
        ));

        params.distinguished_name = DistinguishedName::new();
        params.key_usages.push(KeyUsagePurpose::KeyCertSign);
        let issuer_request = params.serialize_request(&key).unwrap();
        assert!(matches!(
            CertificateRequestEvidence::read(issuer_request.der()),
            Err(CertificateValidationError::Scope)
        ));
    }
}
